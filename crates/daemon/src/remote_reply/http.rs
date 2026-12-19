//! The phone page's HTTP routes (axum). Only these routes exist: no proxy
//! of daemon requests, no attach, spawn, worktree, shutdown or Enter.
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use std::sync::{Arc, Weak};
use terminator_core::{AgentState, now, remote_reply};

use super::{api, pairing::Refused};
use crate::server::{Shared, relock};

const PAGE: &str = include_str!("../../assets/remote_reply/index.html");
const SCRIPT: &str = include_str!("../../assets/remote_reply/app.js");
const STYLE: &str = include_str!("../../assets/remote_reply/app.css");
/// Only the page's own script and style; no inline code, frames or forms.
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
                   img-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
/// Snooze from the phone: 15 minutes.
const SNOOZE: &str = "snooze-for:900";

#[derive(Clone)]
pub(super) struct Ctx {
    pub shared: Weak<Shared>,
    /// The bound port; loopback Host headers must name it.
    pub port: u16,
}

impl Ctx {
    /// Current options while the daemon lives and the page is enabled.
    fn options(&self) -> Option<(Arc<Shared>, remote_reply::Options)> {
        let shared = self.shared.upgrade()?;
        let mut options = relock(&shared.state).settings.remote_reply.clone();
        options.port = self.port;
        let effective = terminator_core::policy::EffectivePolicy::load();
        effective.policy.apply_to_reply_options(&mut options);
        options.enabled.then_some((shared, options))
    }
}

/// Runs the listener until `stop` fires. Errors are logged without detail.
pub(super) fn serve(
    listener: std::net::TcpListener,
    shared: Weak<Shared>,
    port: u16,
    stop: tokio::sync::oneshot::Receiver<()>,
) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build();
    let result = runtime.map_err(anyhow::Error::from).and_then(|runtime| {
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener)?;
            axum::serve(listener, router(Ctx { shared, port }))
                .with_graceful_shutdown(async {
                    let _ = stop.await;
                })
                .await?;
            Ok(())
        })
    });
    if result.is_err() {
        crate::console::Console::err(format_args!("phone page listener failed"));
    }
}

pub(super) fn router(ctx: Ctx) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { page("text/html; charset=utf-8", PAGE) }),
        )
        .route("/app.js", get(|| async { page("text/javascript", SCRIPT) }))
        .route("/app.css", get(|| async { page("text/css", STYLE) }))
        .route("/api/pair", post(pair))
        .route("/api/notices", get(list))
        .route("/api/notices/{id}/screen", get(peek))
        .route("/api/notices/{id}/reply", post(reply))
        .route("/api/notices/{id}/dismiss", post(dismiss))
        .route("/api/notices/{id}/snooze", post(snooze))
        .layer(middleware::from_fn_with_state(ctx.clone(), guard))
        .layer(DefaultBodyLimit::max(8 * 1024))
        .with_state(ctx)
}

fn page(kind: &'static str, body: &'static str) -> Response {
    ([(header::CONTENT_TYPE, kind)], body).into_response()
}

