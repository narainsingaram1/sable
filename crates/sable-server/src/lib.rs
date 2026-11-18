//! `sable-server`: HTTP API over a warm browser.
//!
//! ```text
//! POST   /v1/sessions                       → {session_id}
//! POST   /v1/sessions/{id}/navigate {url}   → Observation (full)
//! GET    /v1/sessions/{id}/observe?mode=auto|full|page
//! POST   /v1/sessions/{id}/act {ops:[…]}    → {report, observation, targets}
//! GET    /v1/sessions/{id}/controls         → {url, controls:[{id,class,role,name,context,states}]}
//! POST   /v1/sessions/{id}/look {id}        → {png_base64}        (crop of one control)
//! GET    /v1/sessions/{id}/screenshot       → {png_base64,width,height}
//! POST   /v1/sessions/{id}/raw {type:…}     → {ok}               (coordinate input, for baselines)
//! DELETE /v1/sessions/{id}
//! GET    /healthz
//! ```
//!
//! `observe?mode=auto` (and every `act` response) returns a *delta* against
//! the previous observation when little changed, and a full viewport
//! observation otherwise.

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::Engine as _;
use sable_act::{ActError, ActReport, Actor, ActorOptions, Program};
use sable_cdp::Browser;
use sable_observe::{RenderOptions, Rendered, Scope, delta, estimate_tokens};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

/// Fraction of changed lines above which we send a full observation.
const DELTA_MAX_RATIO: f64 = 0.4;

struct Sess {
    actor: Actor,
    last: Option<Rendered>,
}

pub struct AppState {
    browser: Browser,
    sessions: RwLock<HashMap<String, Arc<Mutex<Sess>>>>,
    next: AtomicU64,
    pub actor_opts: ActorOptions,
}

impl AppState {
    pub fn new(browser: Browser, actor_opts: ActorOptions) -> Arc<Self> {
        Arc::new(Self {
            browser,
            sessions: RwLock::new(HashMap::new()),
            next: AtomicU64::new(1),
            actor_opts,
        })
    }
}

pub struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<ActError> for ApiError {
    fn from(e: ActError) -> Self {
        ApiError(StatusCode::BAD_GATEWAY, e.to_string())
    }
}

impl From<sable_cdp::CdpError> for ApiError {
    fn from(e: sable_cdp::CdpError) -> Self {
        ApiError(StatusCode::BAD_GATEWAY, e.to_string())
    }
}

type ApiResult<T> = Result<Json<T>, ApiError>;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Observation {
    /// `full` or `delta`.
    pub kind: String,
    pub text: String,
    pub tokens_est: usize,
    pub url: String,
    pub title: String,
    pub controls: usize,
    pub capture_ms: f64,
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Full,
    Page,
}

async fn observe_into(s: &mut Sess, mode: Mode) -> Result<Observation, ApiError> {
    let t0 = Instant::now();
    let ir = s.actor.observe().await?;
    let opts = RenderOptions {
        scope: if mode == Mode::Page {
            Scope::Full
        } else {
            Scope::Viewport { margin: 0.5 }
        },
        ..Default::default()
    };
    let r = ir.render(&opts);
    let (url, title, controls) = (ir.url.clone(), ir.title.clone(), ir.controls.len());
    let (kind, text) = match (mode, &s.last) {
        (Mode::Auto, Some(prev)) => match delta(prev, &r, DELTA_MAX_RATIO) {
            Some(d) => ("delta", d.text),
            None => ("full", r.text()),
        },
        _ => ("full", r.text()),
    };
    if mode != Mode::Page {
        s.last = Some(r);
    }
    Ok(Observation {
        kind: kind.into(),
        tokens_est: estimate_tokens(&text),
        text,
        url,
        title,
        controls,
        capture_ms: t0.elapsed().as_secs_f64() * 1e3,
    })
}

async fn session(st: &AppState, id: &str) -> Result<Arc<Mutex<Sess>>, ApiError> {
    st.sessions
        .read()
        .await
        .get(id)
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no session {id}")))
}

async fn create(State(st): State<Arc<AppState>>) -> ApiResult<serde_json::Value> {
    let page = st.browser.new_page().await?;
    let actor = Actor::attach(page, st.actor_opts.clone()).await?;
    let id = format!("s{}", st.next.fetch_add(1, Ordering::Relaxed));
    st.sessions
        .write()
        .await
        .insert(id.clone(), Arc::new(Mutex::new(Sess { actor, last: None })));
    Ok(Json(serde_json::json!({ "session_id": id })))
}

async fn close(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let s = st
        .sessions
        .write()
        .await
        .remove(&id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, format!("no session {id}")))?;
    // Wait for in-flight work, then close the tab.
    let sess = Arc::try_unwrap(s)
        .map_err(|_| ApiError(StatusCode::CONFLICT, "session busy".into()))?
        .into_inner();
    sess.actor.into_page().close().await?;
    Ok(Json(serde_json::json!({ "closed": id })))
}

#[derive(Deserialize)]
struct NavReq {
    url: String,
}

async fn navigate(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<NavReq>,
) -> ApiResult<Observation> {
    let s = session(&st, &id).await?;
    let mut s = s.lock().await;
    s.actor.navigate(&req.url).await?;
    s.last = None;
    Ok(Json(observe_into(&mut s, Mode::Full).await?))
}

