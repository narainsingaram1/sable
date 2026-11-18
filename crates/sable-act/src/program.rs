//! The action language an agent emits: a short program of ops with guards.
//!
//! ```json
//! {"ops":[
//!   {"op":"fill","id":"f3k2a","text":"1042"},
//!   {"op":"press","key":"Enter"},
//!   {"op":"wait_for","expect":{"text":"#1042"},"timeout_ms":4000},
//!   {"op":"click","id":"b7c2x"}
//! ]}
//! ```

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Program {
    pub ops: Vec<Op>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    /// Click an element (scrolls it into view, checks it is not covered).
    Click {
        id: String,
        /// Required for destructive targets (delete, pay, refund, …).
        #[serde(default)]
        confirm: bool,
    },
    /// Replace the contents of a text field.
    Fill {
        id: String,
        text: String,
    },
    /// Type text into whatever has focus.
    Type {
        text: String,
    },
    /// Press a key or chord: `Enter`, `Tab`, `Escape`, `ArrowDown`, `Control+A`.
    Press {
        key: String,
    },
    /// Choose an option of a native `<select>` by label or value.
    Select {
        id: String,
        value: String,
    },
    /// Set a checkbox / switch / radio to the given state.
    Check {
        id: String,
        #[serde(default = "yes")]
        checked: bool,
    },
    Hover {
        id: String,
    },
    /// Scroll an element into the middle of the viewport.
    ScrollTo {
        id: String,
    },
    /// Scroll the page (or the scroll container under the pointer) by
    /// `dy` pixels; negative scrolls up.
    Scroll {
        dy: f64,
    },
    Navigate {
        url: String,
    },
    Back,
    /// Poll until `expect` holds (default 5 s, max 15 s).
    WaitFor {
        expect: Expect,
        #[serde(default)]
        timeout_ms: Option<u64>,
    },
    /// Fail the program unless `expect` holds now.
    Assert {
        expect: Expect,
    },
    /// Sleep (max 5 s). Prefer `wait_for`.
    Wait {
        ms: u64,
    },
}

fn yes() -> bool {
    true
}

impl Op {
    pub fn name(&self) -> &'static str {
        match self {
            Op::Click { .. } => "click",
            Op::Fill { .. } => "fill",
            Op::Type { .. } => "type",
            Op::Press { .. } => "press",
            Op::Select { .. } => "select",
            Op::Check { .. } => "check",
            Op::Hover { .. } => "hover",
            Op::ScrollTo { .. } => "scroll_to",
            Op::Scroll { .. } => "scroll",
            Op::Navigate { .. } => "navigate",
            Op::Back => "back",
            Op::WaitFor { .. } => "wait_for",
            Op::Assert { .. } => "assert",
            Op::Wait { .. } => "wait",
        }
    }

    pub fn target(&self) -> Option<&str> {
        match self {
            Op::Click { id, .. }
            | Op::Fill { id, .. }
            | Op::Select { id, .. }
            | Op::Check { id, .. }
            | Op::Hover { id }
            | Op::ScrollTo { id } => Some(id),
            _ => None,
        }
    }
}

/// A condition on the page. Every field that is set must hold.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Expect {
    /// Page text contains this (case-insensitive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Page text does *not* contain this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url_contains: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_contains: Option<String>,
    /// A control whose accessible name contains this exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<String>,
}

impl Expect {
    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(t) = &self.text {
            parts.push(format!("text {t:?}"));
        }
        if let Some(t) = &self.gone {
            parts.push(format!("no text {t:?}"));
        }
        if let Some(t) = &self.url_contains {
            parts.push(format!("url contains {t:?}"));
        }
        if let Some(t) = &self.title_contains {
            parts.push(format!("title contains {t:?}"));
        }
        if let Some(t) = &self.control {
            parts.push(format!("control {t:?}"));
        }
        if parts.is_empty() {
            "nothing".into()
        } else {
            parts.join(" and ")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_model_output() {
        let p: Program = serde_json::from_str(
            r#"{"ops":[{"op":"fill","id":"f1","text":"x"},{"op":"press","key":"Enter"},
                {"op":"wait_for","expect":{"text":"done"}},{"op":"check","id":"f2"},{"op":"back"}]}"#,
        )
        .unwrap();
        assert_eq!(p.ops.len(), 5);
        assert_eq!(
            p.ops[3],
            Op::Check {
                id: "f2".into(),
                checked: true
            }
        );
        assert!(matches!(
            &p.ops[2],
            Op::WaitFor {
                timeout_ms: None,
                ..
            }
        ));
    }
}
