//! `sable-observe`: compile a live page into a compact, diffable observation.
//!
//! ```no_run
//! # async fn demo(page: &sable_cdp::Page) -> sable_cdp::Result<()> {
//! let cap = page.capture().await?;
//! let ir = sable_observe::compile(&cap, &Default::default());
//! let obs = ir.render(&Default::default());
//! println!("{}", obs.text());
//! let target = ir.target("b7c2a"); // → backend node id + bounds for acting
//! # Ok(()) }
//! ```

mod ax;
mod build;
mod diff;
mod dom;
mod ids;
mod render;
mod role;

use std::collections::HashMap;

pub use build::{BuildOptions, Control};
pub use diff::{Delta, delta};
pub use dom::Rect;
pub use render::{RenderOptions, Rendered, Scope, format_control};
pub use role::{BlockRole, CtrlClass};

use sable_cdp::PageCapture;

/// Truncate to `limit` characters, appending `…` when cut.
pub(crate) fn truncate(s: &str, limit: usize) -> String {
    if s.chars().count() <= limit {
        return s.to_string();
    }
    let mut out: String = s.chars().take(limit.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The compiled page.
#[derive(Debug, Clone)]
pub struct PageIr {
    pub url: String,
    pub title: String,
    /// Scroll offset (x, y) in CSS px.
    pub scroll: (f64, f64),
    /// Viewport size (w, h).
    pub viewport: (f64, f64),
    /// Document size (w, h).
    pub content: (f64, f64),
    pub root: build::Block,
    pub controls: Vec<Control>,
    by_id: HashMap<String, usize>,
    pub stats: Stats,
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub dom_nodes: usize,
    pub ax_nodes: usize,
    pub controls: usize,
    pub compile: std::time::Duration,
}

impl PageIr {
    pub fn render(&self, opts: &RenderOptions) -> Rendered {
        render::render(self, opts)
    }

    pub fn target(&self, id: &str) -> Option<&Control> {
        self.by_id.get(id).map(|&i| &self.controls[i])
    }

    /// Look a control up by backend node id (e.g. after an action).
    pub fn by_backend(&self, backend_node_id: i64) -> Option<&Control> {
        self.controls
            .iter()
            .find(|c| c.backend_node_id == backend_node_id)
    }
}

/// Compile a capture into a [`PageIr`].
pub fn compile(cap: &PageCapture, opts: &BuildOptions) -> PageIr {
    let t0 = std::time::Instant::now();
    let dom = dom::Dom::decode(&cap.dom);
    let ax = ax::AxIndex::build(&cap.ax);
    let vp = &cap.layout.css_layout_viewport;
    let viewport = (vp.client_width as f64, vp.client_height as f64);
    let built = build::build(&dom, &ax, opts, viewport);
    let mut controls = built.controls;
    ids::assign(&built.root, &mut controls);
    let by_id = controls
        .iter()
        .enumerate()
        .map(|(i, c)| (c.id.clone(), i))
        .collect();
    PageIr {
        url: dom.url.to_string(),
        title: dom.title.to_string(),
        scroll: dom.scroll,
        viewport,
        content: dom.content,
        stats: Stats {
            dom_nodes: dom.nodes.len(),
            ax_nodes: ax.len(),
            controls: controls.len(),
            compile: t0.elapsed(),
        },
        root: built.root,
        controls,
        by_id,
    }
}

/// Rough token estimate (≈4 chars/token for English + markup). Use the
/// Claude `count_tokens` endpoint for exact numbers.
pub fn estimate_tokens(text: &str) -> usize {
    text.len().div_ceil(4)
}

/// Image tokens for a screenshot of `w`×`h` px on current Claude models
/// (computer-use docs: ⌈w/28⌉ × ⌈h/28⌉ visual tokens).
pub fn estimate_image_tokens(w: f64, h: f64) -> usize {
    ((w / 28.0).ceil() * (h / 28.0).ceil()) as usize
}
