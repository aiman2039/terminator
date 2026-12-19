//! A software iPhone: the app's protocol steps from `relay-proto`, with a
//! P-256 key in memory in place of the Secure Enclave (no Face ID).
use super::deadline;
use anyhow::{Context, Result, anyhow, bail};
use std::net::TcpStream;
use std::time::{Duration, Instant};
use terminator_relay_proto::LocalSigner;
use terminator_relay_proto::app::{
    DaemonEvent, DaemonMessage, PermissionAuth, PhoneOp, PhoneRequest, Response,
};
use terminator_relay_proto::control::{self, ControlFrame, DAEMON_PEER};
use terminator_relay_proto::frame::{DataFrame, FrameKind, MAX_FRAME};
use terminator_relay_proto::keys::unb64_array;
use terminator_relay_proto::pairing::PairingSecret;
use terminator_relay_proto::session::{PairingProof, PhoneHandshake, Transport};
use terminator_relay_proto::term::binary::{self, Input, Output};
use terminator_relay_proto::term::{Mode, OpenAuth};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

type Socket = WebSocket<TcpStream>;

/// The pairing QR code, read without `PairingUrl::parse` (that accepts
/// only `https`/`wss` relays; the test relay is `ws://127.0.0.1`).
pub struct Qr {
    pub relay: String,
    pub room: String,
    pub secret: PairingSecret,
    pub fingerprint: [u8; 32],
}

impl Qr {
    pub fn parse(text: &str) -> Result<Self> {
        let url = url::Url::parse(text)?;
        let field = |name: &str| {
            url.query_pairs()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
                .with_context(|| format!("QR code has no {name}"))
        };
        Ok(Self {
            relay: field("r")?,
            room: field("room")?,
            secret: PairingSecret::from_bytes(unb64_array(&field("s")?)?),
            fingerprint: unb64_array(&field("fp")?)?,
        })
    }

    fn ws_url(&self) -> String {
        format!("{}/v1/rooms/{}/ws", self.relay, self.room)
    }
}

/// How the socket says hello to the relay.
pub enum Hello<'a> {
    Pairing(&'a PairingSecret),
    Device(&'a LocalSigner),
}

pub struct Phone {
    socket: Socket,
    transport: Transport,
    room: String,
    signer: LocalSigner,
    next_id: u64,
    open_ctr: u64,
    seq: u32,
    pub sas: String,
    pub events: Vec<DaemonEvent>,
    responses: Vec<Response>,
    pub outputs: Vec<Output>,
    /// The close code, once the relay closed the socket.
    pub closed: Option<u16>,
}

fn connect(url: &str) -> Result<Socket> {
    let parsed = url::Url::parse(url)?;
    let port = parsed.port().context("relay port")?;
    let tcp = TcpStream::connect(("127.0.0.1", port))?;
    tcp.set_read_timeout(Some(Duration::from_millis(50)))?;
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    let (socket, _) = tungstenite::client::client_with_config(url, tcp, Some(limits))
        .map_err(|e| anyhow!("websocket handshake: {e}"))?;
    Ok(socket)
}

/// One message, or `None` when nothing came before `until`.
fn read(socket: &mut Socket, until: Instant) -> Result<Option<Message>> {
    loop {
        match socket.read() {
            Ok(message) => return Ok(Some(message)),
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if Instant::now() >= until {
                    return Ok(None);
                }
            }
            Err(e) => return Err(anyhow!("relay socket: {e}")),
        }
    }
}

fn read_text(socket: &mut Socket) -> Result<ControlFrame> {
    let until = deadline(Duration::from_secs(10));
    loop {
        match read(socket, until)?.context("relay sent no control frame")? {
            Message::Text(text) => return Ok(ControlFrame::from_json(text.as_str())?),
            Message::Close(frame) => bail!("relay closed: {frame:?}"),
            _ => {}
        }
    }
}

