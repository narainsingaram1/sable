//! Render the IR as compact, line-oriented text for an LLM.
//!
//! ```text
//! @page "Orders · Admin" https://shop.test/admin/orders | view 0-800 of 3400
//! nav
//!   [a1x2 "Dashboard"] [a9k1 "Orders" current]
//! main
//!   h1 Orders
//!   [f3k2 search "Search orders"] [f8a1 select "Status" ="All" opts:All|Pending|Paid]
//!   table "Orders"
//!     # | Customer | Total | Status
//!     #1042 | Ada Li | $84.10 | Pending | [b7c2 "View"]
//!   … 34 lines below (12 controls)
//! ```
//!
//! Id prefixes: `a` link, `b` button, `f` field, `o` option/tab/menuitem,
//! `c` other clickable.

use crate::{
    PageIr,
    build::{Block, Content, Control, Inline, Line},
    role::{BlockRole, CtrlClass},
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scope {
    /// Only lines within the viewport, extended by `margin` viewport
    /// heights above and below. Everything else collapses to `…` markers.
    Viewport {
        margin: f64,
    },
    Full,
}

#[derive(Debug, Clone)]
pub struct RenderOptions {
    pub scope: Scope,
    /// Soft cap on text characters per line (controls are never dropped).
    pub max_line_chars: usize,
    /// Show `href` for links.
    pub show_hrefs: bool,
    /// Render only the open modal dialog, if any.
    pub focus_modal: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            scope: Scope::Viewport { margin: 0.5 },
            max_line_chars: 240,
            show_hrefs: false,
            focus_modal: true,
        }
    }
}

/// A rendered observation.
#[derive(Debug, Clone, Default)]
pub struct Rendered {
    /// `@page …` line.
    pub header: String,
    /// Body lines (with indentation).
    pub lines: Vec<String>,
    /// Ids of controls that appear in `lines`.
    pub visible_ids: Vec<String>,
}

impl Rendered {
    pub fn text(&self) -> String {
        let mut s = String::with_capacity(
            self.header.len() + self.lines.iter().map(|l| l.len() + 1).sum::<usize>() + 1,
        );
        s.push_str(&self.header);
        for l in &self.lines {
            s.push('\n');
            s.push_str(l);
        }
        s
    }
}

struct RLine {
    depth: usize,
    text: String,
    y0: f64,
    y1: f64,
    ctrls: Vec<String>,
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'"))
}

pub fn format_control(c: &Control, show_href: bool) -> String {
    let mut s = String::with_capacity(32);
    s.push('[');
    s.push_str(&c.id);
    if matches!(c.class, CtrlClass::Field | CtrlClass::Choice) {
        s.push(' ');
        s.push_str(&c.role);
    }
    if !c.name.is_empty() {
        s.push(' ');
        s.push_str(&quote(&c.name));
    }
    if let Some(v) = &c.value {
        s.push_str(" =");
        s.push_str(&quote(v));
    }
    for st in &c.states {
        s.push(' ');
        s.push_str(st);
    }
    if !c.options.is_empty() {
        s.push_str(" opts:");
        s.push_str(&c.options.join("|"));
        if c.option_count > c.options.len() {
            s.push_str(&format!("|…+{}", c.option_count - c.options.len()));
        }
    }
    if let Some(h) = &c.href {
        if show_href || c.name.is_empty() {
            s.push_str(" →");
            s.push_str(h);
        }
    }
    s.push(']');
    s
}

struct Renderer<'r> {
    ir: &'r PageIr,
    opts: &'r RenderOptions,
    out: Vec<RLine>,
}

