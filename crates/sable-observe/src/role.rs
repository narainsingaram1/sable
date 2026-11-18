//! Decide what each DOM element *means* for an agent.

use crate::{ax::AxInfo, dom::Node};

/// Interactive element categories. The first letter of every stable id is
/// the class prefix, so the model can tell links from buttons from fields
/// without spending tokens on a role word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CtrlClass {
    Link,
    Button,
    Field,
    Choice,
    Clickable,
}

impl CtrlClass {
    pub fn prefix(self) -> char {
        match self {
            CtrlClass::Link => 'a',
            CtrlClass::Button => 'b',
            CtrlClass::Field => 'f',
            CtrlClass::Choice => 'o',
            CtrlClass::Clickable => 'c',
        }
    }
}

/// Structural blocks that get their own (prefixed) line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BlockRole {
    Heading(u8),
    Nav,
    Main,
    Header,
    Footer,
    Aside,
    Region,
    Form,
    Search,
    Dialog,
    Alert,
    Table,
    Row,
    ListItem,
    Group,
    Article,
}

impl BlockRole {
    pub fn prefix(self) -> String {
        match self {
            BlockRole::Heading(l) => format!("h{l}"),
            BlockRole::Nav => "nav".into(),
            BlockRole::Main => "main".into(),
            BlockRole::Header => "header".into(),
            BlockRole::Footer => "footer".into(),
            BlockRole::Aside => "aside".into(),
            BlockRole::Region => "section".into(),
            BlockRole::Form => "form".into(),
            BlockRole::Search => "search".into(),
            BlockRole::Dialog => "dialog".into(),
            BlockRole::Alert => "alert".into(),
            BlockRole::Table => "table".into(),
            BlockRole::Row => String::new(),
            BlockRole::ListItem => "-".into(),
            BlockRole::Group => "group".into(),
            BlockRole::Article => "article".into(),
        }
    }
    /// Blocks whose text identifies a record (used as id context).
    pub fn is_record(self) -> bool {
        matches!(
            self,
            BlockRole::Row | BlockRole::ListItem | BlockRole::Article | BlockRole::Group
        )
    }
    /// Landmarks are part of an element's stable path.
    pub fn is_landmark(self) -> bool {
        !matches!(
            self,
            BlockRole::Row | BlockRole::ListItem | BlockRole::Heading(_)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Never rendered (script, style, …) — skip subtree.
    Skip,
    Control(CtrlClass, &'static str),
    Block(BlockRole),
    Image,
    /// A table cell: inline content separated by `|`.
    Cell,
    /// No meaning of its own; children flow into the parent.
    Transparent,
}

const SKIP_TAGS: &[&str] = &[
    "script", "style", "noscript", "template", "head", "meta", "link", "title", "base",
];

/// Map an AX role string to a kind. `None` means "no opinion".
fn from_ax_role(role: &str, level: Option<u8>, named: bool) -> Option<Kind> {
    use CtrlClass::*;
    Some(match role {
        "link" => Kind::Control(Link, "link"),
        "button" | "PopUpButton" | "ToggleButton" | "DisclosureTriangle" => {
            Kind::Control(Button, "button")
        }
        "textbox" | "TextField" => Kind::Control(Field, "textbox"),
        "searchbox" => Kind::Control(Field, "search"),
        "combobox" => Kind::Control(Field, "select"),
        "listbox" => Kind::Control(Field, "listbox"),
        "checkbox" | "menuitemcheckbox" => Kind::Control(Field, "checkbox"),
        "radio" | "menuitemradio" => Kind::Control(Field, "radio"),
        "switch" => Kind::Control(Field, "switch"),
        "slider" => Kind::Control(Field, "slider"),
        "spinbutton" => Kind::Control(Field, "number"),
        "date" | "DateTime" | "InputTime" | "dateTime" => Kind::Control(Field, "date"),
        "ColorWell" => Kind::Control(Field, "color"),
        "tab" => Kind::Control(Choice, "tab"),
        "menuitem" => Kind::Control(Choice, "menuitem"),
        "option" => Kind::Control(Choice, "option"),
        "treeitem" => Kind::Control(Choice, "treeitem"),
        "heading" => Kind::Block(BlockRole::Heading(level.unwrap_or(2).clamp(1, 6))),
        "navigation" => Kind::Block(BlockRole::Nav),
        "main" => Kind::Block(BlockRole::Main),
        "banner" => Kind::Block(BlockRole::Header),
        "contentinfo" => Kind::Block(BlockRole::Footer),
        "complementary" => Kind::Block(BlockRole::Aside),
        "region" if named => Kind::Block(BlockRole::Region),
        "form" => Kind::Block(BlockRole::Form),
        "search" => Kind::Block(BlockRole::Search),
        "dialog" | "alertdialog" => Kind::Block(BlockRole::Dialog),
        "alert" => Kind::Block(BlockRole::Alert),
        "table" | "grid" | "treegrid" => Kind::Block(BlockRole::Table),
        "row" => Kind::Block(BlockRole::Row),
        "cell" | "gridcell" | "columnheader" | "rowheader" => Kind::Cell,
        "listitem" => Kind::Block(BlockRole::ListItem),
        "group" if named => Kind::Block(BlockRole::Group),
        "article" => Kind::Block(BlockRole::Article),
        "img" | "image" | "graphics-document" | "graphics-symbol" => Kind::Image,
        _ => return None,
    })
}

fn from_tag(n: &Node<'_>) -> Kind {
    use CtrlClass::*;
    let tag = n.tag.as_str();
    if SKIP_TAGS.contains(&tag) {
        return Kind::Skip;
    }
    if let Some(role) = n.attr("role") {
        let named = n.has_attr("aria-label") || n.has_attr("aria-labelledby");
        let level = n.attr("aria-level").and_then(|l| l.parse().ok());
        if let Some(k) = from_ax_role(role.split_whitespace().next().unwrap_or(""), level, named) {
            return k;
        }
        if matches!(role, "presentation" | "none") {
            return Kind::Transparent;
        }
    }
    match tag {
        "a" if n.has_attr("href") => Kind::Control(Link, "link"),
        "button" | "summary" => Kind::Control(Button, "button"),
        "input" => match n
            .attr("type")
            .unwrap_or("text")
            .to_ascii_lowercase()
            .as_str()
        {
            "hidden" => Kind::Skip,
            "submit" | "button" | "reset" | "image" => Kind::Control(Button, "button"),
            "checkbox" => Kind::Control(Field, "checkbox"),
            "radio" => Kind::Control(Field, "radio"),
            "range" => Kind::Control(Field, "slider"),
            "number" => Kind::Control(Field, "number"),
            "search" => Kind::Control(Field, "search"),
            "date" | "datetime-local" | "time" | "month" | "week" => Kind::Control(Field, "date"),
            "color" => Kind::Control(Field, "color"),
            "file" => Kind::Control(Field, "file"),
            _ => Kind::Control(Field, "textbox"),
        },
        "select" => Kind::Control(Field, "select"),
        "textarea" => Kind::Control(Field, "textbox"),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            Kind::Block(BlockRole::Heading(tag.as_bytes()[1] - b'0'))
        }
        "nav" => Kind::Block(BlockRole::Nav),
        "main" => Kind::Block(BlockRole::Main),
        "header" => Kind::Block(BlockRole::Header),
        "footer" => Kind::Block(BlockRole::Footer),
        "aside" => Kind::Block(BlockRole::Aside),
        "form" => Kind::Block(BlockRole::Form),
        "dialog" if n.has_attr("open") => Kind::Block(BlockRole::Dialog),
        "table" => Kind::Block(BlockRole::Table),
        "tr" => Kind::Block(BlockRole::Row),
        "td" | "th" => Kind::Cell,
        "li" => Kind::Block(BlockRole::ListItem),
        "fieldset" => Kind::Block(BlockRole::Group),
        "article" => Kind::Block(BlockRole::Article),
        "img" | "svg" | "canvas" | "video" => Kind::Image,
        _ if n.attr("contenteditable").is_some_and(|v| v != "false") => {
            Kind::Control(Field, "textbox")
        }
        _ => Kind::Transparent,
    }
}

/// Classify an element using its AX node when available, falling back to
/// tag/attribute heuristics (iframes without AX data, ignored nodes).
pub fn classify(n: &Node<'_>, ax: Option<&AxInfo<'_>>) -> Kind {
    if SKIP_TAGS.contains(&n.tag.as_str()) {
        return Kind::Skip;
    }
    if n.tag == "input"
        && n.attr("type")
            .is_some_and(|t| t.eq_ignore_ascii_case("hidden"))
    {
        return Kind::Skip;
    }
    if let Some(a) = ax.filter(|a| !a.ignored && !a.role.is_empty()) {
        if let Some(k) = from_ax_role(a.role, a.level, !a.name.is_empty()) {
            // An `<option>` inside a native `<select>` is summarized by the select.
            if matches!(k, Kind::Control(CtrlClass::Choice, "option")) && n.tag == "option" {
                return Kind::Skip;
            }
            return k;
        }
        // AX says it is generic: still honour a few strong tag signals.
        return match from_tag(n) {
            k @ (Kind::Skip | Kind::Cell) => k,
            Kind::Block(BlockRole::Row | BlockRole::Table) if n.tag != "table" && n.tag != "tr" => {
                Kind::Transparent
            }
            Kind::Control(..) | Kind::Block(_) | Kind::Image => Kind::Transparent,
            k => k,
        };
    }
    if n.tag == "option" {
        return Kind::Skip;
    }
    from_tag(n)
}
