//! Read the gettext fields used by the interface. A blank line separates
//! entries, and a quoted continuation belongs to the preceding field.

use std::collections::BTreeMap;

pub fn parse(source: &str) -> BTreeMap<(String, String), Vec<String>> {
    let mut entries = BTreeMap::new();
    let mut lines = source.lines().map(str::trim).peekable();
    while lines.peek().is_some() {
        let mut context = String::new();
        let mut id = String::new();
        let mut forms = Vec::new();
        let mut fuzzy = false;
        while let Some(line) = lines.next().filter(|line| !line.is_empty()) {
            if line.starts_with('#') {
                fuzzy |= line.starts_with("#,") && line.contains("fuzzy");
                continue;
            }
            let (field, literal) = line.split_once(' ').expect("missing PO string");
            let mut value = unquote(literal);
            while let Some(more) = lines.next_if(|line| line.starts_with('"')) {
                value.push_str(&unquote(more));
            }
            match field {
                "msgctxt" => context = value,
                "msgid" => id = value,
                "msgid_plural" => (),
                "msgstr" => forms.push(value),
                _ => {
                    let index = field
                        .strip_prefix("msgstr[")
                        .and_then(|s| s.strip_suffix(']'))
                        .and_then(|s| s.parse::<u8>().ok())
                        .expect("invalid PO field");
                    let index = usize::from(index);
                    if forms.len() <= index {
                        forms.resize(index + 1, String::new());
                    }
                    forms[index] = value;
                }
            }
        }
        if !id.is_empty() && !fuzzy && forms.iter().any(|form| !form.is_empty()) {
            entries.insert((context, id), forms);
        }
    }
    entries
}

/// A `.po` string literal's text: the quoted part with its escapes undone.
fn unquote(literal: &str) -> String {
    let literal = literal.trim();
    let inner = literal
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(literal);
    let mut text = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            text.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => text.push('\n'),
            Some('t') => text.push('\t'),
            Some('r') => text.push('\r'),
            Some('"') => text.push('"'),
            Some('\\') => text.push('\\'),
            Some(other) => {
                text.push('\\');
                text.push(other);
            }
            None => text.push('\\'),
        }
    }
    text
}
