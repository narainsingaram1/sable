//! Decode a `DOMSnapshot.captureSnapshot` result into a navigable arena.
//!
//! The snapshot is columnar (parallel arrays + a string table). We turn it
//! into one `Node` per DOM node, borrowing all strings from the capture, and
//! stitch same-process iframe documents under their `<iframe>` element with
//! their geometry translated into top-level page coordinates.

use sable_cdp::{SNAPSHOT_STYLES, cdp::dom_snapshot as ds};

/// Axis-aligned rectangle in CSS pixels, page coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn from_slice(v: &[f64]) -> Self {
        match v {
            [x, y, w, h, ..] => Rect {
                x: *x,
                y: *y,
                w: *w,
                h: *h,
            },
            _ => Rect::default(),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let x0 = self.x.min(o.x);
        let y0 = self.y.min(o.y);
        let x1 = (self.x + self.w).max(o.x + o.w);
        let y1 = (self.y + self.h).max(o.y + o.h);
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }
    pub fn translate(&self, dx: f64, dy: f64) -> Rect {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            ..*self
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    Element,
    Text,
    Document,
    Fragment,
    Other,
}

/// Computed style subset (see [`SNAPSHOT_STYLES`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct Style<'a> {
    pub display: &'a str,
    pub visibility: &'a str,
    pub opacity: f32,
    pub cursor_pointer: bool,
    pub pointer_events_none: bool,
    pub position: &'a str,
    pub bg_alpha: f32,
}

impl Style<'_> {
    pub fn visible(&self) -> bool {
        self.visibility != "hidden" && self.visibility != "collapse"
    }
    /// Starts a new line in a text rendering.
    pub fn is_block_level(&self) -> bool {
        matches!(
            self.display,
            "block"
                | "flex"
                | "grid"
                | "list-item"
                | "table"
                | "flow-root"
                | "table-row"
                | "table-caption"
                | "table-row-group"
                | "table-header-group"
                | "table-footer-group"
                | "-webkit-box"
        )
    }
    pub fn is_positioned(&self) -> bool {
        matches!(self.position, "fixed" | "absolute" | "sticky")
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Layout<'a> {
    pub bounds: Rect,
    pub style: Style<'a>,
    pub paint_order: i64,
    /// Rendered text (whitespace collapsed, text-transform applied).
    pub text: &'a str,
}

#[derive(Debug, Clone)]
pub struct Node<'a> {
    pub kind: NodeKind,
    /// Lower-case tag name for elements; `#text` etc. otherwise.
    pub tag: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub attrs: Vec<(&'a str, &'a str)>,
    /// Raw node value (text nodes).
    pub value: &'a str,
    /// Current form-control value, if any.
    pub input_value: Option<&'a str>,
    pub backend_id: i64,
    pub layout: Option<Layout<'a>>,
    pub checked: bool,
    pub selected: bool,
    pub clickable: bool,
    /// `::before` / `::after` and other pseudo elements.
    pub pseudo: bool,
    pub doc: usize,
    /// Pre/post DFS order for O(1) ancestor tests.
    pub tin: u32,
    pub tout: u32,
}

impl<'a> Node<'a> {
    pub fn attr(&self, name: &str) -> Option<&'a str> {
        self.attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| *v)
    }
    pub fn has_attr(&self, name: &str) -> bool {
        self.attr(name).is_some()
    }
}

/// A decoded snapshot.
pub struct Dom<'a> {
    pub nodes: Vec<Node<'a>>,
    pub root: usize,
    pub url: &'a str,
    pub title: &'a str,
    pub scroll: (f64, f64),
    pub content: (f64, f64),
}

fn rare_bool(r: &Option<ds::RareBooleanData>, n: usize) -> Vec<bool> {
    let mut v = vec![false; n];
    if let Some(r) = r {
        for &i in &r.index {
            if let Some(slot) = v.get_mut(i as usize) {
                *slot = true;
            }
        }
    }
    v
}

fn bool_from(r: &ds::RareBooleanData, n: usize) -> Vec<bool> {
    rare_bool(&Some(r.clone()), n)
}

