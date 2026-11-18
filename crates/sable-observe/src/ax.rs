//! Index the accessibility tree by backend DOM node id.

use std::collections::HashMap;

use sable_cdp::cdp::accessibility as ax;

#[derive(Debug, Clone, Default)]
pub struct AxInfo<'a> {
    pub role: &'a str,
    pub name: String,
    pub value: Option<String>,
    pub ignored: bool,
    pub checked: Option<&'static str>,
    pub expanded: Option<bool>,
    pub disabled: bool,
    pub required: bool,
    pub focused: bool,
    pub selected: bool,
    pub pressed: bool,
    pub invalid: bool,
    pub readonly: bool,
    pub modal: bool,
    pub level: Option<u8>,
}

fn as_text(v: &Option<ax::AXValue>) -> Option<String> {
    let v = v.as_ref()?.value.as_ref()?;
    match v {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn truthy(v: &ax::AXValue) -> bool {
    match &v.value {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s == "true",
        _ => false,
    }
}

pub struct AxIndex<'a> {
    by_backend: HashMap<i64, AxInfo<'a>>,
}

impl<'a> AxIndex<'a> {
    pub fn build(tree: &'a ax::GetFullAXTreeReturns) -> Self {
        let mut by_backend: HashMap<i64, AxInfo<'a>> = HashMap::with_capacity(tree.nodes.len());
        for n in &tree.nodes {
            let Some(bid) = n.backend_dom_node_id else {
                continue;
            };
            let role = n
                .role
                .as_ref()
                .and_then(|r| r.value.as_ref())
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let mut info = AxInfo {
                role,
                name: as_text(&n.name).unwrap_or_default(),
                value: as_text(&n.value).filter(|s| !s.is_empty()),
                ignored: n.ignored,
                ..Default::default()
            };
            for p in n.properties.iter().flatten() {
                match p.name.as_str() {
                    "checked" => {
                        info.checked = match &p.value.value {
                            Some(serde_json::Value::String(s)) if s == "mixed" => Some("mixed"),
                            Some(serde_json::Value::String(s)) if s == "true" => Some("checked"),
                            Some(serde_json::Value::Bool(true)) => Some("checked"),
                            _ => Some("unchecked"),
                        }
                    }
                    "expanded" => info.expanded = Some(truthy(&p.value)),
                    "disabled" => info.disabled = truthy(&p.value),
                    "required" => info.required = truthy(&p.value),
                    "focused" => info.focused = truthy(&p.value),
                    "selected" => info.selected = truthy(&p.value),
                    "pressed" => info.pressed = truthy(&p.value),
                    "invalid" => {
                        info.invalid = !matches!(&p.value.value, Some(serde_json::Value::String(s)) if s == "false")
                    }
                    "readonly" => info.readonly = truthy(&p.value),
                    "modal" => info.modal = truthy(&p.value),
                    "level" => {
                        info.level = p
                            .value
                            .value
                            .as_ref()
                            .and_then(|v| v.as_u64())
                            .map(|l| l.min(6) as u8)
                    }
                    _ => {}
                }
            }
            // Prefer the non-ignored entry if a node appears twice.
            match by_backend.get(&bid) {
                Some(existing) if !existing.ignored && info.ignored => {}
                _ => {
                    by_backend.insert(bid, info);
                }
            }
        }
        Self { by_backend }
    }

    pub fn get(&self, backend_id: i64) -> Option<&AxInfo<'a>> {
        self.by_backend.get(&backend_id)
    }

    pub fn len(&self) -> usize {
        self.by_backend.len()
    }
}
