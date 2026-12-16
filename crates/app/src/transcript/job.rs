//! The read job: submitted to the GUI services as a replaceable read, its
//! file reads on the filesystem pool, never on the GUI thread. One read at
//! a time, about once a second, only while the window shows.
use super::Done;
use crate::App;
use std::sync::Arc;
use std::time::{Duration, Instant};
use terminator_core::agents::conversations::Roots;
use terminator_core::agents::transcript::{POLL_INTERVAL, Tail, locate};
use terminator_core::async_service::{CancellationToken, Failure, OperationContext, Policy};

/// A missing file is searched for again after this long.
const LOCATE_RETRY: Duration = Duration::from_secs(5);
/// A read that has not come back after this long is given up.
const STUCK: Duration = Duration::from_secs(30);

impl App {
    /// Takes a finished read and starts the next one when it is due.
    /// Called on each paint of the visible window.
    pub(super) fn transcript_tick(&mut self) {
        self.transcript.take_done();
        // A new conversation in the same terminal (for example after
        // `/clear`) has a new id: read that file.
        if let Ok(Some(source)) = self.transcript_source(&self.transcript.session)
            && self.transcript.source.as_ref() != Some(&source)
        {
            let session = self.transcript.session.clone();
            self.open_transcript(&session);
        }
        let view = &mut self.transcript;
        let now = Instant::now();
        if view.tail.is_none()
            && let Some(started) = view.started
            && now.duration_since(started) >= STUCK
            && let Some((agent, _)) = &view.source
        {
            // Lost read: start over and drop its late result.
            view.generation = view.generation.wrapping_add(1);
            view.tail = Some(Tail::new(*agent));
            view.started = None;
        }
        let due = view
            .last_poll
            .is_none_or(|last| now.duration_since(last) >= POLL_INTERVAL);
        let locate_due = view.path.is_some()
            || view
                .last_locate
                .is_none_or(|last| now.duration_since(last) >= LOCATE_RETRY);
        if view.tail.is_some() && due && locate_due {
            self.start_transcript_job();
        }
    }

    fn start_transcript_job(&mut self) {
        let view = &mut self.transcript;
        let (Some((agent, id)), Some(mut tail)) = (view.source.clone(), view.tail.take()) else {
            return;
        };
        let now = Instant::now();
        view.last_poll = Some(now);
        view.started = Some(now);
        if view.path.is_none() {
            view.last_locate = Some(now);
        }
        let path = view.path.clone();
        let folders: Vec<_> = view.root.iter().cloned().collect();
        let cancel = CancellationToken::new();
        let mut context =
            OperationContext::new("transcript", view.session.clone(), Policy::ReplaceableRead);
        context.deadline = now.checked_add(STUCK);
        let slot = Arc::clone(&view.slot);
        let generation = view.generation;
        let fs = self.services.fs().clone();
        let work = cancel.clone();
        let submitted = self
            .services
            .handle()
            .submit(context, cancel.clone(), async move {
                let token = work.clone();
                let done = fs
                    .run(&work, move || {
                        let stop = || token.is_cancelled();
                        let path =
                            path.or_else(|| locate(&Roots::discover(), agent, &id, &folders));
                        let Some(file) = &path else {
                            return Ok::<_, Failure>(Done {
                                tail,
                                path,
                                turns: None,
                                error: None,
                            });
                        };
                        let (turns, error) = match tail.poll(file, &stop) {
                            Ok(changed) => (
                                changed.then(|| tail.transcript.turns().cloned().collect()),
                                None,
                            ),
                            Err(error) => (None, Some(error.to_string())),
                        };
                        Ok(Done {
                            tail,
                            path,
                            turns,
                            error,
                        })
                    })
                    .await;
                if let Ok(done) = done {
                    *slot
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some((generation, done));
                }
                Ok(Vec::new())
            });
        match submitted {
            Ok(_) => self.transcript.cancel = Some(cancel),
            Err(error) => {
                self.transcript.status = super::Status::Failed(format!("{error:#}"));
            }
        }
    }
}
