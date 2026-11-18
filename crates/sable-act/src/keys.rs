//! Key names → CDP key event fields.

pub const ALT: i64 = 1;
pub const CTRL: i64 = 2;
pub const META: i64 = 4;
pub const SHIFT: i64 = 8;

#[derive(Debug, Clone, PartialEq)]
pub struct KeySpec {
    pub key: String,
    pub code: String,
    pub vk: i64,
    /// Text inserted by the key (Enter inserts "\r").
    pub text: Option<String>,
    pub modifiers: i64,
}

fn named(k: &str) -> Option<(&'static str, &'static str, i64, Option<&'static str>)> {
    Some(match k.to_ascii_lowercase().as_str() {
        "enter" | "return" => ("Enter", "Enter", 13, Some("\r")),
        "tab" => ("Tab", "Tab", 9, None),
        "escape" | "esc" => ("Escape", "Escape", 27, None),
        "backspace" => ("Backspace", "Backspace", 8, None),
        "delete" | "del" => ("Delete", "Delete", 46, None),
        "space" | " " => (" ", "Space", 32, Some(" ")),
        "arrowup" | "up" => ("ArrowUp", "ArrowUp", 38, None),
        "arrowdown" | "down" => ("ArrowDown", "ArrowDown", 40, None),
        "arrowleft" | "left" => ("ArrowLeft", "ArrowLeft", 37, None),
        "arrowright" | "right" => ("ArrowRight", "ArrowRight", 39, None),
        "home" => ("Home", "Home", 36, None),
        "end" => ("End", "End", 35, None),
        "pageup" => ("PageUp", "PageUp", 33, None),
        "pagedown" => ("PageDown", "PageDown", 34, None),
        _ => return None,
    })
}

/// Parse `"Enter"`, `"a"`, `"Control+A"`, `"Shift+Tab"`.
pub fn parse(chord: &str) -> Result<KeySpec, String> {
    let parts: Vec<&str> = chord
        .split('+')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    let (last, mods) = match parts.split_last() {
        Some(x) => x,
        None if chord.contains('+') => (&"+", &[][..]),
        None => return Err("empty key".into()),
    };
    let mut modifiers = 0;
    for m in mods {
        modifiers |= match m.to_ascii_lowercase().as_str() {
            "alt" | "option" => ALT,
            "ctrl" | "control" => CTRL,
            "meta" | "cmd" | "command" => META,
            "shift" => SHIFT,
            other => return Err(format!("unknown modifier {other:?}")),
        };
    }
    if let Some((key, code, vk, text)) = named(last) {
        return Ok(KeySpec {
            key: key.into(),
            code: code.into(),
            vk,
            text: if modifiers & (CTRL | META | ALT) == 0 {
                text.map(str::to_string)
            } else {
                None
            },
            modifiers,
        });
    }
    let mut chars = last.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => {
            let upper = c.to_ascii_uppercase();
            let code = if c.is_ascii_alphabetic() {
                format!("Key{upper}")
            } else if c.is_ascii_digit() {
                format!("Digit{c}")
            } else {
                String::new()
            };
            let shifted = modifiers & SHIFT != 0;
            let ch = if shifted { upper } else { c };
            Ok(KeySpec {
                key: ch.to_string(),
                code,
                vk: upper as i64,
                text: if modifiers & (CTRL | META | ALT) == 0 {
                    Some(ch.to_string())
                } else {
                    None
                },
                modifiers,
            })
        }
        _ => Err(format!("unknown key {last:?}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let e = parse("Enter").unwrap();
        assert_eq!(
            (e.key.as_str(), e.vk, e.text.as_deref()),
            ("Enter", 13, Some("\r"))
        );
        let c = parse("Control+a").unwrap();
        assert_eq!((c.modifiers, c.code.as_str(), c.text), (CTRL, "KeyA", None));
        assert_eq!(parse("Shift+Tab").unwrap().modifiers, SHIFT);
        assert!(parse("Hyper+x").is_err());
        assert_eq!(parse("7").unwrap().code, "Digit7");
    }
}
