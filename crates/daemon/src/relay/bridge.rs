//! One generation's local phone bridge: runs the relay hub and notice
//! operations for its own sessions and notices. The active generation calls
//! this directly for itself and through `Request::RelayGateway` for other
//! live generations.
use std::sync::Arc;
use terminator_core::policy::EffectivePolicy;
use terminator_core::remote_relay::{
    GatewayCall, GatewayOp, GatewayOut, GatewayReply, Options as RelayOptions,
};
use terminator_relay_proto::app::{PhoneOp, Response as PhoneResponse};
use terminator_relay_proto::term::error_code as term_error_code;

use super::ops::{self, LocalHost};
use super::terminal::{Caller, Env, Hub};
use crate::server::{Shared, relock};

/// The target generation's effective relay gate: local settings intersected
/// with managed policy and fail-closed policy errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LocalGate {
    pub(crate) enabled: bool,
    pub(crate) include_text: bool,
    pub(crate) terminal: bool,
}

pub(crate) fn local_gate_for(options: &RelayOptions, effective: &EffectivePolicy) -> LocalGate {
    let mut options = options.clone();
    effective.policy.apply_to_relay_options(&mut options);
    let enabled = effective.error.is_none()
        && options.enabled
        && options.problem().is_none()
        && effective.policy.relay_allowed(&options.relay_url);
    LocalGate {
        enabled,
        include_text: enabled && options.include_text,
        terminal: enabled && options.terminal,
    }
}

pub(crate) fn local_gate(shared: &Shared) -> LocalGate {
    let options = relock(&shared.state).settings.remote_relay.clone();
    let effective = EffectivePolicy::load();
    local_gate_for(&options, &effective)
}

pub(crate) fn handle(shared: &Arc<Shared>, call: GatewayCall) -> anyhow::Result<GatewayReply> {
    let service = &shared.remote_relay;
    service.refresh_store();
    let local = local_gate(shared);
    let GatewayCall {
        caller: device,
        include_text,
        terminal,
        room,
        now_ms,
        deadline_ms,
        preferred_stream,
        op,
    } = call;
    let include_text = include_text && local.include_text;
    let terminal = terminal && local.terminal;
    if !local.enabled {
        // Cleanup and stream-state operations still run so a disabled
        // generation closes its streams. Phone data and input are refused.
        match &op {
            GatewayOp::Phone { id, .. } => {
                return Ok(GatewayReply {
                    response: Some(PhoneResponse::error(*id, term_error_code::FORBIDDEN)),
                    ..GatewayReply::default()
                });
            }
            GatewayOp::Input { .. } | GatewayOp::PushNotice { .. } => {
                return Ok(GatewayReply::default());
            }
            _ => {}
        }
    }
    let env = Env {
        shared,
        service,
        enabled: terminal,
        include_text,
        room: &room,
        now_ms,
        deadline_ms,
    };
    let caller = Caller {
        peer: device.peer,
        device: &device.device,
        h: &device.h,
    };
    let ctx = BridgeCtx {
        shared,
        service,
        env,
        caller,
        include_text,
        terminal,
        preferred_stream,
    };
    let mut reply = GatewayReply::default();
    dispatch(&ctx, op, &mut reply)?;
    Ok(reply)
}

fn dispatch(ctx: &BridgeCtx<'_>, op: GatewayOp, reply: &mut GatewayReply) -> anyhow::Result<()> {
    let shared = ctx.shared;
    let service = ctx.service;
    match op {
        GatewayOp::Phone { id, op } => {
            if crate::relay::review::is_review(&op) {
                reply.response = Some(
                    if shared
                        .relay_owner
                        .load(std::sync::atomic::Ordering::Acquire)
                    {
                        super::terminal::review_handle(&ctx.env, ctx.caller, (id, op))
                    } else {
                        cross_generation_review(ctx, id, op)
                    },
                );
            } else {
                ctx.phone(id, op, reply);
            }
        }
        GatewayOp::ReviewCancel { peer, h, request } => {
            service.review.cancel(peer, &h, request);
        }
        GatewayOp::ReviewCancelAll => {
            service.review.cancel_all();
        }
        GatewayOp::ReviewCancelDevice { device } => {
            service.review.cancel_device(&device);
        }
        GatewayOp::HasProject { project } => {
            let state = relock(&shared.state);
            reply.has_project = state.projects.iter().any(|p| p.id == project)
                || state.remote_projects.iter().any(|p| p.id == project);
        }
        GatewayOp::PushNotice { notice } => {
            if shared
                .relay_owner
                .load(std::sync::atomic::Ordering::Acquire)
                && relock(&shared.state).settings.remote_relay.enabled
            {
                shared.remote_relay.queue_push_notice(notice);
            }
        }
        other => return dispatch_hub(ctx, other, reply),
    }
    Ok(())
}

