//! Stable element ids.
//!
//! An id is `<class prefix><4 base-36 chars>`, derived from what the element
//! *is* (role, accessible name), *where* it is (landmark path) and *which
//! record* it belongs to (row / list-item text), never from its position in
//! the DOM. Re-renders, inserted siblings and reloads keep ids stable, which
//! is what makes step-to-step diffs and replayable skills possible.

use std::collections::{HashMap, HashSet};

use xxhash_rust::xxh3::xxh3_64_with_seed;

use crate::build::{Block, Content, Control, Inline};

const ALPHABET: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
const SPACE: u64 = 36 * 36 * 36 * 36;

fn encode(mut h: u64) -> String {
    h %= SPACE;
    let mut s = [0u8; 4];
    for slot in s.iter_mut().rev() {
        *slot = ALPHABET[(h % 36) as usize];
        h /= 36;
    }
    String::from_utf8(s.to_vec()).expect("ascii")
}

/// The identifying text of a record: its first text run (usually the
/// order number, item title, first cell…), not the whole row, so that
/// status columns and counters changing don't change ids.
fn record_key(b: &Block) -> String {
    fn first_text(b: &Block) -> Option<String> {
        for c in &b.content {
            match c {
                Content::Line(l) => {
                    for it in &l.items {
                        match it {
                            Inline::Text { s, .. } if !s.trim().is_empty() => {
                                return Some(s.chars().take(32).collect());
                            }
                            // A record's first cell is often a control (title link).
                            Inline::Ctrl(_) => return None,
                            _ => {}
                        }
                    }
                }
                Content::Block(inner) => {
                    if let Some(t) = first_text(inner) {
                        return Some(t);
                    }
                }
            }
        }
        None
    }
    first_text(b).unwrap_or_default()
}

fn annotate(b: &Block, path: &mut Vec<String>, record: Option<&str>, controls: &mut [Control]) {
    let pushed = match b.role {
        Some(r) if r.is_landmark() => {
            let seg = if b.label.is_empty() {
                r.prefix()
            } else {
                format!("{} {:?}", r.prefix(), b.label)
            };
            path.push(seg);
            true
        }
        _ => false,
    };
    let own_record;
    let record = match b.role {
        Some(r) if r.is_record() => {
            own_record = record_key(b);
            Some(own_record.as_str())
        }
        _ => record,
    };
    let mut first_ctrl_name: Option<String> = None;
    for c in &b.content {
        match c {
            Content::Line(l) => {
                for it in &l.items {
                    if let Inline::Ctrl(k) = it {
                        // In a record whose first item is a control (a title
                        // link), that control's name identifies the record.
                        let ctx = match record {
                            Some(r) if !r.is_empty() => r.to_string(),
                            Some(_) => first_ctrl_name.clone().unwrap_or_default(),
                            None => String::new(),
                        };
                        if record.is_some() && first_ctrl_name.is_none() {
                            first_ctrl_name = Some(controls[*k].name.clone());
                        }
                        controls[*k].path = path.join(">");
                        controls[*k].context = ctx;
                    }
                }
            }
            Content::Block(inner) => annotate(inner, path, record, controls),
        }
    }
    if pushed {
        path.pop();
    }
}

/// Fill in `Control::id` for every control under `root`.
pub(crate) fn assign(root: &Block, controls: &mut [Control]) {
    annotate(root, &mut Vec::new(), None, controls);
    let mut occurrences: HashMap<String, u32> = HashMap::new();
    let mut used: HashSet<String> = HashSet::with_capacity(controls.len());
    for c in controls.iter_mut() {
        let base = format!(
            "{}|{}|{}|{}|{}",
            c.class.prefix(),
            c.role,
            c.name,
            c.path,
            c.context
        );
        let n = occurrences.entry(base.clone()).or_insert(0);
        let key = format!("{base}#{n}");
        *n += 1;
        let mut seed = 0u64;
        loop {
            let id = format!(
                "{}{}",
                c.class.prefix(),
                encode(xxh3_64_with_seed(key.as_bytes(), seed))
            );
            if used.insert(id.clone()) {
                c.id = id;
                break;
            }
            seed += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_is_four_chars() {
        assert_eq!(encode(0), "0000");
        assert_eq!(encode(SPACE - 1), "zzzz");
        assert_eq!(encode(SPACE), "0000");
    }
}
