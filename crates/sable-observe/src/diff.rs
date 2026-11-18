//! Step-to-step observation deltas.
//!
//! After the first step an agent rarely needs the whole page again: it needs
//! to know what its action changed. Lines are keyed by content (which embeds
//! stable ids), so an unchanged control is an unchanged line.

use similar::{DiffOp, capture_diff_slices};

use crate::render::Rendered;

#[derive(Debug, Clone)]
pub struct Delta {
    pub text: String,
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
}

fn leading_id(line: &str) -> Option<&str> {
    let t = line.trim_start();
    let t = t.strip_prefix("- ").unwrap_or(t);
    let start = t.find('[')?;
    let rest = &t[start + 1..];
    let end = rest.find([' ', ']'])?;
    let id = &rest[..end];
    (id.len() == 5).then_some(id)
}

/// Encode `cur` relative to `prev`. Returns `None` when more than
/// `max_ratio` of the lines changed — send a full observation instead.
pub fn delta(prev: &Rendered, cur: &Rendered, max_ratio: f64) -> Option<Delta> {
    let ops = capture_diff_slices(similar::Algorithm::Myers, &prev.lines, &cur.lines);
    let mut removed: Vec<&str> = Vec::new();
    let mut added: Vec<&str> = Vec::new();
    let mut body: Vec<String> = Vec::new();

    let flush = |removed: &mut Vec<&str>,
                 added: &mut Vec<&str>,
                 body: &mut Vec<String>,
                 changed: &mut usize| {
        // Pair removed/added lines that start with the same control id.
        let mut used = vec![false; added.len()];
        for r in removed.iter() {
            let pair = leading_id(r).and_then(|id| {
                added
                    .iter()
                    .enumerate()
                    .position(|(k, a)| !used[k] && leading_id(a) == Some(id))
            });
            match pair {
                Some(k) => {
                    used[k] = true;
                    *changed += 1;
                    body.push(format!("~ {}", added[k]));
                }
                None => body.push(format!("- {r}")),
            }
        }
        for (k, a) in added.iter().enumerate() {
            if !used[k] {
                body.push(format!("+ {a}"));
            }
        }
        removed.clear();
        added.clear();
    };

    let (mut n_add, mut n_rem, mut n_chg) = (0usize, 0usize, 0usize);
    for op in ops {
        match op {
            DiffOp::Equal { .. } => flush(&mut removed, &mut added, &mut body, &mut n_chg),
            DiffOp::Delete {
                old_index, old_len, ..
            } => {
                removed.extend(
                    prev.lines[old_index..old_index + old_len]
                        .iter()
                        .map(String::as_str),
                );
            }
            DiffOp::Insert {
                new_index, new_len, ..
            } => {
                added.extend(
                    cur.lines[new_index..new_index + new_len]
                        .iter()
                        .map(String::as_str),
                );
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                removed.extend(
                    prev.lines[old_index..old_index + old_len]
                        .iter()
                        .map(String::as_str),
                );
                added.extend(
                    cur.lines[new_index..new_index + new_len]
                        .iter()
                        .map(String::as_str),
                );
            }
        }
    }
    flush(&mut removed, &mut added, &mut body, &mut n_chg);
    for l in &body {
        match l.as_bytes().first() {
            Some(b'+') => n_add += 1,
            Some(b'-') => n_rem += 1,
            _ => {}
        }
    }

    let total = prev.lines.len().max(cur.lines.len()).max(1);
    let changes = n_add + n_rem + n_chg;
    // Small absolute changes are always worth a delta, even on tiny pages.
    if changes > 3 && changes as f64 / total as f64 > max_ratio {
        return None;
    }
    let mut text = cur.header.clone();
    if prev.header != cur.header {
        text.push_str("\n(page header changed)");
    }
    if body.is_empty() {
        text.push_str("\n(no visible changes)");
    } else {
        text.push_str(&format!("\n(delta: +{n_add} -{n_rem} ~{n_chg})"));
        for l in body {
            text.push('\n');
            text.push_str(&l);
        }
    }
    Some(Delta {
        text,
        added: n_add,
        removed: n_rem,
        changed: n_chg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(lines: &[&str]) -> Rendered {
        Rendered {
            header: "@page".into(),
            lines: lines.iter().map(|s| s.to_string()).collect(),
            visible_ids: vec![],
        }
    }

    #[test]
    fn pairs_changed_controls() {
        let a = r(&["h1 Cart", "[f0abc textbox \"Qty\" =\"1\"]", "Total $5"]);
        let b = r(&["h1 Cart", "[f0abc textbox \"Qty\" =\"2\"]", "Total $10"]);
        let d = delta(&a, &b, 1.0).unwrap();
        assert!(
            d.text.contains("~ [f0abc textbox \"Qty\" =\"2\"]"),
            "{}",
            d.text
        );
        assert!(
            d.text.contains("- Total $5") && d.text.contains("+ Total $10"),
            "{}",
            d.text
        );
        assert_eq!((d.changed, d.added, d.removed), (1, 1, 1));
    }

    #[test]
    fn no_change() {
        let a = r(&["x", "y"]);
        assert!(
            delta(&a, &a, 0.5)
                .unwrap()
                .text
                .contains("no visible changes")
        );
    }

    #[test]
    fn falls_back_when_mostly_new() {
        let a = r(&["a", "b", "c", "d", "e"]);
        let b = r(&["v", "w", "x", "y", "z"]);
        assert!(delta(&a, &b, 0.4).is_none());
    }
}