/// Refuses unknown Host headers (DNS rebinding) and a disabled page, and
/// adds the security headers to every answer.
async fn guard(State(ctx): State<Ctx>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    let allowed = ctx.options().is_some_and(|(_, o)| o.host_allowed(host));
    let mut response = if allowed {
        next.run(request).await
    } else {
        StatusCode::MISDIRECTED_REQUEST.into_response()
    };
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
        (header::X_FRAME_OPTIONS, "DENY"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// The daemon and options for a request with a paired device's token in
/// `Authorization: Bearer`. Cookies and URL tokens are never read.
fn authorized(
    ctx: &Ctx,
    headers: &HeaderMap,
) -> Result<(Arc<Shared>, remote_reply::Options), StatusCode> {
    let (shared, options) = ctx.options().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let checked = relock(&shared.remote_reply.pairing).authenticate(token.trim(), now());
    match checked {
        Ok(_) => Ok((shared, options)),
        Err(Refused::Locked) => Err(StatusCode::TOO_MANY_REQUESTS),
        Err(Refused::Invalid) => Err(StatusCode::UNAUTHORIZED),
    }
}

#[derive(Deserialize)]
struct PairBody {
    code: String,
    #[serde(default)]
    name: String,
}

async fn pair(State(ctx): State<Ctx>, Json(body): Json<PairBody>) -> Response {
    let Some((shared, _)) = ctx.options() else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let paired = relock(&shared.remote_reply.pairing).pair(&body.code, &body.name, now());
    match paired {
        Ok(token) => Json(serde_json::json!({ "token": token.expose() })).into_response(),
        Err(Refused::Locked) => StatusCode::TOO_MANY_REQUESTS.into_response(),
        Err(Refused::Invalid) => StatusCode::UNAUTHORIZED.into_response(),
    }
}

async fn list(State(ctx): State<Ctx>, headers: HeaderMap) -> Response {
    let (shared, options) = match authorized(&ctx, &headers) {
        Ok(found) => found,
        Err(status) => return status.into_response(),
    };
    let notices = api::notices(&relock(&shared.state), options.include_text, now());
    Json(serde_json::json!({ "include_text": options.include_text, "notices": notices }))
        .into_response()
}

/// A read-only screen snapshot (`screen-v1`) of a listed notice's session.
async fn peek(State(ctx): State<Ctx>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let (shared, _) = match authorized(&ctx, &headers) {
        Ok(found) => found,
        Err(status) => return status.into_response(),
    };
    let session = api::peek_session(&relock(&shared.state), &id);
    let screen = session
        .ok()
        .and_then(|session| shared.runtime(&session).ok())
        .map(|runtime| relock(&runtime).parser.screen().contents());
    match screen {
        Some(text) => Json(serde_json::json!({ "text": text })).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct ReplyBody {
    text: String,
    /// The notice state the phone showed.
    state: AgentState,
}

/// Types the reply into the agent's terminal without Enter. The body is
/// read only after the token is checked.
async fn reply(
    State(ctx): State<Ctx>,
    headers: HeaderMap,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    let (shared, _) = match authorized(&ctx, &headers) {
        Ok(found) => found,
        Err(status) => return status.into_response(),
    };
    let Ok(body) = serde_json::from_slice::<ReplyBody>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(text) = remote_reply::clean_reply(&body.text) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let target = api::reply_session(&relock(&shared.state), &id, body.state);
    let session = match target {
        Ok(session) => session,
        Err(api::Refusal::NotFound) => return StatusCode::NOT_FOUND.into_response(),
        Err(api::Refusal::Stale) => return StatusCode::CONFLICT.into_response(),
    };
    let typed = tokio::task::spawn_blocking(move || {
        let runtime = shared.runtime(&session)?;
        shared.forward_input(&runtime, text.as_bytes())
    })
    .await;
    match typed {
        Ok(Ok(())) => StatusCode::NO_CONTENT.into_response(),
        _ => StatusCode::CONFLICT.into_response(),
    }
}

async fn dismiss(ctx: State<Ctx>, headers: HeaderMap, id: Path<String>) -> Response {
    notice_action(&ctx, &headers, id.0, "dismiss").await
}

async fn snooze(ctx: State<Ctx>, headers: HeaderMap, id: Path<String>) -> Response {
    notice_action(&ctx, &headers, id.0, SNOOZE).await
}

/// Dismiss or snooze through the daemon's own Notice request.
async fn notice_action(ctx: &Ctx, headers: &HeaderMap, id: String, action: &str) -> Response {
    let (shared, _) = match authorized(ctx, headers) {
        Ok(found) => found,
        Err(status) => return status.into_response(),
    };
    let action = action.to_owned();
    let done = tokio::task::spawn_blocking(move || {
        shared.handle(terminator_core::Request::Notice { id, action })
    })
    .await;
    match done {
        Ok(Ok(terminator_core::Response::Ok)) => StatusCode::NO_CONTENT.into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
