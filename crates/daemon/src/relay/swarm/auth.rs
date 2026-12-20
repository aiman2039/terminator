//! Fresh device signatures for swarm writes (`remote-swarm-auth-v1`).
//!
//! Every `swarm_decide`, `swarm_post`, `swarm_unblock` and `swarm_stop`
//! carries an open signature (Face ID on the iPhone) over the room, the
//! Noise session hash, the operation, its target with the SHA-256 of any
//! answer or comment, and a counter that grows within the session. A missing, bad or replayed signature changes nothing.
use std::collections::HashMap;
use terminator_relay_proto::app::PhoneOp;
use terminator_relay_proto::keys;
use terminator_relay_proto::swarm::write_auth;

use crate::server::{Shared, relock};

/// Noise sessions whose last counter is kept; the oldest goes first.
const MAX_SESSIONS: usize = 64;

/// The phone session that sent one swarm operation.
#[derive(Clone, Copy)]
pub(crate) struct WriteCaller<'a> {
    pub device: &'a str,
    pub h: &'a [u8],
    pub room: &'a str,
}

/// Last accepted counter per Noise session hash.
#[derive(Default)]
pub(crate) struct Counters {
    last: HashMap<Vec<u8>, (u64, u64)>,
    order: u64,
}

impl Counters {
    fn last(&self, h: &[u8]) -> Option<u64> {
        self.last.get(h).map(|(ctr, _)| *ctr)
    }

    fn accept(&mut self, h: &[u8], ctr: u64) {
        if !self.last.contains_key(h)
            && self.last.len() >= MAX_SESSIONS
            && let Some(oldest) = self
                .last
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(key, _)| key.clone())
        {
            self.last.remove(&oldest);
        }
        self.order = self.order.saturating_add(1);
        self.last.insert(h.to_vec(), (ctr, self.order));
    }
}

/// `Ok` for a read, or a write with a valid fresh signature (its counter is
/// then remembered). `Err` for a write without one.
pub(super) fn check(
    shared: &Shared,
    caller: WriteCaller<'_>,
    op: &PhoneOp,
    counters: &mut Counters,
) -> Result<(), ()> {
    let Some(write) = write_auth(op) else {
        return Ok(());
    };
    if write.auth.is_empty() {
        return Err(());
    }
    let key = relock(&shared.remote_relay.store)
        .find(caller.device)
        .and_then(|device| keys::unb64(&device.public_key).ok());
    let open = write.open_auth();
    let signed = key.is_some_and(|key| {
        open.verify(&key, (caller.room, caller.h), write.auth)
            .is_ok()
            && keys::device_id(&key).is_ok_and(|id| id == caller.device)
    });
    if !signed
        || counters
            .last(caller.h)
            .is_some_and(|last| write.open_ctr <= last)
    {
        return Err(());
    }
    counters.accept(caller.h, write.open_ctr);
    Ok(())
}
