//! A single tab: navigation, evaluation, screenshots and raw page capture.

use std::time::{Duration, Instant};

use base64::Engine as _;
use serde::de::DeserializeOwned;

use crate::{
    cdp::{accessibility, browser::BrowserContextID, dom_snapshot, page, runtime, target},
    conn::Session,
    error::{CdpError, Result},
    protocol::Command,
};

/// Computed styles the observation compiler needs for visibility and
/// interactability decisions. Keep this list short: every entry is repeated
/// for every layout node in the snapshot.
pub const SNAPSHOT_STYLES: &[&str] = &[
    "display",
    "visibility",
    "opacity",
    "cursor",
    "pointer-events",
    "position",
    "background-color",
];

const LOAD_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct NavigateResult {
    pub frame_id: page::FrameId,
    /// Time from sending `Page.navigate` to the `load` event.
    pub elapsed: Duration,
}

/// Wall-clock and payload accounting for one [`Page::capture`].
#[derive(Debug, Clone, Default)]
pub struct CaptureTimings {
    /// End-to-end wall time for the whole capture.
    pub total: Duration,
    pub dom_snapshot: Duration,
    pub ax_tree: Duration,
    pub layout_metrics: Duration,
    /// Time spent deserializing the three payloads.
    pub decode: Duration,
    /// Raw JSON bytes received.
    pub bytes: usize,
}

/// Everything the observation compiler consumes, captured in one go.
#[derive(Debug, Clone)]
pub struct PageCapture {
    pub dom: dom_snapshot::CaptureSnapshotReturns,
    pub ax: accessibility::GetFullAXTreeReturns,
    pub layout: page::GetLayoutMetricsReturns,
    pub timings: CaptureTimings,
}

impl PageCapture {
    pub fn dom_node_count(&self) -> usize {
        self.dom
            .documents
            .iter()
            .map(|d| d.nodes.parent_index.as_ref().map_or(0, Vec::len))
            .sum()
    }
    pub fn layout_node_count(&self) -> usize {
        self.dom
            .documents
            .iter()
            .map(|d| d.layout.node_index.len())
            .sum()
    }
    pub fn ax_node_count(&self) -> usize {
        self.ax.nodes.len()
    }
}

/// How to issue the three capture commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    /// Pipeline all three over the socket at once.
    Parallel,
    /// One after another (what a naive client does); for comparison.
    Sequential,
}

pub struct Page {
    session: Session,
    target_id: target::TargetID,
    context_id: Option<BrowserContextID>,
}

impl Page {
    pub(crate) async fn init(
        session: Session,
        target_id: target::TargetID,
        context_id: Option<BrowserContextID>,
    ) -> Result<Self> {
        let p = Self {
            session,
            target_id,
            context_id,
        };
        let enable = page::EnableParams::default();
        let lifecycle = page::SetLifecycleEventsEnabledParams::new(true);
        tokio::try_join!(p.session.execute(&enable), p.session.execute(&lifecycle))?;
        Ok(p)
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn target_id(&self) -> &str {
        &self.target_id
    }

    /// Navigate and wait for the `load` event.
    pub async fn navigate(&self, url: &str) -> Result<NavigateResult> {
        let mut events = self.session.events();
        let t0 = Instant::now();
        let r = self
            .session
            .execute(&page::NavigateParams::new(url.to_string()))
            .await?;
        if let Some(err) = r.error_text {
            return Err(CdpError::Navigation(format!("{url}: {err}")));
        }
        // No loader id means a same-document navigation: no load event follows.
        if r.loader_id.is_some() {
            events
                .wait_for::<page::LoadEventFiredEvent>(LOAD_TIMEOUT, |_| true)
                .await?;
        }
        Ok(NavigateResult {
            frame_id: r.frame_id,
            elapsed: t0.elapsed(),
        })
    }

    /// Evaluate a JS expression (awaiting promises) and return its JSON value.
    pub async fn evaluate<T: DeserializeOwned>(&self, expression: &str) -> Result<T> {
        let mut p = runtime::EvaluateParams::new(expression.to_string());
        p.return_by_value = Some(true);
        p.await_promise = Some(true);
        let r = self.session.execute(&p).await?;
        if let Some(ex) = r.exception_details {
            let detail = ex.exception.and_then(|e| e.description).unwrap_or(ex.text);
            return Err(CdpError::Script(detail));
        }
        Ok(serde_json::from_value(
            r.result.value.unwrap_or(serde_json::Value::Null),
        )?)
    }

    /// PNG screenshot of the viewport.
    pub async fn screenshot(&self) -> Result<Vec<u8>> {
        let p = page::CaptureScreenshotParams {
            format: Some(page::CaptureScreenshotParamsFormat::Png),
            optimize_for_speed: Some(true),
            ..Default::default()
        };
        let data = self.session.execute(&p).await?.data;
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| CdpError::Script(format!("bad screenshot base64: {e}")))
    }