fn parse_alpha(color: &str) -> f32 {
    // "rgb(r, g, b)" → 1, "rgba(r, g, b, a)" → a, "transparent" → 0
    let c = color.trim();
    if c.is_empty() || c == "transparent" {
        return 0.0;
    }
    if let Some(inner) = c.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        return inner
            .rsplit(',')
            .next()
            .and_then(|a| a.trim().parse::<f32>().ok())
            .unwrap_or(1.0);
    }
    if let Some(inner) = c.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        // Modern syntax: "rgb(0 0 0 / 0.5)"
        if let Some((_, a)) = inner.split_once('/') {
            return a.trim().trim_end_matches('%').parse::<f32>().unwrap_or(1.0);
        }
        return 1.0;
    }
    1.0
}

impl<'a> Dom<'a> {
    pub fn decode(snap: &'a ds::CaptureSnapshotReturns) -> Dom<'a> {
        let strings = &snap.strings;
        let s = |i: i64| -> &'a str {
            if i < 0 {
                ""
            } else {
                strings.get(i as usize).map(String::as_str).unwrap_or("")
            }
        };
        let style_idx = |name: &str| SNAPSHOT_STYLES.iter().position(|x| *x == name);
        let (i_disp, i_vis, i_op, i_cur, i_pe, i_pos, i_bg) = (
            style_idx("display"),
            style_idx("visibility"),
            style_idx("opacity"),
            style_idx("cursor"),
            style_idx("pointer-events"),
            style_idx("position"),
            style_idx("background-color"),
        );

        let mut nodes: Vec<Node<'a>> = Vec::new();
        let mut doc_base = Vec::with_capacity(snap.documents.len());
        // (iframe node global index, child document index)
        let mut frame_links: Vec<(usize, usize)> = Vec::new();

        for (di, d) in snap.documents.iter().enumerate() {
            let base = nodes.len();
            doc_base.push(base);
            let nt = &d.nodes;
            let n = nt.parent_index.as_ref().map_or(0, Vec::len);
            let get = |v: &Option<Vec<i64>>, i: usize| v.as_ref().and_then(|v| v.get(i).copied());

            let checked = nt
                .input_checked
                .as_ref()
                .map(|r| bool_from(r, n))
                .unwrap_or_else(|| vec![false; n]);
            let selected = nt
                .option_selected
                .as_ref()
                .map(|r| bool_from(r, n))
                .unwrap_or_else(|| vec![false; n]);
            let clickable = nt
                .is_clickable
                .as_ref()
                .map(|r| bool_from(r, n))
                .unwrap_or_else(|| vec![false; n]);
            let mut input_value: Vec<Option<&'a str>> = vec![None; n];
            if let Some(r) = &nt.input_value {
                for (k, &i) in r.index.iter().enumerate() {
                    if let (Some(slot), Some(&v)) =
                        (input_value.get_mut(i as usize), r.value.get(k))
                    {
                        *slot = Some(s(v));
                    }
                }
            }
            let mut pseudo = vec![false; n];
            if let Some(r) = &nt.pseudo_type {
                for &i in &r.index {
                    if let Some(p) = pseudo.get_mut(i as usize) {
                        *p = true;
                    }
                }
            }
            if let Some(r) = &nt.content_document_index {
                for (k, &i) in r.index.iter().enumerate() {
                    if let Some(&child) = r.value.get(k) {
                        frame_links.push((base + i as usize, child as usize));
                    }
                }
            }

            for i in 0..n {
                let node_type = get(&nt.node_type, i).unwrap_or(0);
                let kind = match node_type {
                    1 => NodeKind::Element,
                    3 => NodeKind::Text,
                    9 => NodeKind::Document,
                    11 => NodeKind::Fragment,
                    _ => NodeKind::Other,
                };
                let name = nt
                    .node_name
                    .as_ref()
                    .and_then(|v| v.get(i))
                    .map(|&x| s(x))
                    .unwrap_or("");
                let attrs = nt
                    .attributes
                    .as_ref()
                    .and_then(|v| v.get(i))
                    .map(|a| {
                        a.chunks(2)
                            .filter(|c| c.len() == 2)
                            .map(|c| (s(c[0]), s(c[1])))
                            .collect()
                    })
                    .unwrap_or_default();
                let parent = get(&nt.parent_index, i)
                    .filter(|&p| p >= 0)
                    .map(|p| base + p as usize);
                nodes.push(Node {
                    kind,
                    tag: name.to_ascii_lowercase(),
                    parent,
                    children: Vec::new(),
                    attrs,
                    value: nt
                        .node_value
                        .as_ref()
                        .and_then(|v| v.get(i))
                        .map(|&x| s(x))
                        .unwrap_or(""),
                    input_value: input_value[i],
                    backend_id: nt
                        .backend_node_id
                        .as_ref()
                        .and_then(|v| v.get(i))
                        .copied()
                        .unwrap_or(0),
                    layout: None,
                    checked: checked[i],
                    selected: selected[i],
                    clickable: clickable[i],
                    pseudo: pseudo[i],
                    doc: di,
                    tin: 0,
                    tout: 0,
                });
            }

            let lt = &d.layout;
            for (li, &ni) in lt.node_index.iter().enumerate() {
                let Some(node) = nodes.get_mut(base + ni as usize) else {
                    continue;
                };
                let st = lt.styles.get(li);
                let sv = |idx: Option<usize>| -> &'a str {
                    idx.and_then(|k| st.and_then(|st| st.get(k)))
                        .map(|&x| s(x))
                        .unwrap_or("")
                };
                let style = Style {
                    display: sv(i_disp),
                    visibility: sv(i_vis),
                    opacity: sv(i_op).parse().unwrap_or(1.0),
                    cursor_pointer: sv(i_cur) == "pointer",
                    pointer_events_none: sv(i_pe) == "none",
                    position: sv(i_pos),
                    bg_alpha: parse_alpha(sv(i_bg)),
                };
                // Pseudo elements / anonymous boxes can map several layout
                // objects to one node; keep the first (principal) box but
                // grow its bounds to cover all fragments.
                let bounds = Rect::from_slice(lt.bounds.get(li).map(Vec::as_slice).unwrap_or(&[]));
                let text = lt.text.get(li).map(|&t| s(t)).unwrap_or("");
                match &mut node.layout {
                    Some(l) => l.bounds = l.bounds.union(&bounds),
                    None => {
                        node.layout = Some(Layout {
                            bounds,
                            style,
                            paint_order: lt
                                .paint_orders
                                .as_ref()
                                .and_then(|p| p.get(li))
                                .copied()
                                .unwrap_or(0),
                            text,
                        })
                    }
                }
            }
        }

