//! Split the wire text, so mentions and custom emoji count toward the limit.

/// Each cut carries the fence that is open at that point, if any.
#[derive(Clone, Copy)]
struct Cut<'a> {
    end: usize,
    fence: Option<&'a str>,
}

pub(super) fn parts(mut text: &str, limit: usize) -> impl Iterator<Item = String> {
    let mut fence: Option<&str> = None;
    let mut at_line_start = true;
    std::iter::from_fn(move || {
        if text.trim().is_empty() {
            return None;
        }
        let prefix = fence.map_or(0, |line| line.chars().count());
        if text.chars().take(limit - prefix + 1).count() <= limit - prefix {
            let last = text;
            text = "";
            return Some(format!("{}{last}", fence.unwrap_or_default()));
        }
        let mut open = fence;
        let mut hard = Cut { end: 0, fence };
        let mut natural = [None; 3];
        let mut offset_in_text = 0;
        let mut chars = prefix;
        for line in text.split_inclusive('\n') {
            let end = offset_in_text + line.len();
            let next_fence = if at_line_start || end != line.len() {
                fence_after(line, open)
            } else {
                open
            };
            // A delimiter line must travel whole, so its language and
            // the fence itself are not cut between messages.
            let delimiter = next_fence != open;
            for (offset, ch) in line.char_indices() {
                let cut = offset_in_text + offset + ch.len_utf8();
                chars += 1;
                let after = if cut == end { next_fence } else { open };
                let closing = if after.is_some() { 4 } else { 0 };
                if chars + closing > limit {
                    break;
                }
                if delimiter && cut != end {
                    continue;
                }
                hard = Cut {
                    end: cut,
                    fence: after,
                };
                if chars - prefix >= (limit - prefix) / 2
                    && ch.is_whitespace()
                    && !(delimiter && after.is_some())
                {
                    let boundary = if text[..cut].ends_with("\n\n") {
                        2
                    } else if ch == '\n' {
                        1
                    } else {
                        0
                    };
                    natural[boundary] = Some(hard);
                }
            }
            if hard.end != end {
                break;
            }
            open = next_fence;
            offset_in_text = end;
        }
        let cut = natural.into_iter().rev().flatten().next().unwrap_or(hard);
        let (head, tail) = text.split_at(cut.end);
        let closing = match (cut.fence, head.ends_with('\n')) {
            (Some(_), true) => "```",
            (Some(_), false) => "\n```",
            (None, _) => "",
        };
        let part = format!("{}{head}{closing}", fence.unwrap_or_default());
        fence = cut.fence;
        at_line_start = head.ends_with('\n');
        text = tail;
        Some(part)
    })
    .filter(|part| !part.trim().is_empty())
}

fn fence_after<'a>(line: &'a str, open: Option<&'a str>) -> Option<&'a str> {
    let Some(info) = line.trim_start_matches([' ', '\t']).strip_prefix("```") else {
        return open;
    };
    match open {
        Some(_) if line.len() <= 128 && info.trim().is_empty() => None,
        None if line.ends_with('\n') && line.len() <= 128 && !info.contains('`') => Some(line),
        _ => open,
    }
}

#[cfg(test)]
mod tests {
    use super::parts;

    #[test]
    fn split_message_counts_unicode_and_uses_the_account_limit() {
        let body = "💬".repeat(5_500);
        for (limit, expected) in [
            (2_000, vec![2_000, 2_000, 1_500]),
            (4_000, vec![4_000, 1_500]),
        ] {
            let chunks: Vec<_> = parts(&body, limit).collect();
            assert_eq!(
                chunks
                    .iter()
                    .map(|part| part.chars().count())
                    .collect::<Vec<_>>(),
                expected
            );
            assert_eq!(chunks.concat(), body);
        }
    }

    #[test]
    fn split_message_prefers_paragraphs_then_lines_and_spaces() {
        for separator in ["\n\n", "\n", " "] {
            let first = format!("{}{separator}", "a".repeat(1_700));
            let body = format!("{first}{} {}", "b".repeat(100), "c".repeat(400));
            let chunks: Vec<_> = parts(&body, 2_000).collect();
            assert_eq!(
                chunks[0],
                if separator == " " {
                    &body[..first.len() + 101]
                } else {
                    &first
                }
            );
            assert_eq!(chunks.concat(), body);
        }
    }

    #[test]
    fn split_message_closes_and_reopens_fenced_code() {
        let prefix = "```rust\n";
        let body = format!("{prefix}{}\n```\nafter", "x".repeat(4_500));
        let chunks: Vec<_> = parts(&body, 2_000).collect();
        assert_eq!(chunks.len(), 3);
        for chunk in &chunks {
            assert!(chunk.chars().count() <= 2_000);
            assert!(chunk.starts_with(prefix));
            assert_eq!(chunk.matches("```").count(), 2);
        }
        assert_eq!(chunks.concat().matches('x').count(), 4_500);
        assert!(chunks[2].ends_with("\n```\nafter"));
    }
}
