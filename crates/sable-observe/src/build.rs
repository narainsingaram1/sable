//! Walk the decoded DOM and produce the semantic block/line tree.
//!
//! Think "text-mode browser that reads ARIA": block-level boxes start new
//! lines, inline content flows into the current line, landmarks / headings /
//! tables / list items become prefixed blocks, and every interactive element
//! becomes a `Control` with a stable id.

use crate::{
    ax::{AxIndex, AxInfo},
    dom::{Dom, NodeKind, Rect},
    role::{BlockRole, CtrlClass, Kind, classify},
    truncate,
};

#[derive(Debug, Clone, serde::Serialize)]
pub enum Inline {
    Text { s: String, lead: bool, trail: bool },
    Ctrl(usize),
    Img(String),
    Sep,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Line {
    pub items: Vec<Inline>,
    pub bounds: Rect,
}

impl Line {
    fn is_meaningful(&self) -> bool {
        self.items.iter().any(|i| !matches!(i, Inline::Sep))
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub enum Content {
    Line(Line),
    Block(Block),
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Block {
    pub role: Option<BlockRole>,
    pub label: String,
    pub content: Vec<Content>,
    pub bounds: Rect,
    pub modal: bool,
}

/// An interactive element.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Control {
    pub id: String,
    pub class: CtrlClass,
    pub role: String,
    pub name: String,
    pub value: Option<String>,
    pub states: Vec<String>,
    pub options: Vec<String>,
    pub option_count: usize,
    pub href: Option<String>,
    pub backend_node_id: i64,
    pub bounds: Rect,
    pub covered: bool,
    pub disabled: bool,
    /// Landmark path, e.g. `main>form "Login"` (for id stability).
    #[serde(skip)]
    pub path: String,
    /// Text of the enclosing record (row, list item, …).
    #[serde(skip)]
    pub context: String,
}

#[derive(Debug, Clone)]
pub struct BuildOptions {
    pub max_name: usize,
    pub max_options: usize,
    /// Detect controls hidden behind overlays via paint order.
    pub occlusion: bool,
    /// Generic clickables bigger than this fraction of the viewport are
    /// treated as containers, not targets.
    pub max_clickable_area: f64,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self {
            max_name: 80,
            max_options: 12,
            occlusion: true,
            max_clickable_area: 0.5,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Inh {
    in_control: bool,
    /// Inside a table cell: nested block boxes don't break the row's line.
    in_cell: bool,
}

struct Frame {
    block: Block,
    line: Line,
}

impl Frame {
    fn new(role: Option<BlockRole>, label: String, modal: bool) -> Self {
        Frame {
            block: Block {
                role,
                label,
                content: Vec::new(),
                bounds: Rect::default(),
                modal,
            },
            line: Line::default(),
        }
    }
    fn flush(&mut self) {
        if self.line.is_meaningful() {
            let line = std::mem::take(&mut self.line);
            self.block.bounds = self.block.bounds.union(&line.bounds);
            self.block.content.push(Content::Line(line));
        } else {
            self.line = Line::default();
        }
    }
    fn push_item(&mut self, item: Inline, bounds: Option<Rect>) {
        if let Some(b) = bounds {
            self.line.bounds = self.line.bounds.union(&b);
        }
        self.line.items.push(item);
    }
}

pub(crate) struct Built {
    pub root: Block,
    pub controls: Vec<Control>,
}

struct Builder<'d, 'a> {
    dom: &'d Dom<'a>,
    ax: &'d AxIndex<'a>,
    opts: &'d BuildOptions,
    kinds: Vec<Kind>,
    /// Some descendant is (potentially) interactive.
    has_ctrl: Vec<bool>,
    occluders: Vec<usize>,
    viewport_area: f64,
    controls: Vec<Control>,
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for w in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

impl<'d, 'a> Builder<'d, 'a> {
    fn new(
        dom: &'d Dom<'a>,
        ax: &'d AxIndex<'a>,
        opts: &'d BuildOptions,
        viewport: (f64, f64),
    ) -> Self {
        let n = dom.nodes.len();
        let kinds: Vec<Kind> = dom
            .nodes
            .iter()
            .map(|node| match node.kind {
                NodeKind::Element => classify(node, ax.get(node.backend_id)),
                _ => Kind::Transparent,
            })
            .collect();
        let mut b = Builder {
            dom,
            ax,
            opts,
            kinds,
            has_ctrl: vec![false; n],
            occluders: Vec::new(),
            viewport_area: (viewport.0 * viewport.1).max(1.0),
            controls: Vec::new(),
        };

        // Bottom-up "has interactive descendant" (reverse pre-order).
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(dom.nodes[i].tin));
        for &i in &order {
            if let Some(p) = dom.nodes[i].parent {
                if b.has_ctrl[i] || b.potentially_interactive(i) {
                    b.has_ctrl[p] = true;
                }
            }
        }

        if opts.occlusion {
            let mut occ: Vec<usize> = (0..n)
                .filter(|&i| {
                    let node = &dom.nodes[i];
                    let Some(l) = node.layout else { return false };
                    node.kind == NodeKind::Element
                        && l.style.visible()
                        && l.style.opacity > 0.05
                        && !l.style.pointer_events_none
                        && !node.pseudo
                        && l.bounds.w * l.bounds.h >= 16.0
                        && l.style.is_positioned()
                        && (l.style.bg_alpha >= 0.1
                            || matches!(node.tag.as_str(), "img" | "video" | "canvas" | "iframe"))
                })
                .collect();
            occ.sort_by_key(|&i| {
                std::cmp::Reverse(dom.nodes[i].layout.map_or(0, |l| l.paint_order))
            });
            b.occluders = occ;
        }
        b
    }

    fn potentially_interactive(&self, i: usize) -> bool {
        matches!(self.kinds[i], Kind::Control(..)) || self.generic_clickable(i)
    }

    fn generic_clickable(&self, i: usize) -> bool {
        let n = &self.dom.nodes[i];
        if n.kind != NodeKind::Element
            || matches!(n.tag.as_str(), "html" | "body" | "label" | "legend")
        {
            return false;
        }
        if !matches!(self.kinds[i], Kind::Transparent | Kind::Cell | Kind::Image) {
            return false;
        }
        let Some(l) = n.layout else { return false };
        let pointer_root = l.style.cursor_pointer
            && n.parent
                .and_then(|p| self.dom.nodes[p].layout)
                .is_none_or(|pl| !pl.style.cursor_pointer);
        let has_handler =
            n.has_attr("onclick") || (n.has_attr("tabindex") && n.attr("tabindex") != Some("-1"));
        (n.clickable || pointer_root || has_handler)
            && !l.bounds.is_empty()
            && (l.bounds.w * l.bounds.h) / self.viewport_area <= self.opts.max_clickable_area
    }

    fn occluded(&self, i: usize) -> bool {
        let n = &self.dom.nodes[i];
        let Some(l) = n.layout else { return false };
        let (cx, cy) = l.bounds.center();
        for &o in &self.occluders {
            let on = &self.dom.nodes[o];
            let ol = on.layout.expect("occluders have layout");
            if ol.paint_order <= l.paint_order {
                break;
            }
            if on.doc != n.doc || !ol.bounds.contains(cx, cy) {
                continue;
            }
            if self.dom.is_ancestor(o, i) || self.dom.is_ancestor(i, o) {
                continue;
            }
            return true;
        }
        false
    }

    fn walk(&mut self, i: usize, f: &mut Frame, inh: Inh) {
        let node = &self.dom.nodes[i];
        match node.kind {
            NodeKind::Text => {
                if inh.in_control {
                    return;
                }
                let Some(l) = node.layout else { return };
                if !l.style.visible() {
                    return;
                }
                let raw = node.value;
                let text = collapse_ws(if l.text.trim().is_empty() {
                    raw
                } else {
                    l.text
                });
                if text.is_empty() {
                    return;
                }
                let lead = raw.starts_with(char::is_whitespace);
                let trail = raw.ends_with(char::is_whitespace);
                f.push_item(
                    Inline::Text {
                        s: text,
                        lead,
                        trail,
                    },
                    Some(l.bounds),
                );
            }
            NodeKind::Document | NodeKind::Fragment => {
                for &c in &node.children {
                    self.walk(c, f, inh);
                }
            }
            NodeKind::Other => {}
            NodeKind::Element => self.element(i, f, inh),
        }
    }

    fn element(&mut self, i: usize, f: &mut Frame, inh: Inh) {
        let node = &self.dom.nodes[i];
        let kind = self.kinds[i];
        if kind == Kind::Skip {
            return;
        }
        let ax = self.ax.get(node.backend_id);
        let Some(layout) = node.layout else {
            // No box: display:none (children have none either) or
            // display:contents (children do). Just descend.
            for &c in &node.children {
                self.walk(c, f, inh);
            }
            return;
        };
        if layout.style.opacity <= 0.01 {
            return;
        }
        let visible = layout.style.visible();
        let block_level = (layout.style.is_block_level() && !inh.in_cell) || node.tag == "iframe";

        match kind {
            Kind::Control(class, role) if visible => {
                let k = self.control(i, class, role, ax);
                f.push_item(Inline::Ctrl(k), Some(layout.bounds));
                if role != "select" && self.has_ctrl[i] {
                    let inner = Inh {
                        in_control: true,
                        ..inh
                    };
                    for &c in &node.children {
                        self.walk(c, f, inner);
                    }
                }
            }
            Kind::Image if visible && !inh.in_control => {
                let alt = ax
                    .map(|a| a.name.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        node.attr("alt")
                            .or(node.attr("aria-label"))
                            .or(node.attr("title"))
                            .map(str::to_string)
                    })
                    .map(|s| collapse_ws(&s))
                    .unwrap_or_default();
                if self.generic_clickable(i) {
                    let k = self.clickable(i, alt);
                    f.push_item(Inline::Ctrl(k), Some(layout.bounds));
                } else if !alt.is_empty() {
                    f.push_item(
                        Inline::Img(truncate(&alt, self.opts.max_name)),
                        Some(layout.bounds),
                    );
                }
            }
            Kind::Block(role) if !inh.in_control => {
                f.flush();
                let label = match role {
                    BlockRole::Heading(_)
                    | BlockRole::Row
                    | BlockRole::ListItem
                    | BlockRole::Article => String::new(),
                    _ => ax.map(|a| collapse_ws(&a.name)).unwrap_or_default(),
                };
                let modal = role == BlockRole::Dialog
                    && (ax.is_some_and(|a| a.modal) || node.attr("aria-modal") == Some("true"));
                let mut child = Frame::new(Some(role), truncate(&label, self.opts.max_name), modal);
                child.block.bounds = layout.bounds;
                let inner = Inh {
                    in_cell: false,
                    ..inh
                };
                for &c in &node.children {
                    self.walk(c, &mut child, inner);
                }
                child.flush();
                if !child.block.content.is_empty() {
                    f.block.bounds = f.block.bounds.union(&child.block.bounds);
                    f.block.content.push(Content::Block(child.block));
                }
            }
            Kind::Cell => {
                if f.line.is_meaningful() && !matches!(f.line.items.last(), Some(Inline::Sep)) {
                    f.push_item(Inline::Sep, None);
                }
                if visible && !inh.in_control && self.generic_clickable(i) && !self.has_ctrl[i] {
                    let name = self.dom.text_content(i, self.opts.max_name);
                    let k = self.clickable(i, name);
                    f.push_item(Inline::Ctrl(k), Some(layout.bounds));
                    return;
                }
                let inner = Inh {
                    in_cell: true,
                    ..inh
                };
                for &c in &node.children {
                    self.walk(c, f, inner);
                }
            }
            _ => {
                if visible && !inh.in_control && self.generic_clickable(i) && !self.has_ctrl[i] {
                    let name = self.dom.text_content(i, self.opts.max_name);
                    if !name.is_empty() || node.has_attr("aria-label") || node.has_attr("title") {
                        let name = if name.is_empty() {
                            node.attr("aria-label")
                                .or(node.attr("title"))
                                .unwrap_or("")
                                .to_string()
                        } else {
                            name
                        };
                        if block_level {
                            f.flush();
                        }
                        let k = self.clickable(i, name);
                        f.push_item(Inline::Ctrl(k), Some(layout.bounds));
                        if block_level {
                            f.flush();
                        }
                        return;
                    }
                }
                if node.tag == "br" {
                    f.flush();
                    return;
                }
                if block_level {
                    f.flush();
                }
                for &c in &node.children {
                    self.walk(c, f, inh);
                }
                if block_level {
                    f.flush();
                }
            }
        }
    }

    /// First `aria-label` / `title` / `alt` found in the subtree (icon links).
    fn descendant_label(&self, i: usize) -> Option<String> {
        let mut stack: Vec<usize> = self.dom.nodes[i].children.iter().rev().copied().collect();
        let mut budget = 64;
        while let Some(c) = stack.pop() {
            budget -= 1;
            if budget == 0 {
                break;
            }
            let n = &self.dom.nodes[c];
            if let Some(v) = n
                .attr("aria-label")
                .or(n.attr("title"))
                .or(n.attr("alt"))
                .map(collapse_ws)
                .filter(|v| !v.is_empty())
            {
                return Some(truncate(&v, self.opts.max_name));
            }
            stack.extend(n.children.iter().rev().copied());
        }
        None
    }

    fn clickable(&mut self, i: usize, name: String) -> usize {
        let node = &self.dom.nodes[i];
        let l = node.layout.expect("has layout");
        let covered = self.opts.occlusion && self.occluded(i);
        let mut states = Vec::new();
        if covered {
            states.push("covered".to_string());
        }
        self.controls.push(Control {
            id: String::new(),
            class: CtrlClass::Clickable,
            role: "clickable".into(),
            name: truncate(&collapse_ws(&name), self.opts.max_name),
            value: None,
            states,
            options: Vec::new(),
            option_count: 0,
            href: None,
            backend_node_id: node.backend_id,
            bounds: l.bounds,
            covered,
            disabled: false,
            path: String::new(),
            context: String::new(),
        });
        self.controls.len() - 1
    }

    fn control(
        &mut self,
        i: usize,
        class: CtrlClass,
        role: &'static str,
        ax: Option<&AxInfo<'_>>,
    ) -> usize {
        let node = &self.dom.nodes[i];
        let l = node.layout.expect("has layout");
        let max = self.opts.max_name;

        let mut name = ax.map(|a| collapse_ws(&a.name)).unwrap_or_default();
        if name.is_empty() {
            name = node
                .attr("aria-label")
                .or(node.attr("title"))
                .or(node.attr("alt"))
                .map(collapse_ws)
                .unwrap_or_default();
        }
        if name.is_empty() && class != CtrlClass::Field {
            name = self.dom.text_content(i, max);
        }
        if name.is_empty() && class != CtrlClass::Field {
            name = self.descendant_label(i).unwrap_or_default();
        }
        if name.is_empty() && class == CtrlClass::Button {
            name = node.attr("value").map(collapse_ws).unwrap_or_default();
        }
        if name.is_empty() && class == CtrlClass::Field {
            name = node
                .attr("placeholder")
                .or(node.attr("name"))
                .map(collapse_ws)
                .unwrap_or_default();
        }

        let is_password = node.tag == "input"
            && node
                .attr("type")
                .is_some_and(|t| t.eq_ignore_ascii_case("password"));
        let mut options = Vec::new();
        let mut option_count = 0;
        let mut value = None;
        match role {
            "checkbox" | "radio" | "switch" => {}
            "select" if node.tag == "select" => {
                let mut stack: Vec<usize> = node.children.iter().rev().copied().collect();
                while let Some(c) = stack.pop() {
                    let cn = &self.dom.nodes[c];
                    if cn.tag == "option" {
                        option_count += 1;
                        let t = cn
                            .attr("label")
                            .map(str::to_string)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| self.dom.raw_text(c, 40));
                        if cn.selected && value.is_none() {
                            value = Some(t.clone());
                        }
                        if options.len() < self.opts.max_options {
                            options.push(t);
                        }
                    } else {
                        stack.extend(cn.children.iter().rev().copied());
                    }
                }
                if value.is_none() {
                    value = ax.and_then(|a| a.value.clone());
                }
            }
            _ if class == CtrlClass::Field => {
                value = node
                    .input_value
                    .map(str::to_string)
                    .or_else(|| ax.and_then(|a| a.value.clone()))
                    .filter(|v| !v.is_empty());
            }
            _ => {}
        }
        if is_password && value.is_some() {
            value = Some("••••".into());
        }
        let value = value.map(|v| truncate(&collapse_ws(&v), max));
        if class == CtrlClass::Field && value.as_deref() == Some(name.as_str()) {
            // Some widgets expose their value as their name too.
        }

        let mut states = Vec::new();
        let disabled = ax.is_some_and(|a| a.disabled)
            || node.has_attr("disabled")
            || node.attr("aria-disabled") == Some("true");
        let checked = ax.and_then(|a| a.checked).or_else(|| {
            matches!(role, "checkbox" | "radio" | "switch").then_some(if node.checked {
                "checked"
            } else {
                "unchecked"
            })
        });
        match checked {
            Some("checked") => states.push("checked"),
            Some("mixed") => states.push("mixed"),
            _ => {}
        }
        if let Some(a) = ax {
            match a.expanded {
                Some(true) => states.push("expanded"),
                // A closed select is the normal state; don't spend tokens on it.
                Some(false) if role != "select" => states.push("collapsed"),
                _ => {}
            }
            if a.selected && class == CtrlClass::Choice {
                states.push("selected");
            }
            if a.pressed {
                states.push("pressed");
            }
            if a.required {
                states.push("required");
            }
            if a.invalid {
                states.push("invalid");
            }
            if a.readonly && class == CtrlClass::Field {
                states.push("readonly");
            }
            // Focus matters for typing; on buttons/links it is just diff noise.
            if a.focused && class == CtrlClass::Field {
                states.push("focused");
            }
        } else if node.has_attr("required") {
            states.push("required");
        }
        if node.attr("aria-current").is_some_and(|v| v != "false") {
            states.push("current");
        }
        if disabled {
            states.push("disabled");
        }
        let covered = self.opts.occlusion && self.occluded(i);
        if covered {
            states.push("covered");
        }

        self.controls.push(Control {
            id: String::new(),
            class,
            role: role.to_string(),
            name: truncate(&name, max),
            value,
            states: states.into_iter().map(str::to_string).collect(),
            options,
            option_count,
            href: if class == CtrlClass::Link {
                node.attr("href").map(str::to_string)
            } else {
                None
            },
            backend_node_id: node.backend_id,
            bounds: l.bounds,
            covered,
            disabled,
            path: String::new(),
            context: String::new(),
        });
        self.controls.len() - 1
    }
}

pub(crate) fn build(
    dom: &Dom<'_>,
    ax: &AxIndex<'_>,
    opts: &BuildOptions,
    viewport: (f64, f64),
) -> Built {
    let mut b = Builder::new(dom, ax, opts, viewport);
    let mut root = Frame::new(None, String::new(), false);
    if !dom.nodes.is_empty() {
        b.walk(dom.root, &mut root, Inh::default());
    }
    root.flush();
    Built {
        root: root.block,
        controls: b.controls,
    }
}