        // Parent → children.
        for i in 0..nodes.len() {
            if let Some(p) = nodes[i].parent {
                nodes[p].children.push(i);
            }
        }

        // Stitch iframe documents under their frame element and translate
        // their geometry into top-level page coordinates (parents first).
        let mut offset = vec![(0.0f64, 0.0f64); snap.documents.len()];
        let mut pending = frame_links.clone();
        let mut resolved = vec![false; snap.documents.len()];
        if !resolved.is_empty() {
            resolved[0] = true;
        }
        while !pending.is_empty() {
            let before = pending.len();
            pending.retain(|&(frame_node, child_doc)| {
                let parent_doc = nodes[frame_node].doc;
                if !resolved.get(parent_doc).copied().unwrap_or(false)
                    || child_doc >= doc_base.len()
                {
                    return true;
                }
                let (px, py) = offset[parent_doc];
                let fb = nodes[frame_node]
                    .layout
                    .map(|l| l.bounds)
                    .unwrap_or_default();
                offset[child_doc] = (px + fb.x, py + fb.y);
                resolved[child_doc] = true;
                false
            });
            if pending.len() == before {
                break; // orphaned documents; leave untranslated
            }
        }
        for n in nodes.iter_mut() {
            let (dx, dy) = offset[n.doc];
            if dx != 0.0 || dy != 0.0 {
                if let Some(l) = &mut n.layout {
                    l.bounds = l.bounds.translate(dx, dy);
                }
            }
        }
        for &(frame_node, child_doc) in &frame_links {
            if let Some(&root) = doc_base.get(child_doc) {
                if root < nodes.len() {
                    nodes[root].parent = Some(frame_node);
                    nodes[frame_node].children.push(root);
                }
            }
        }