fn read_data(socket: &mut Socket) -> Result<Vec<u8>> {
    let until = deadline(Duration::from_secs(10));
    loop {
        match read(socket, until)?.context("daemon sent no handshake answer")? {
            Message::Binary(bytes) => {
                let frame = DataFrame::decode(&bytes)?;
                if frame.kind == FrameKind::Data {
                    return Ok(frame.body);
                }
            }
            Message::Close(frame) => bail!("relay closed: {frame:?}"),
            _ => {}
        }
    }
}

impl Phone {
    /// Hello, relay `ok`, then the Noise handshake and the device bind.
    /// A relay refusal fails with its code (`unknown_device`, …).
    pub fn connect(qr: &Qr, hello: &Hello<'_>, signer: &LocalSigner, name: &str) -> Result<Self> {
        let mut socket = connect(&qr.ws_url())?;
        let ControlFrame::Challenge { nonce } = read_text(&mut socket)? else {
            bail!("relay did not send a challenge");
        };
        let frame = match hello {
            Hello::Pairing(secret) => control::pairing_hello(&secret.token()?),
            Hello::Device(key) => control::signed_hello(*key, &qr.room, &nonce, false)?,
        };
        socket.send(Message::text(frame.to_json()?))?;
        match read_text(&mut socket)? {
            ControlFrame::Ok { .. } => {}
            ControlFrame::Error { code, .. } => bail!("relay refused: {code:?}"),
            other => bail!("unexpected relay frame {other:?}"),
        }
        let (mut start, msg1) = PhoneHandshake::start(&qr.room)?;
        send_data(&mut socket, msg1)?;
        start.read_message2(&read_data(&mut socket)?, &qr.fingerprint)?;
        let sas = start.sas()?;
        let proof = match hello {
            Hello::Pairing(secret) => Some(PairingProof {
                secret,
                device_name: name,
            }),
            Hello::Device(_) => None,
        };
        let (transport, msg3) = start.finish(signer, proof)?;
        send_data(&mut socket, msg3)?;
        Ok(Self {
            socket,
            transport,
            room: qr.room.clone(),
            signer: signer.clone(),
            next_id: 0,
            open_ctr: 0,
            seq: 0,
            sas,
            events: Vec::new(),
            responses: Vec::new(),
            outputs: Vec::new(),
            closed: None,
        })
    }

    fn seal(&mut self, plain: &[u8]) -> Result<()> {
        let sealed = self.transport.encrypt(plain)?;
        send_data(&mut self.socket, sealed)
    }

