mod editor;
mod lifecycle;
mod local_history;
mod notifications;
mod prepare;
mod projects;
mod remote;
mod sessions;
mod ssh_worktree;
mod vnc;
mod worktrees;

use anyhow::{Result, bail};
use std::sync::{Arc, atomic::Ordering};
use terminator_core::*;

use super::super::shared::{Shared, relock};
use crate::Launch;

/// What a request handler produced.
#[expect(
    clippy::large_enum_variant,
    reason = "short-lived return value; boxing would allocate on every reply"
)]
enum Outcome {
    /// Reply as-is, without persisting state.
    Reply(Response),
    /// State changed: save the shared workspace and persist before replying `Ok`.
    Changed,
    /// High-rate state change (agent hooks): reply `Ok` now; the generation
    /// worker persists within about a second, and any earlier persist
    /// carries it too. Losing it in a crash costs only recent hook state.
    Deferred,
}

impl Shared {
    pub(crate) fn handle(self: &Arc<Self>, mut request: Request) -> Result<Response> {
        // Every shell prompt reports its cwd; skip the coordination lock and
        // the persist when nothing changed.
        if let Request::Cwd { session, path } = &request
            && self.cwd_unchanged(session, path)
        {
            return Ok(Response::Ok);
        }
        self.vnc_keychain_unlocked(&mut request)?;
        // A settings change that turns terminal access off must not interleave
        // with a queued phone `term_create` authorization check.
        let settings_write = matches!(&request, Request::Settings(_) | Request::RelaySettings(_));
        let _settings_authorization = if settings_write {
            Some(self.remote_relay.lock_authorization()?)
        } else {
            None
        };
        let prepared = self.prepare_request(&request)?;
        if let Some(response) = prepared.early {
            return Ok(response);
        }
        let mut coordination = prepared.coordination;
        let outcome = match request {
            Request::WorktreeAdd {
                project,
                path,
                branch,
                start,
            } => self.on_worktree_add(
                worktrees::WorktreeAddInput {
                    project,
                    path,
                    branch,
                    start,
                },
                &mut coordination,
            )?,
            Request::SshWorktreeAdd(add) => {
                let reply = self.on_ssh_worktree_add(&add, &mut coordination)?;
                self.commit_change(prepared.shared_write)?;
                drop(coordination);
                return Ok(reply);
            }
            request => self.dispatch(request)?,
        };
        let _coordination = coordination;
        match outcome {
            Outcome::Reply(response) => Ok(response),
            Outcome::Changed => self.commit_change(prepared.shared_write),
            Outcome::Deferred if prepared.shared_write => self.commit_change(true),
            Outcome::Deferred => {
                self.persist_pending.store(true, Ordering::Release);
                Ok(Response::Ok)
            }
        }
    }

    fn commit_change(&self, shared_write: bool) -> Result<Response> {
        if shared_write && let Some(paths) = &self.catalog_paths {
            // Copy under the lock, write without it: the caller holds the
            // coordination lock, so no other catalog write interleaves.
            let state = relock(&self.state).clone();
            generations::Catalog::open(paths)?.save_workspace(&state)?;
        }
        self.persist()?;
        Ok(Response::Ok)
    }