        // DFS numbering for ancestor checks.
        let root = 0;
        if !nodes.is_empty() {
            let mut t = 0u32;
            let mut stack: Vec<(usize, bool)> = vec![(root, false)];
            while let Some((i, done)) = stack.pop() {
                if done {
                    nodes[i].tout = t;
                    t += 1;
                    continue;
                }
                nodes[i].tin = t;
                t += 1;
                stack.push((i, true));
                for &c in nodes[i].children.iter().rev() {
                    stack.push((c, false));
                }
            }
        }

        let d0 = snap.documents.first();
        Dom {
            nodes,
            root,
            url: d0.map(|d| s(d.document_url)).unwrap_or(""),
            title: d0.map(|d| s(d.title)).unwrap_or(""),
            scroll: d0
                .map(|d| {
                    (
                        d.scroll_offset_x.unwrap_or(0.0),
                        d.scroll_offset_y.unwrap_or(0.0),
                    )
                })
                .unwrap_or_default(),
            content: d0
                .map(|d| {
                    (
                        d.content_width.unwrap_or(0.0),
                        d.content_height.unwrap_or(0.0),
                    )
                })
                .unwrap_or_default(),
        }
    }

    pub fn is_ancestor(&self, a: usize, b: usize) -> bool {
        let (na, nb) = (&self.nodes[a], &self.nodes[b]);
        na.tin <= nb.tin && nb.tout <= na.tout
    }

    /// Concatenated raw text of a subtree, ignoring layout (e.g. `<option>`s
    /// of a closed `<select>`, which have no boxes).
    pub fn raw_text(&self, i: usize, limit: usize) -> String {
        let mut out = String::new();
        let mut stack = vec![i];
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n];
            if node.kind == NodeKind::Text {
                for w in node.value.split_whitespace() {
                    if !out.is_empty() {
                        out.push(' ');
                    }
                    out.push_str(w);
                }
                if out.len() >= limit {
                    break;
                }
            } else {
                stack.extend(node.children.iter().rev().copied());
            }
        }
        crate::truncate(&out, limit)
    }

    /// Concatenated rendered text of a subtree (for name fallbacks).
    pub fn text_content(&self, i: usize, limit: usize) -> String {
        let mut out = String::new();
        let mut stack = vec![i];
        while let Some(n) = stack.pop() {
            if out.len() >= limit {
                break;
            }
            let node = &self.nodes[n];
            match node.kind {
                NodeKind::Text => {
                    let t = node
                        .layout
                        .map(|l| l.text)
                        .filter(|t| !t.is_empty())
                        .unwrap_or(node.value);
                    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !t.is_empty() {
                        if !out.is_empty() {
                            out.push(' ');
                        }
                        out.push_str(&t);
                    }
                }
                NodeKind::Element
                    if matches!(
                        node.tag.as_str(),
                        "script" | "style" | "noscript" | "template"
                    ) => {}
                _ => {
                    if node.kind == NodeKind::Element && node.layout.is_none() && node.tag != "slot"
                    {
                        // display:none subtree contributes nothing
                        if node
                            .children
                            .iter()
                            .all(|&c| self.nodes[c].layout.is_none())
                        {
                            continue;
                        }
                    }
                    for &c in node.children.iter().rev() {
                        stack.push(c);
                    }
                }
            }
        }
        crate::truncate(&out, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha() {
        assert_eq!(parse_alpha("rgba(0, 0, 0, 0)"), 0.0);
        assert_eq!(parse_alpha("rgba(0, 0, 0, 0.5)"), 0.5);
        assert_eq!(parse_alpha("rgb(255, 255, 255)"), 1.0);
        assert_eq!(parse_alpha("rgb(0 0 0 / 0.25)"), 0.25);
        assert_eq!(parse_alpha("transparent"), 0.0);
    }

    #[test]
    fn rect_ops() {
        let a = Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        let b = Rect {
            x: 5.0,
            y: 5.0,
            w: 10.0,
            h: 10.0,
        };
        assert_eq!(
            a.union(&b),
            Rect {
                x: 0.0,
                y: 0.0,
                w: 15.0,
                h: 15.0
            }
        );
        assert!(a.contains(5.0, 5.0));
        assert!(!a.contains(11.0, 5.0));
    }
}
