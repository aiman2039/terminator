//! The active relay generation as the phone's host.
use std::sync::Arc;
use terminator_core::AgentState;
use terminator_relay_proto::app::{NoticeItem, PhoneOp, Response, error_code};
use terminator_relay_proto::permission::{self, Details};

use super::ops::{Caller, verify_permission};
use super::ops_types::{Answer, Host, PermissionReply, PromptRefusal, state_name};
use crate::remote_reply::api::Refusal;
use crate::server::Shared;

/// The active relay generation as the host: notices and notice operations
/// come from every live owner, and streams route to the session owner.
pub(super) struct SharedHost(pub Arc<Shared>);

fn refusal(response: &Response) -> Result<(), Refusal> {
    if response.ok {
        return Ok(());
    }
    match response.error.as_deref() {
        Some(error_code::NOT_FOUND) => Err(Refusal::NotFound),
        _ => Err(Refusal::Stale),
    }
}

fn prompt_refusal(response: &Response) -> Result<(), PromptRefusal> {
    if response.ok {
        return Ok(());
    }
    match response.error.as_deref() {
        Some(error_code::UNSUPPORTED_AGENT) => Err(PromptRefusal::UnsupportedAgent),
        Some(error_code::NOT_FOUND) => Err(PromptRefusal::NotFound),
        Some(error_code::AUTH) => Err(PromptRefusal::Auth),
        Some(error_code::TRUNCATED) => Err(PromptRefusal::Truncated),
        Some(error_code::DETAILS) => Err(PromptRefusal::Details),
        Some(error_code::UNSUPPORTED) => Err(PromptRefusal::Unsupported),
        _ => Err(PromptRefusal::Stale),
    }
}

impl Host for SharedHost {
    fn shared(&self) -> &Arc<Shared> {
        &self.0
    }

    fn notices(
        &self,
        include_text: bool,
        terminal: bool,
        caller: Option<&Caller<'_>>,
    ) -> Vec<NoticeItem> {
        super::gateway::all_notices(&self.0, include_text, terminal, caller)
    }

    fn peek(&self, notice: &str, caller: &Caller<'_>) -> Result<String, Refusal> {
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            PhoneOp::Peek {
                notice: notice.to_owned(),
            },
            Some(super::gateway::NoticeCaller::from(caller)),
        )?;
        if response.ok {
            Ok(response.screen.unwrap_or_default())
        } else {
            Err(Refusal::NotFound)
        }
    }

    fn reply(
        &self,
        notice: &str,
        seen: AgentState,
        text: &str,
        caller: &Caller<'_>,
        request: u64,
    ) -> Result<PermissionReply, Refusal> {
        let forwarded = super::gateway::NoticeCaller {
            device: caller.device,
            name: caller.name,
            peer: caller.peer,
            request,
            h: caller.h,
            room: caller.room,
        };
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            PhoneOp::Reply {
                notice: notice.to_owned(),
                state: state_name(seen),
                text: text.to_owned(),
            },
            Some(forwarded),
        )?;
        if response.ok && response.deferred == Some(true) {
            return Ok(PermissionReply::Deferred);
        }
        refusal(&response)?;
        Ok(PermissionReply::Done)
    }

    fn notice_action(
        &self,
        notice: &str,
        action: &str,
        caller: &Caller<'_>,
    ) -> Result<(), Refusal> {
        let op = if action.starts_with("snooze-for:") {
            let minutes = action
                .strip_prefix("snooze-for:")
                .and_then(|s| s.parse::<u32>().ok())
                .map(|seconds| seconds.saturating_div(60))
                .unwrap_or_default();
            PhoneOp::Snooze {
                notice: notice.to_owned(),
                minutes,
            }
        } else {
            PhoneOp::Dismiss {
                notice: notice.to_owned(),
            }
        };
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            op,
            Some(super::gateway::NoticeCaller::from(caller)),
        )?;
        refusal(&response)
    }

    fn permission_details(
        &self,
        notice: &str,
        event_seq: u64,
        caller: &Caller<'_>,
    ) -> Result<Details, PromptRefusal> {
        let response = super::gateway::notice_op(
            &self.0,
            notice,
            PhoneOp::PermissionDetails {
                notice: notice.to_owned(),
                event_seq,
            },
            Some(super::gateway::NoticeCaller::from(caller)),
        )?;
        prompt_refusal(&response)?;
        response.details.map(|d| *d).ok_or(PromptRefusal::Details)
    }

    fn permission(
        &self,
        answer: &Answer<'_>,
        caller: &Caller<'_>,
    ) -> Result<PermissionReply, PromptRefusal> {
        // Verify before routing: an older draining owner may ignore `auth`.
        if !verify_permission(&self.0, answer, caller) {
            return Err(PromptRefusal::Auth);
        }
        let op = if answer.allow {
            PhoneOp::Allow {
                notice: answer.notice.to_owned(),
                event_seq: answer.event_seq,
                auth: answer.auth.to_owned(),
                details: answer
                    .details
                    .as_ref()
                    .map(permission::encode_hash)
                    .unwrap_or_default(),
            }
        } else {
            PhoneOp::Deny {
                notice: answer.notice.to_owned(),
                event_seq: answer.event_seq,
                auth: answer.auth.to_owned(),
            }
        };
        let forwarded = super::gateway::NoticeCaller {
            device: answer.device_id,
            name: answer.device,
            peer: answer.peer,
            request: answer.request,
            h: caller.h,
            room: caller.room,
        };
        let response = super::gateway::notice_op(&self.0, answer.notice, op, Some(forwarded))
            .map_err(|_| PromptRefusal::Stale)?;
        let deferred = response.ok && response.deferred == Some(true);
        prompt_refusal(&response).map_err(|refusal| match refusal {
            // Apps without details know only `stale` for an older owner.
            PromptRefusal::Unsupported if answer.details.is_none() => PromptRefusal::Stale,
            other => other,
        })?;
        Ok(if deferred {
            PermissionReply::Deferred
        } else {
            PermissionReply::Done
        })
    }
}