impl Renderer<'_> {
    fn line_text(&self, line: &Line) -> (String, Vec<String>) {
        let mut s = String::new();
        let mut ids = Vec::new();
        let mut text_chars = 0usize;
        let mut truncated = 0usize;
        let mut prev_trail = false;
        let mut prev_word = false;
        let ctrl_name = |k: Option<&Inline>| match k {
            Some(Inline::Ctrl(c)) => Some(self.ir.controls[*c].name.as_str()),
            _ => None,
        };
        for (idx, it) in line.items.iter().enumerate() {
            match it {
                // Drop label text that just repeats an adjacent control's name.
                Inline::Text { s: t, .. }
                    if [
                        idx.checked_sub(1).and_then(|p| line.items.get(p)),
                        line.items.get(idx + 1),
                    ]
                    .into_iter()
                    .filter_map(ctrl_name)
                    .any(|n| n.eq_ignore_ascii_case(t.trim().trim_end_matches(':').trim())) => {}
                Inline::Text { s: t, lead, trail } => {
                    let remaining = self.opts.max_line_chars.saturating_sub(text_chars);
                    if remaining == 0 {
                        truncated += t.chars().count();
                        continue;
                    }
                    let tc = t.chars().count();
                    let piece: String = if tc > remaining {
                        truncated += tc - remaining;
                        t.chars().take(remaining).collect()
                    } else {
                        t.clone()
                    };
                    text_chars += piece.chars().count();
                    let punct = piece.starts_with(['.', ',', ';', ':', '!', '?', ')']);
                    if !s.is_empty()
                        && (prev_trail || *lead || !prev_word)
                        && !s.ends_with(' ')
                        && (!punct || *lead)
                    {
                        s.push(' ');
                    }
                    s.push_str(&piece);
                    prev_trail = *trail;
                    prev_word = true;
                }
                Inline::Ctrl(k) => {
                    let c = &self.ir.controls[*k];
                    if !s.is_empty() && !s.ends_with(' ') {
                        s.push(' ');
                    }
                    s.push_str(&format_control(c, self.opts.show_hrefs));
                    ids.push(c.id.clone());
                    prev_word = false;
                    prev_trail = true;
                }
                Inline::Img(alt) => {
                    if !s.is_empty() && !s.ends_with(' ') {
                        s.push(' ');
                    }
                    s.push_str("img ");
                    s.push_str(&quote(alt));
                    prev_word = false;
                    prev_trail = true;
                }
                Inline::Sep => {
                    let t = s.trim_end().len();
                    s.truncate(t);
                    if !s.is_empty() {
                        s.push_str(" | ");
                    }
                    prev_word = false;
                    prev_trail = true;
                }
            }
        }
        let mut s = s.trim().trim_end_matches('|').trim_end().to_string();
        if truncated > 0 {
            s.push_str(&format!(" …(+{truncated} chars)"));
        }
        (s, ids)
    }

    fn push(&mut self, depth: usize, text: String, bounds: crate::Rect, ctrls: Vec<String>) {
        if text.is_empty() {
            return;
        }
        self.out.push(RLine {
            depth,
            text,
            y0: bounds.y,
            y1: bounds.bottom(),
            ctrls,
        });
    }

    fn block(&mut self, b: &Block, depth: usize) {
        let Some(role) = b.role else {
            self.contents(&b.content, depth);
            return;
        };
        let prefix = role.prefix();
        let single_line = match b.content.as_slice() {
            [Content::Line(l)] => Some(l),
            _ => None,
        };
        // Headings are always one line.
        if let BlockRole::Heading(_) = role {
            let mut merged = Line::default();
            flatten(b, &mut merged);
            let (t, ids) = self.line_text(&merged);
            self.push(depth, format!("{prefix} {t}"), b.bounds, ids);
            return;
        }
        if let (Some(l), true) = (single_line, b.label.is_empty()) {
            let (t, ids) = self.line_text(l);
            let text = if prefix.is_empty() {
                t
            } else {
                format!("{prefix} {t}")
            };
            self.push(depth, text, l.bounds.union(&b.bounds), ids);
            return;
        }
        if prefix.is_empty() && b.label.is_empty() {
            self.contents(&b.content, depth);
            return;
        }
        let header = if b.label.is_empty() {
            prefix
        } else {
            format!("{prefix} {}", quote(&b.label))
        };
        self.push(depth, header, b.bounds, Vec::new());
        // A heading / legend line that repeats the block's label is noise.
        let skip_first = !b.label.is_empty()
            && match b.content.first() {
                Some(Content::Block(h)) if matches!(h.role, Some(BlockRole::Heading(_))) => {
                    let mut m = Line::default();
                    flatten(h, &mut m);
                    self.line_text(&m).0 == b.label
                }
                Some(Content::Line(l)) => self.line_text(l).0 == b.label,
                _ => false,
            };
        let rest = if skip_first {
            &b.content[1..]
        } else {
            &b.content[..]
        };
        self.contents(rest, depth + 1);
    }

    fn contents(&mut self, content: &[Content], depth: usize) {
        for c in content {
            match c {
                Content::Line(l) => {
                    let (t, ids) = self.line_text(l);
                    self.push(depth, t, l.bounds, ids);
                }
                Content::Block(b) => self.block(b, depth),
            }
        }
    }
}

