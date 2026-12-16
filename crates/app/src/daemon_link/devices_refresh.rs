//! Devices tool worker: while the tool shows, lists running devices every
//! few seconds and screenshots the selected one about twice a second. It
//! sends input only on an explicit request from the panel. It never boots,
//! installs or stops anything.
use crate::{Update, gui_services::Services};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use terminator_core::async_service::{CancellationToken, OperationContext, Policy};
use terminator_core::devices::{self, AgentUse, Device, DeviceError, Input, Listing, Tools};

const LIST_EVERY: Duration = Duration::from_secs(3);
const SHOT_EVERY: Duration = Duration::from_millis(500);

/// What the shown tool needs: the selected device to screenshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub selected: Option<Device>,
    pub generation: u64,
}

#[derive(Debug)]
pub enum DevicesUpdate {
    Listed(Listing, Option<AgentUse>),
    Shot(u64, String, Result<egui::ColorImage, String>),
    Sent(String, Result<(), String>),
}

pub struct DevicesJobs {
    pub watch: tokio::sync::watch::Sender<Option<Request>>,
    pub input: tokio::sync::mpsc::UnboundedSender<(Device, Input)>,
}

pub fn spawn(service: Services, runtime: PathBuf) -> DevicesJobs {
    let (watch, requests) = tokio::sync::watch::channel::<Option<Request>>(None);
    let (input, inputs) = tokio::sync::mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let token = cancel.clone();
    let mut context = OperationContext::new("devices", "selection".into(), Policy::ServiceLifetime);
    context.deadline = None;
    let handle = service.handle().clone();
    let worker = Worker {
        service,
        runtime,
        token,
    };
    let _ = handle.submit(context, cancel, async move {
        worker.run(requests, inputs).await;
        Ok(Vec::new())
    });
    DevicesJobs { watch, input }
}

struct Worker {
    service: Services,
    runtime: PathBuf,
    token: CancellationToken,
}

type Inputs = tokio::sync::mpsc::UnboundedReceiver<(Device, Input)>;

impl Worker {
    async fn run(
        &self,
        mut requests: tokio::sync::watch::Receiver<Option<Request>>,
        mut inputs: Inputs,
    ) {
        let mut listed_at: Option<(u64, Instant)> = None;
        loop {
            let request = requests.borrow_and_update().clone();
            if let Some(request) = &request {
                let due = listed_at.is_none_or(|(generation, at)| {
                    generation != request.generation || at.elapsed() >= LIST_EVERY
                });
                if due {
                    listed_at = Some((request.generation, Instant::now()));
                    let (listing, agent) = self.list().await;
                    let update = DevicesUpdate::Listed(listing, agent);
                    if self
                        .service
                        .emit_read(Update::Devices(update))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                if let Some(device) = &request.selected {
                    let shot = self.screenshot(device).await.map_err(|e| e.to_string());
                    let update = DevicesUpdate::Shot(request.generation, device.id.clone(), shot);
                    if self
                        .service
                        .emit_read(Update::Devices(update))
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
            }
            tokio::select! {
                () = self.token.cancelled() => return,
                changed = requests.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(SHOT_EVERY), if request.is_some() => {},
                input = inputs.recv() => {
                    let Some((device, input)) = input else { return };
                    let sent = self.send(&device, &input).await.map_err(|e| e.to_string());
                    if self.service.emit(Update::Devices(DevicesUpdate::Sent(device.name, sent))).await.is_err() {
                        return;
                    }
                }
            }
        }
    }

    async fn tools(&self) -> Tools {
        self.service
            .fs()
            .run(&self.token, || Ok::<_, anyhow::Error>(Tools::locate()))
            .await
            .unwrap_or_default()
    }

    async fn exec(&self, call: devices::Call) -> Result<std::process::Output, DeviceError> {
        self.service
            .processes()
            .run(call.command, call.options, None)
            .await
            .map_err(|error| DeviceError::Failed(error.to_string()))
    }

    async fn list(&self) -> (Listing, Option<AgentUse>) {
        let tools = self.tools().await;
        let (calls, mut hints) = devices::list_calls(&tools);
        let mut found = Vec::new();
        for (platform, call) in calls {
            let output = self.exec(call).await;
            match output.and_then(|output| devices::parse_list(platform, &output)) {
                Ok(list) => found.extend(list),
                Err(error) => hints.push(devices::list_failure_hint(platform, &error)),
            }
        }
        let runtime = self.runtime.clone();
        let agent = self
            .service
            .fs()
            .run(&self.token, move || {
                Ok::<_, anyhow::Error>(devices::recent_agent_use(&runtime, terminator_core::now()))
            })
            .await
            .ok()
            .flatten();
        let listing = Listing {
            devices: found,
            hints,
        };
        (listing, agent)
    }

    async fn screenshot(&self, device: &Device) -> anyhow::Result<egui::ColorImage> {
        let tools = self.tools().await;
        let (call, file) = devices::screenshot_call(&tools, device, &self.runtime)?;
        let output = self.exec(call).await;
        let png = self
            .service
            .fs()
            .run(&self.token, move || match output {
                Ok(output) => Ok(devices::screenshot_bytes(output, file)?),
                Err(error) => {
                    if let Some(file) = file {
                        let _ = std::fs::remove_file(file);
                    }
                    Err(anyhow::Error::from(error))
                }
            })
            .await?;
        self.service
            .cpu()
            .run(&self.token, move || {
                crate::image_preview::decode_bytes(png, false)
            })
            .await
    }

    async fn send(&self, device: &Device, input: &Input) -> Result<(), DeviceError> {
        let tools = self.tools().await;
        self.exec(devices::input_call(&tools, device, input)?)
            .await
            .map(|_| ())
    }
}