    /// Capture DOM snapshot + accessibility tree + layout metrics, pipelined.
    pub async fn capture(&self) -> Result<PageCapture> {
        self.capture_with(CaptureMode::Parallel).await
    }

    pub async fn capture_with(&self, mode: CaptureMode) -> Result<PageCapture> {
        let mut snap = dom_snapshot::CaptureSnapshotParams::new(
            SNAPSHOT_STYLES.iter().map(|s| s.to_string()).collect(),
        );
        snap.include_dom_rects = Some(true);
        snap.include_paint_order = Some(true);
        let ax = accessibility::GetFullAXTreeParams::default();
        let layout = page::GetLayoutMetricsParams::default();

        let t0 = Instant::now();
        let ((dom_raw, dom_t), (ax_raw, ax_t), (lay_raw, lay_t)) = match mode {
            CaptureMode::Parallel => tokio::try_join!(
                self.timed_raw(&snap),
                self.timed_raw(&ax),
                self.timed_raw(&layout)
            )?,
            CaptureMode::Sequential => (
                self.timed_raw(&snap).await?,
                self.timed_raw(&ax).await?,
                self.timed_raw(&layout).await?,
            ),
        };
        let bytes = dom_raw.get().len() + ax_raw.get().len() + lay_raw.get().len();

        let d0 = Instant::now();
        let dom: dom_snapshot::CaptureSnapshotReturns = serde_json::from_str(dom_raw.get())?;
        let mut ax: accessibility::GetFullAXTreeReturns = serde_json::from_str(ax_raw.get())?;
        let layout: page::GetLayoutMetricsReturns = serde_json::from_str(lay_raw.get())?;
        let mut decode = d0.elapsed();

        // `getFullAXTree` only covers the main frame. Same-process child
        // frames appear as extra snapshot documents; fetch their trees too.
        let mut bytes = bytes;
        if dom.documents.len() > 1 {
            let frame_ids: Vec<String> = dom.documents[1..]
                .iter()
                .filter_map(|d| dom.strings.get(d.frame_id as usize).cloned())
                .filter(|f| !f.is_empty())
                .collect();
            let reqs: Vec<_> = frame_ids
                .into_iter()
                .map(|f| accessibility::GetFullAXTreeParams {
                    frame_id: Some(f),
                    ..Default::default()
                })
                .collect();
            let results =
                futures_util::future::join_all(reqs.iter().map(|r| self.session.execute_raw(r)))
                    .await;
            let d1 = Instant::now();
            for raw in results.into_iter().flatten() {
                bytes += raw.get().len();
                if let Ok(extra) =
                    serde_json::from_str::<accessibility::GetFullAXTreeReturns>(raw.get())
                {
                    ax.nodes.extend(extra.nodes);
                }
            }
            decode += d1.elapsed();
        }

        Ok(PageCapture {
            dom,
            ax,
            layout,
            timings: CaptureTimings {
                total: t0.elapsed(),
                dom_snapshot: dom_t,
                ax_tree: ax_t,
                layout_metrics: lay_t,
                decode,
                bytes,
            },
        })
    }

    async fn timed_raw<C: Command>(
        &self,
        cmd: &C,
    ) -> Result<(Box<serde_json::value::RawValue>, Duration)> {
        let t = Instant::now();
        let raw = self.session.execute_raw(cmd).await?;
        Ok((raw, t.elapsed()))
    }

    /// Close the tab and dispose its browser context.
    pub async fn close(self) -> Result<()> {
        let conn = self.session.connection().clone();
        conn.execute(&target::CloseTargetParams::new(self.target_id.clone()))
            .await?;
        if let Some(id) = self.session.id() {
            conn.forget_session(id);
        }
        if let Some(ctx) = self.context_id {
            // Already gone if `disposeOnDetach` fired; ignore that error.
            let _ = conn
                .execute(&target::DisposeBrowserContextParams::new(ctx))
                .await;
        }
        Ok(())
    }
}
