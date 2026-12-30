//! Chat requests to the daemon, and the diff text of what comes back.
use super::super::submit::Services;
use crate::Update;
use anyhow::Result;
use terminator_core::async_service::CancellationToken;
use terminator_core::chat::ChatRequest;
use terminator_core::{Request, Response};

impl Services {
    pub(in crate::gui_services) async fn chat_job(
        &self,
        (chat, request): (String, ChatRequest),
        cancel: CancellationToken,
        updates: &mut Vec<Update>,
    ) -> Result<()> {
        let result = match self.client().rpc(Request::Chat(request.clone())).await {
            Ok(Response::Chat(state)) => self
                .cpu()
                .run(&cancel, move || Ok(crate::chat::ChatFrame::new(*state)))
                .await
                .map(|frame| Some(Box::new(frame)))
                .map_err(|e: anyhow::Error| format!("{e:#}")),
            Ok(Response::Unchanged | Response::Ok) => Ok(None),
            Ok(_) => Err("Unexpected chat response".into()),
            Err(err) => Err(format!("{err}", err = terminator_core::ErrorChain(&err))),
        };
        updates.push(Update::Chat(chat, request, result));
        Ok(())
    }
}