fn flatten(b: &Block, into: &mut Line) {
    for c in &b.content {
        match c {
            Content::Line(l) => {
                into.bounds = into.bounds.union(&l.bounds);
                into.items.extend(l.items.iter().cloned());
            }
            Content::Block(inner) => flatten(inner, into),
        }
    }
}

fn find_modal(b: &Block) -> Option<&Block> {
    let mut found = None;
    for c in &b.content {
        if let Content::Block(inner) = c {
            if inner.modal {
                found = Some(inner);
            }
            if let Some(m) = find_modal(inner) {
                found = Some(m);
            }
        }
    }
    found
}

pub fn render(ir: &PageIr, opts: &RenderOptions) -> Rendered {
    let mut r = Renderer {
        ir,
        opts,
        out: Vec::new(),
    };
    let modal = if opts.focus_modal {
        find_modal(&ir.root)
    } else {
        None
    };
    match modal {
        Some(m) => {
            r.out.push(RLine {
                depth: 0,
                text: "@modal open: page behind it is inert".into(),
                y0: f64::NAN,
                y1: f64::NAN,
                ctrls: Vec::new(),
            });
            r.block(m, 0);
        }
        None => r.block(&ir.root, 0),
    }
    let lines = r.out;

    let (vy, vh) = (ir.scroll.1, ir.viewport.1);
    let header = match opts.scope {
        Scope::Full => format!("@page {} {}", quote(&ir.title), ir.url),
        Scope::Viewport { .. } => format!(
            "@page {} {} | view {:.0}-{:.0} of {:.0}",
            quote(&ir.title),
            ir.url,
            vy,
            vy + vh,
            ir.content.1.max(vy + vh)
        ),
    };

    // Which lines fall in the window?
    let keep: Vec<bool> = match opts.scope {
        Scope::Full => vec![true; lines.len()],
        Scope::Viewport { margin } => {
            let (top, bottom) = (vy - margin * vh, vy + vh + margin * vh);
            let mut keep: Vec<bool> = lines
                .iter()
                .map(|l| {
                    l.y0.is_nan() || (l.y1 >= top && l.y0 <= bottom) || (l.y0 == 0.0 && l.y1 == 0.0)
                })
                .collect();
            // Keep a header if anything nested under it is kept.
            for i in (0..lines.len()).rev() {
                if keep[i] {
                    continue;
                }
                let d = lines[i].depth;
                let mut j = i + 1;
                while j < lines.len() && lines[j].depth > d {
                    if keep[j] && lines[j].depth == d + 1 {
                        keep[i] = true;
                        break;
                    }
                    j += 1;
                }
            }
            keep
        }
    };

    let mut out = Rendered {
        header,
        lines: Vec::with_capacity(lines.len()),
        visible_ids: Vec::new(),
    };
    let mut i = 0;
    while i < lines.len() {
        if keep[i] {
            let l = &lines[i];
            out.lines
                .push(format!("{}{}", "  ".repeat(l.depth), l.text));
            out.visible_ids.extend(l.ctrls.iter().cloned());
            i += 1;
            continue;
        }
        let start = i;
        let mut ctrls = 0;
        while i < lines.len() && !keep[i] {
            ctrls += lines[i].ctrls.len();
            i += 1;
        }
        let n = i - start;
        let dir = if lines[start].y1 < vy {
            "above"
        } else {
            "below"
        };
        let what = if ctrls > 0 {
            format!(" ({ctrls} controls)")
        } else {
            String::new()
        };
        let noun = if n == 1 { "line" } else { "lines" };
        out.lines.push(format!(
            "{}… {n} {noun} {dir}{what}",
            "  ".repeat(lines[start].depth)
        ));
    }
    out
}
