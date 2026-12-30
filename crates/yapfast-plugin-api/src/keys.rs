//! The keys a manifest's keybind may suggest (`keybinds[].default`), such as
//! `Ctrl+Shift+X`: what Yapfast binds the action to when the plugin is first
//! turned on, which the person changes or takes away in Settings → Keybinds.
//!
//! The words are a closed list, any case, joined by `+`: the modifiers `Ctrl`,
//! `Shift`, `Alt` and `Super`, then one other key. A key that types (a
//! letter, a digit, a mark, Space, Enter) needs Ctrl, Alt or Super with it, as
//! keybinds work in every app and one alone would go off while typing; the
//! function keys, the arrows and the like may go alone.

/// The modifiers, as [`parse`] names them, in the order it gives them.
pub const MODIFIERS: [&str; 4] = ["Ctrl", "Shift", "Alt", "Super"];

/// The keys that aren't modifiers, as [`parse`] names them: each word a
/// manifest may write for it, in any case, then the name.
const KEYS: &[(&[&str], &str)] = &[
    (&["up", "arrowup"], "Up"),
    (&["down", "arrowdown"], "Down"),
    (&["left", "arrowleft"], "Left"),
    (&["right", "arrowright"], "Right"),
    (&["enter", "return"], "Enter"),
    (&["escape", "esc"], "Escape"),
    (&["space"], "Space"),
    (&["tab"], "Tab"),
    (&["backspace"], "Backspace"),
    (&["delete", "del"], "Delete"),
    (&["insert", "ins"], "Insert"),
    (&["home"], "Home"),
    (&["end"], "End"),
    (&["pageup", "pgup"], "PageUp"),
    (&["pagedown", "pgdn"], "PageDown"),
    (&["minus", "-"], "Minus"),
    (&["equal", "equals", "="], "Equal"),
    (&["comma", ","], "Comma"),
    (&["period", "."], "Period"),
    (&["slash", "/"], "Slash"),
    (&["backslash", "\\"], "Backslash"),
    (&["semicolon", ";"], "Semicolon"),
    (&["quote", "'"], "Quote"),
    (&["backquote", "`"], "Backquote"),
    (&["bracketleft", "["], "BracketLeft"),
    (&["bracketright", "]"], "BracketRight"),
];

/// Keys that type, which need Ctrl, Alt or Super with them.
const TYPING: [&str; 14] = [
    "Space",
    "Enter",
    "Tab",
    "Minus",
    "Equal",
    "Comma",
    "Period",
    "Slash",
    "Backslash",
    "Semicolon",
    "Quote",
    "Backquote",
    "BracketLeft",
    "BracketRight",
];

/// The most keys a keybind holds together, as Settings records them.
pub const MOST_KEYS: usize = 4;

/// The keys `text` names, the modifiers first in [`MODIFIERS`]' order and
/// then the one other key, each by its name: `A` to `Z`, `0` to `9`, `F1` to
/// `F24`, or one of the named keys (`Up`, `Enter`, `PageDown`, `Slash`...).
/// `None` for anything else, a key twice, no key past the modifiers, more
/// than [`MOST_KEYS`], or a key that types without Ctrl, Alt or Super.
pub fn parse(text: &str) -> Option<Vec<&'static str>> {
    let mut modifiers = [false; 4];
    let mut key: Option<&'static str> = None;
    let mut count = 0;
    for word in text.split('+').map(str::trim) {
        count += 1;
        let lower = word.to_ascii_lowercase();
        let modifier = match lower.as_str() {
            "ctrl" | "control" => Some(0),
            "shift" => Some(1),
            "alt" | "option" => Some(2),
            "super" | "meta" | "logo" | "win" | "cmd" | "command" => Some(3),
            _ => None,
        };
        if let Some(at) = modifier {
            if modifiers[at] {
                return None;
            }
            modifiers[at] = true;
            continue;
        }
        if key.is_some() {
            return None;
        }
        key = Some(name(&lower)?);
    }
    let key = key?;
    if count > MOST_KEYS {
        return None;
    }
    let types = key.len() == 1 || TYPING.contains(&key);
    if types && !(modifiers[0] || modifiers[2] || modifiers[3]) {
        return None;
    }
    let mut keys: Vec<&'static str> = MODIFIERS
        .iter()
        .zip(modifiers)
        .filter(|(_, held)| *held)
        .map(|(name, _)| *name)
        .collect();
    keys.push(key);
    Some(keys)
}

/// A key's name from a word of a manifest's, lower case.
fn name(lower: &str) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R",
        "S", "T", "U", "V", "W", "X", "Y", "Z",
    ];
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    const FUNCTIONS: [&str; 24] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14",
        "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
    ];
    let mut chars = lower.chars();
    if let (Some(only), None) = (chars.next(), chars.next()) {
        if only.is_ascii_lowercase() {
            return Some(LETTERS[usize::from(only as u8 - b'a')]);
        }
        if only.is_ascii_digit() {
            return Some(DIGITS[usize::from(only as u8 - b'0')]);
        }
    }
    if let Some(number) = lower.strip_prefix('f')
        && let Ok(number) = number.parse::<usize>()
        && (1..=24).contains(&number)
    {
        return Some(FUNCTIONS[number - 1]);
    }
    KEYS.iter()
        .find(|(words, _)| words.contains(&lower))
        .map(|(_, name)| *name)
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn keys_are_read_in_any_case_modifiers_first() {
        assert_eq!(parse("ctrl+shift+x"), Some(vec!["Ctrl", "Shift", "X"]));
        assert_eq!(
            parse("Shift + Ctrl + Up"),
            Some(vec!["Ctrl", "Shift", "Up"])
        );
        assert_eq!(parse("F5"), Some(vec!["F5"]));
        assert_eq!(parse("Alt+7"), Some(vec!["Alt", "7"]));
        assert_eq!(parse("Super+PageDown"), Some(vec!["Super", "PageDown"]));
        assert_eq!(parse("Ctrl+/"), Some(vec!["Ctrl", "Slash"]));
    }

    #[test]
    fn a_key_that_types_needs_ctrl_alt_or_super() {
        for wrong in [
            "x",
            "Shift+X",
            "Space",
            "Shift+Enter",
            "",
            "Ctrl",
            "Ctrl+Ctrl+X",
            "Ctrl+X+Y",
            "Ctrl+Hyper",
            "F25",
        ] {
            assert_eq!(parse(wrong), None, "{wrong:?}");
        }
        assert_eq!(parse("Up"), Some(vec!["Up"]));
    }
}