    /// Reads what arrives until `until`.
    pub fn pump(&mut self, until: Instant) -> Result<()> {
        while self.closed.is_none() {
            let Some(message) = read(&mut self.socket, until)? else {
                return Ok(());
            };
            match message {
                Message::Binary(bytes) => {
                    let frame = DataFrame::decode(&bytes)?;
                    if frame.kind != FrameKind::Data {
                        continue;
                    }
                    let plain = self.transport.decrypt(&frame.body)?;
                    match binary::kind(&plain) {
                        binary::Kind::Output => self.outputs.push(Output::decode(&plain)?),
                        binary::Kind::Json => match DaemonMessage::decode(&plain)? {
                            DaemonMessage::Event(event) => self.events.push(event),
                            DaemonMessage::Response(response) => self.responses.push(response),
                        },
                        _ => bail!("unexpected plaintext from the daemon"),
                    }
                }
                Message::Close(frame) => {
                    self.closed = Some(frame.map_or(1005, |f| u16::from(f.code)));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Sends one request and waits for its response.
    pub fn ask(&mut self, op: PhoneOp) -> Result<Response> {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        let plain = serde_json::to_vec(&PhoneRequest { id, op })?;
        self.seal(&plain)?;
        let until = deadline(Duration::from_secs(10));
        loop {
            if let Some(at) = self.responses.iter().position(|r| r.id == id) {
                return Ok(self.responses.swap_remove(at));
            }
            if Instant::now() >= until || self.closed.is_some() {
                bail!("no response to request {id} (closed {:?})", self.closed);
            }
            self.pump(deadline(Duration::from_millis(100)))?;
        }
    }

    /// Waits for an event that `pick` accepts and takes it.
    pub fn event<T>(&mut self, secs: u64, pick: impl Fn(&DaemonEvent) -> Option<T>) -> Result<T> {
        let until = deadline(Duration::from_secs(secs));
        loop {
            if let Some((at, value)) = self
                .events
                .iter()
                .enumerate()
                .find_map(|(i, e)| pick(e).map(|v| (i, v)))
            {
                self.events.remove(at);
                return Ok(value);
            }
            if Instant::now() >= until || self.closed.is_some() {
                bail!("event did not come (closed {:?})", self.closed);
            }
            self.pump(deadline(Duration::from_millis(100)))?;
        }
    }

    /// A signed `term_open` or `chat_open` (`auth` as Face ID would make).
    /// A chat is always `View`.
    pub fn open(&mut self, kind: &str, session: &str, mode: Mode) -> Result<Response> {
        self.open_ctr = self.open_ctr.saturating_add(1);
        let auth = OpenAuth {
            kind,
            session,
            mode,
            open_ctr: self.open_ctr,
        }
        .sign(&self.signer, &self.room, self.transport.handshake_hash())?;
        let session = session.to_owned();
        let open_ctr = self.open_ctr;
        self.ask(if kind == "chat" {
            PhoneOp::ChatOpen {
                session,
                auth,
                open_ctr,
            }
        } else {
            PhoneOp::TermOpen {
                session,
                mode,
                take: false,
                auth,
                open_ctr,
            }
        })
    }

    /// A fresh signed Allow/Deny answer (`permission-reply-v2`).
    pub fn permission_auth(&self, allow: bool, notice: &str, event_seq: u64) -> Result<String> {
        PermissionAuth {
            notice,
            event_seq,
            allow,
        }
        .sign(&self.signer, &self.room, self.transport.handshake_hash())
        .map_err(Into::into)
    }

    /// Typed keys (`0x02` frame).
    pub fn keys(&mut self, stream: u32, bytes: &[u8]) -> Result<()> {
        self.seq = self.seq.saturating_add(1);
        let frame = Input {
            stream,
            seq: self.seq,
            bytes: bytes.to_vec(),
        }
        .encode()?;
        self.seal(&frame)
    }

    /// All output bytes of `stream` so far, as text.
    pub fn text(&self, stream: u32) -> String {
        let bytes: Vec<u8> = self
            .outputs
            .iter()
            .filter(|o| o.stream == stream)
            .flat_map(|o| o.bytes.iter().copied())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Waits until the output of `stream` contains `needle`.
    pub fn wait_output(&mut self, stream: u32, needle: &str, secs: u64) -> Result<()> {
        let until = deadline(Duration::from_secs(secs));
        while !self.text(stream).contains(needle) {
            if Instant::now() >= until || self.closed.is_some() {
                bail!("output of stream {stream} never showed {needle:?}");
            }
            self.pump(deadline(Duration::from_millis(100)))?;
        }
        Ok(())
    }

    /// Waits for the relay to close this socket; returns the code.
    pub fn wait_closed(&mut self, secs: u64) -> Result<u16> {
        let until = deadline(Duration::from_secs(secs));
        while self.closed.is_none() && Instant::now() < until {
            match self.pump(deadline(Duration::from_millis(100))) {
                Ok(()) => {}
                // A reset after the close frame also ends the socket.
                Err(_) if self.closed.is_some() => {}
                Err(e) => return Err(e),
            }
        }
        self.closed.context("the relay kept the socket open")
    }

    pub fn device_id(&self) -> Result<String> {
        Ok(terminator_relay_proto::keys::device_id(
            &self.signer.public_key_bytes(),
        )?)
    }

    pub fn close(mut self) {
        let _ = self.socket.close(None);
        let _ = self.socket.flush();
    }
}

fn send_data(socket: &mut Socket, body: Vec<u8>) -> Result<()> {
    socket.send(Message::binary(
        DataFrame::data(DAEMON_PEER, body).encode()?,
    ))?;
    Ok(())
}