fn dispatch_hub(
    ctx: &BridgeCtx<'_>,
    op: GatewayOp,
    reply: &mut GatewayReply,
) -> anyhow::Result<()> {
    match op {
        GatewayOp::Stop { device } => {
            let service = ctx.service;
            // Queued writes stop now; only a key write in flight is waited for.
            relock(&service.hub).invalidate(device.as_deref());
            let _device_locks = service.lock_stop_devices(device.as_deref())?;
            let _authorization = relock(&service.authorization);
            let _file_lock = service.lock_authorization()?;
            let mut hub = relock(&service.hub);
            hub.stop(&ctx.env, device.as_deref());
            ctx.record(&mut hub, reply);
        }
        other => {
            let mut hub = relock(&ctx.service.hub);
            match other {
                GatewayOp::Input { plain } => {
                    hub.input(&ctx.env, ctx.caller, &plain);
                    ctx.record(&mut hub, reply);
                }
                GatewayOp::Tick => {
                    hub.tick(&ctx.env);
                    ctx.record(&mut hub, reply);
                }
                GatewayOp::PeerGone { peer } => {
                    hub.peer_gone(ctx.env.shared, peer, ctx.env.now_ms);
                    ctx.record(&mut hub, reply);
                }
                GatewayOp::AllGone => {
                    hub.all_gone(ctx.env.shared, ctx.env.now_ms);
                    hub.publish(&ctx.env);
                    ctx.record(&mut hub, reply);
                }
                GatewayOp::HasStream { stream } => {
                    reply.has_stream = hub.has_stream(stream);
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// A draining generation runs review work on its own worker and waits for
/// the answer, so a cancel frame can reach that worker.
fn cross_generation_review(
    ctx: &BridgeCtx<'_>,
    id: u64,
    op: PhoneOp,
) -> terminator_relay_proto::app::Response {
    let now = if ctx.env.now_ms == 0 {
        crate::relay::now_ms()
    } else {
        ctx.env.now_ms
    };
    let deadline_ms = if ctx.env.deadline_ms == 0 {
        now.saturating_add(crate::relay::review::OVERALL_MS)
    } else {
        ctx.env.deadline_ms
    };
    let job = crate::relay::review::worker::Job {
        shared: Arc::downgrade(ctx.shared),
        peer: ctx.caller.peer,
        device: ctx.caller.device.to_owned(),
        h: ctx.caller.h.to_vec(),
        include_text: ctx.include_text,
        terminal: ctx.terminal,
        cross_generation: true,
        room: ctx.env.room.to_owned(),
        now_ms: now,
        deadline_ms,
        id,
        op,
        cancel: Arc::new(std::sync::atomic::AtomicBool::new(false)),
    };
    ctx.service.review.execute_sync(job)
}

struct BridgeCtx<'a> {
    shared: &'a Arc<Shared>,
    service: &'a super::Service,
    env: Env<'a>,
    caller: Caller<'a>,
    include_text: bool,
    terminal: bool,
    preferred_stream: Option<u32>,
}

impl BridgeCtx<'_> {
    fn record(&self, hub: &mut Hub, reply: &mut GatewayReply) {
        reply.out = hub
            .take_out()
            .into_iter()
            .map(|(peer, plain)| GatewayOut { peer, plain })
            .collect();
        reply.streams = hub.stream_ids();
        reply.busy = hub.active();
    }

    fn phone(&self, id: u64, op: PhoneOp, reply: &mut GatewayReply) {
        let stored_name = relock(&self.service.store)
            .find(self.caller.device)
            .map(|d| d.name.clone());
        let terminal = {
            let mut hub = relock(&self.service.hub);
            hub.set_preferred_stream(self.preferred_stream);
            let response = hub.handle(&self.env, self.caller, (id, op.clone()));
            if response.is_some() {
                self.record(&mut hub, reply);
            }
            response
        };
        reply.response = Some(terminal.unwrap_or_else(|| {
            let name = stored_name.unwrap_or_default();
            let caller = ops::Caller {
                peer: self.caller.peer,
                device: self.caller.device,
                name: &name,
                h: self.caller.h,
                room: self.env.room,
            };
            ops::answer_from(
                &LocalHost(Arc::clone(self.shared)),
                (id, op),
                (self.include_text, self.terminal),
                &caller,
            )
        }));
    }
}