    // sarah-allow(large_function): one-line dispatch arms over every IPC request variant
    fn dispatch(self: &Arc<Self>, request: Request) -> Result<Outcome> {
        match request {
            Request::VncProfileSave { profile, .. } => self.on_vnc_profile_save(profile),
            Request::VncForgetCredential { id } => self.on_vnc_forget_credential(&id),
            Request::VncTransfer { session, transfer } => self.on_vnc_transfer(&session, transfer),
            Request::VncTransferStatus { session, id } => {
                self.on_vnc_transfer_status(&session, &id)
            }
            Request::VncProfileRemove { id } => self.on_vnc_profile_remove(&id),
            Request::VncConnect {
                options,
                project,
                profile_id,
                host,
                port,
                username,
                password,
                shared,
                view_only,
                label,
            } => self.on_vnc_connect(crate::vnc_session::VncConnectSpec {
                options,
                project,
                profile_id,
                host,
                port,
                username,
                password,
                shared,
                view_only,
                label,
            }),
            Request::VncDisconnect { session } => self.on_vnc_disconnect(&session),
            Request::VncInput { session, events } => self.on_vnc_input(&session, events),
            Request::VncFrame {
                session,
                since,
                regions,
                shm,
            } => self.on_vnc_frame(crate::vnc_session::VncFrameRequest {
                session: &session,
                since,
                regions,
                shm,
            }),
            Request::RemoteAppsConnect { project } => Ok(Outcome::Reply(Response::RemoteApps(
                Box::new(self.remote_apps_connect(&project)?),
            ))),
            Request::RemoteAppsDisconnect { session } => {
                self.remote_apps_disconnect(&session)?;
                Ok(Outcome::Reply(Response::Ok))
            }
            Request::RemoteAppsInput { session, messages } => {
                self.remote_apps_input(&session, messages)?;
                Ok(Outcome::Reply(Response::Ok))
            }
            Request::RemoteAppsClipboard {
                session,
                text,
                then,
            } => {
                self.remote_apps_clipboard(&session, text, then)?;
                Ok(Outcome::Reply(Response::Ok))
            }
            Request::RemoteAppsState {
                session,
                since,
                wait_ms,
            } => Ok(Outcome::Reply(
                self.remote_apps_state(&session, since, wait_ms)?
                    .map_or(Response::Unchanged, |s| Response::RemoteApps(Box::new(s))),
            )),
            Request::Chat(chat) => Ok(Outcome::Reply(self.on_chat(chat)?)),
            Request::PruneHistory { budget } => self.on_prune_history(budget),
            Request::Archived {
                generation,
                request,
            } => self
                .handle_archived(generation, request)
                .map(Outcome::Reply),
            Request::CloseIdleSessions {
                generation,
                sessions,
            } => self.close_idle(generation, sessions).map(Outcome::Reply),
            Request::ShellCommand { session } => self.on_shell_command(&session),
            Request::ShellPrompt { session, .. } => self.on_shell_prompt(&session),
            Request::WorktreeList { project } => self.on_worktree_list(&project),
            Request::WorktreeRemove { project } => self.on_worktree_remove(&project),
            Request::Screen { session } => self.on_screen(&session),
            Request::CommandBlocks { session, since } => self.on_command_blocks(&session, since),
            Request::Snapshot => Ok(self.on_snapshot()),
            Request::SessionForPids { pids } => Ok(self.on_session_for_pids(&pids)),
            Request::Heartbeat { focused } => Ok(self.on_heartbeat(focused)),
            Request::CreateRemoteAgent(agent) => self.on_create(super::sessions::CreateInput {
                project: agent.project,
                cwd: None,
                file: None,
                line: None,
                column: None,
                launch: Launch::RemoteAgent {
                    transport: agent.transport,
                    another: agent.another,
                },
                seed: None,
            }),
            Request::RemoteAgent { session, action } => {
                Ok(Outcome::Reply(self.remote_agent(&session, *action)?))
            }
            Request::Create {
                project,
                cwd,
                file,
                line,
                column,
                editor,
            } => self.on_create(super::sessions::CreateInput {
                project,
                cwd,
                file,
                line,
                column,
                launch: if editor {
                    Launch::Editor
                } else {
                    Launch::Shell
                },
                seed: None,
            }),
            Request::CreateReview {
                project,
                cwd,
                path,
                staged,
            } => self.on_create(super::sessions::CreateInput {
                project,
                cwd: Some(cwd),
                file: Some(path),
                line: None,
                column: None,
                launch: Launch::Review { staged },
                seed: None,
            }),
            Request::ProbeRemoteProject { project } => self.on_probe_remote_project(&project),
            Request::ScanHostKey { ssh } => self.on_scan_host_key(&ssh),
            Request::TrustHostKey { ssh, keys } => self.on_trust_host_key(&ssh, &keys),
            Request::SshSignIn { ssh } => {
                self.ssh_sign_in(&ssh)?;
                Ok(Outcome::Reply(Response::Ok))
            }
            Request::SshSignInStatus { ssh } => Ok(Outcome::Reply(Response::SshPrompt(
                self.ssh_sign_in_prompt(&ssh),
            ))),
            Request::AnswerSshPrompt { ssh, id, answer } => {
                self.answer_ssh_prompt(&ssh, id, answer)?;
                Ok(Outcome::Reply(Response::Ok))
            }
            Request::RemoteProject { project, operation } => {
                self.on_remote_project(&project, operation)
            }
            Request::AddRemoteProject { project } => self.on_add_remote_project(project),
            Request::RemoveRemoteProject { project } => self.on_remove_remote_project(&project),
            Request::SetRemoteProjectGroup { project, group } => {
                self.on_set_remote_project_group(&project, group.as_deref())
            }
            Request::UpdateRemoteProject { project } => self.on_update_remote_project(project),
            Request::SetRemoteProjectForwards { project, forwards } => {
                self.on_set_remote_project_forwards(&project, forwards)
            }
            Request::StartForward {
                project,
                local_port,
            } => self.on_start_forward(&project, local_port),
            Request::StopForward {
                project,
                local_port,
            } => self.on_stop_forward(&project, local_port),
            Request::ForwardStatus => Ok(self.on_forward_status()),
            Request::AddProject { path } => self.on_add_project(&path),
            Request::SaveLayout { project, layout } => self.on_save_layout(&project, layout),
            Request::SelectProject { project } => self.on_select_project(project),
            Request::SetInitCommand { project, command } => {
                self.on_set_init_command(&project, command.as_deref())
            }
            Request::Cwd { session, path } => self.on_cwd(&session, path),
            Request::Focus { session } => Ok(self.on_focus(&session)),
            Request::Notice { id, action } => self.on_notice(&id, &action),
            Request::TerminalNotify {
                session,
                title,
                body,
            } => self.on_terminal_notify(&session, &title, &body),
            Request::DismissTerminalNotice { id } => self.on_dismiss_terminal_notice(&id),
            Request::QuotaNotify {
                session,
                title,
                inbox,
                os,
                ntfy,
            } => self.on_quota_notify(&session, &title, [inbox, os, ntfy]),
            Request::Settings(settings) => self.on_settings(settings),
            Request::RelaySettings(update) => {
                // Both the authorization and workspace locks are held here.
                let mut settings = relock(&self.state).settings.clone();
                update.apply(&mut settings.remote_relay);
                self.on_settings(settings)
            }
            Request::Hook(event) => self.on_new_hook(event),
            Request::HookUsage(event) => self.on_hook_usage(&event),
            Request::Rename { session, label } => self.on_rename(&session, label),
            Request::Stop { session } => self.on_stop(&session),
            Request::Remove { session } => self.on_remove(session),
            Request::History { session } => self.on_history(&session),
            Request::ClearHistory { session } => self.on_clear_history(session),
            Request::EditorSave { session } => self.on_editor_save(&session),
            Request::EditorCompare { session } => self.on_editor_compare(&session),
            Request::EditorStatus { session } => self.on_editor_status(&session),
            Request::Shutdown | Request::ShutdownIfIdle => self.on_shutdown(),
            Request::RetireIfDraining => self.on_retire_if_draining(),
            Request::LocalHistoryList { path } => self.on_local_history_list(&path),
            Request::LocalHistoryPage {
                path,
                offset,
                limit,
            } => self.on_local_history_page(&path, offset, limit),
            Request::NtfyToken { token } => self.on_ntfy_token(token),
            request @ Request::CreateRestored { .. } => self.on_create_restored(request),
            Request::LocalHistoryRead { path, id } => self.on_local_history_read(&path, &id),
            Request::LocalHistoryLabel { project, label } => {
                self.on_local_history_label(&project, label)
            }
            Request::LocalHistoryRevert { path, id } => self.on_local_history_revert(&path, &id),
            Request::LocalHistoryTurn { session } => self.on_local_history_turn(&session),
            Request::SetSessionParent { session, parent } => {
                self.on_set_session_parent(&session, &parent)
            }
            Request::RemoteReply(control) => {
                let effective = terminator_core::policy::EffectivePolicy::load();
                if matches!(control, terminator_core::remote_reply::Control::Pair)
                    && (effective.policy.disable_phone_page || effective.error.is_some())
                {
                    anyhow::bail!("The phone page is disabled by your organization.");
                }
                Ok(Outcome::Reply(Response::RemoteReply(
                    self.remote_reply.control(control)?,
                )))
            }
            Request::RemoteRelay(control) => {
                // Same-user IPC can reach this control path. Approve and
                // Full control stay explicit desktop actions in the GUI
                // (typed 6-digit code / scope menu) and remain available
                // from `terminator-hook relay` automation; a mandatory UI
                // round trip would break those clients without a protocol
                // capability. If a stronger local confirmation becomes
                // available, gate Control::Approve and
                // Control::SetScope { scope: Control } here.
                let effective = terminator_core::policy::EffectivePolicy::load();
                if effective.policy.disable_terminal
                    && matches!(
                        &control,
                        terminator_core::remote_relay::Control::SetScope { scope, .. }
                            if *scope != terminator_core::remote_relay::Scope::Notices
                    )
                {
                    anyhow::bail!("Terminal access is disabled by your organization.");
                }
                let mut options = relock(&self.state).settings.remote_relay.clone();
                effective.policy.apply_to_relay_options(&mut options);
                Ok(Outcome::Reply(Response::RemoteRelay(Box::new(
                    self.remote_relay.control(control, &options)?,
                ))))
            }
            Request::RelayGateway(call) => {
                let mut call = *call;
                // Never trust options or identity fields from IPC alone: the
                // target generation's local relay settings and managed policy
                // are authoritative for notice text and terminal access.
                let gate = crate::relay::bridge::local_gate(self);
                call.include_text = call.include_text && gate.include_text;
                call.terminal = call.terminal && gate.terminal;
                let now = crate::relay::now_ms();
                if call.now_ms == 0 || call.now_ms.abs_diff(now) > 60_000 {
                    call.now_ms = now;
                }
                call.caller.name.clear();
                if call.preferred_stream == Some(0) {
                    call.preferred_stream = None;
                }
                let identity = self.remote_relay.identity()?;
                let validate = matches!(
                    &call.op,
                    remote_relay::GatewayOp::Phone { .. } | remote_relay::GatewayOp::Input { .. }
                );
                if call.room.is_empty() && !validate {
                    call.room.clone_from(&identity.room_id);
                } else if call.room != identity.room_id {
                    bail!("Relay room mismatch");
                }
                if validate && !call.caller.device.is_empty() {
                    self.remote_relay.refresh_store();
                    let stored = relock(&self.remote_relay.store)
                        .find(&call.caller.device)
                        .cloned()
                        .ok_or_else(|| anyhow::anyhow!("Unknown relay device"))?;
                    let key = terminator_relay_proto::keys::unb64(&stored.public_key)
                        .map_err(|_| anyhow::anyhow!("Bad stored relay key"))?;
                    anyhow::ensure!(
                        terminator_relay_proto::keys::device_id(&key)
                            .ok()
                            .as_deref()
                            == Some(stored.id.as_str()),
                        "Bad stored relay device id"
                    );
                    let peer = terminator_relay_proto::keys::unb64_array::<16>(&stored.id)
                        .map_err(|_| anyhow::anyhow!("Bad stored relay device id"))?;
                    anyhow::ensure!(call.caller.peer == peer, "Relay caller peer mismatch");
                    anyhow::ensure!(call.caller.h.len() == 32, "Relay caller session mismatch");
                    call.caller.name = stored.name;
                } else if validate
                    && !matches!(
                        &call.op,
                        remote_relay::GatewayOp::Phone {
                            op: terminator_relay_proto::app::PhoneOp::List,
                            ..
                        }
                    )
                {
                    bail!("Relay caller is missing");
                }
                Ok(Outcome::Reply(Response::RelayGateway(Box::new(
                    crate::relay::bridge::handle(self, call)?,
                ))))
            }
            _ => bail!("Request requires an attached stream"),
        }
    }
}