#[derive(Deserialize)]
struct ObsQuery {
    #[serde(default)]
    mode: Mode,
}

async fn observe(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Query(q): Query<ObsQuery>,
) -> ApiResult<Observation> {
    let s = session(&st, &id).await?;
    let mut s = s.lock().await;
    Ok(Json(observe_into(&mut s, q.mode).await?))
}

#[derive(Serialize)]
struct ActResp {
    report: ActReport,
    summary: String,
    observation: Observation,
    /// What each id in the program referred to when it ran (for skills).
    targets: HashMap<String, Target>,
}

/// A position-independent description of a control, used to find it again.
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Target {
    pub class: String,
    pub role: String,
    pub name: String,
    pub context: String,
}

fn target_of(c: &sable_observe::Control) -> Target {
    Target {
        class: c.class.prefix().to_string(),
        role: c.role.clone(),
        name: c.name.clone(),
        context: c.context.clone(),
    }
}

#[derive(Serialize)]
struct ControlOut {
    id: String,
    #[serde(flatten)]
    target: Target,
    states: Vec<String>,
}

async fn act(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(prog): Json<Program>,
) -> ApiResult<ActResp> {
    let s = session(&st, &id).await?;
    let mut s = s.lock().await;
    // Describe the targets against the observation the program was written for.
    if s.actor.ir().is_none() {
        s.actor.observe().await?;
    }
    let targets: HashMap<String, Target> = {
        let ir = s.actor.ir().expect("observed");
        prog.ops
            .iter()
            .filter_map(|op| op.target())
            .filter_map(|t| ir.target(t).map(|c| (t.to_string(), target_of(c))))
            .collect()
    };
    let report = s.actor.run(&prog).await;
    let observation = observe_into(&mut s, Mode::Auto).await?;
    Ok(Json(ActResp {
        summary: report.summary(),
        report,
        observation,
        targets,
    }))
}

#[derive(Deserialize)]
struct LookReq {
    id: String,
    #[serde(default = "default_pad")]
    pad: f64,
}
fn default_pad() -> f64 {
    24.0
}

fn png_size(png: &[u8]) -> (u32, u32) {
    if png.len() >= 24 && &png[1..4] == b"PNG" {
        let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
        let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
        (w, h)
    } else {
        (0, 0)
    }
}

fn png_json(png: Vec<u8>) -> serde_json::Value {
    let (w, h) = png_size(&png);
    serde_json::json!({
        "png_base64": base64::engine::general_purpose::STANDARD.encode(&png),
        "width": w,
        "height": h,
    })
}

async fn look(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<LookReq>,
) -> ApiResult<serde_json::Value> {
    let s = session(&st, &id).await?;
    let mut s = s.lock().await;
    Ok(Json(png_json(s.actor.look(&req.id, req.pad).await?)))
}

async fn screenshot(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let s = session(&st, &id).await?;
    let s = s.lock().await;
    Ok(Json(png_json(s.actor.screenshot().await?)))
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Raw {
    Click {
        x: f64,
        y: f64,
        #[serde(default = "one")]
        clicks: i64,
    },
    Move {
        x: f64,
        y: f64,
    },
    Type {
        text: String,
    },
    Key {
        key: String,
    },
    Scroll {
        x: f64,
        y: f64,
        #[serde(default)]
        dx: f64,
        #[serde(default)]
        dy: f64,
    },
    Wait {
        ms: u64,
    },
}
fn one() -> i64 {
    1
}

async fn raw(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<Raw>,
) -> ApiResult<serde_json::Value> {
    let s = session(&st, &id).await?;
    let s = s.lock().await;
    let a = &s.actor;
    match req {
        Raw::Click { x, y, clicks } => a.raw_click(x, y, clicks).await?,
        Raw::Move { x, y } => a.raw_move(x, y).await?,
        Raw::Type { text } => a.raw_type(&text).await?,
        Raw::Key { key } => a.raw_key(&key).await?,
        Raw::Scroll { x, y, dx, dy } => a.raw_scroll(x, y, dx, dy).await?,
        Raw::Wait { ms } => {
            tokio::time::sleep(std::time::Duration::from_millis(ms.min(10_000))).await
        }
    }
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Every control on the page (fresh observation), as structured data.
async fn controls(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> ApiResult<serde_json::Value> {
    let s = session(&st, &id).await?;
    let mut s = s.lock().await;
    let ir = s.actor.observe().await?;
    let list: Vec<ControlOut> = ir
        .controls
        .iter()
        .map(|c| ControlOut {
            id: c.id.clone(),
            target: target_of(c),
            states: c.states.clone(),
        })
        .collect();
    Ok(Json(serde_json::json!({ "url": ir.url, "controls": list })))
}

async fn health(State(st): State<Arc<AppState>>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "sessions": st.sessions.read().await.len() }))
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/healthz", get(health))
        .route("/v1/sessions", post(create))
        .route("/v1/sessions/{id}", axum::routing::delete(close))
        .route("/v1/sessions/{id}/navigate", post(navigate))
        .route("/v1/sessions/{id}/observe", get(observe))
        .route("/v1/sessions/{id}/act", post(act))
        .route("/v1/sessions/{id}/controls", get(controls))
        .route("/v1/sessions/{id}/look", post(look))
        .route("/v1/sessions/{id}/screenshot", get(screenshot))
        .route("/v1/sessions/{id}/raw", post(raw))
        .with_state(state)
}
