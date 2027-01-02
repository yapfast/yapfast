//! A code block fenced as `ansi`, as Discord's client draws one: its terminal
//! codes taken out of the text, and the colours and styles they set kept on
//! its runs.
//!
//! The rules and the palette are read from Discord's web client. It draws
//! bold, italic, underline, strikethrough and colours; other styles, such as
//! dim and reversed, and codes that move a cursor go without a trace.

use std::ops::RangeInclusive;

use crate::markdown::Run;

/// Colours 0 to 15 in Discord's default dark theme: black, red, green,
/// yellow, blue, magenta, cyan and white, then each of them bright.
const PALETTE: [u32; 16] = [
    0x000000, 0xde464a, 0x1b8d4d, 0xb36c00, 0x1a7ce6, 0xd53fae, 0x008995, 0xb6b7bc, 0x70717a,
    0xf47470, 0x21bb63, 0xe79418, 0x5865f2, 0xff4cd2, 0x2fa9b3, 0xffffff,
];

/// What the codes so far have set.
#[derive(Clone, Copy, Default)]
struct Style {
    color: Option<u32>,
    ground: Option<u32>,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

/// `text` without its codes, a run for each style in it.
pub fn runs(text: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut style = Style::default();
    let mut rest = text;
    while !rest.is_empty() {
        let (shown, code, after) = next_code(rest);
        if !shown.is_empty() {
            let run = Run {
                text: shown.to_owned(),
                code: true,
                bold: style.bold,
                italic: style.italic,
                underline: style.underline,
                strike: style.strike,
                color: style.color,
                ground: style.ground,
                ..Run::default()
            };
            match runs.last_mut() {
                Some(last) if last.same_style(&run) => last.text.push_str(shown),
                _ => runs.push(run),
            }
        }
        if let Some(code) = code {
            style.apply(code);
        }
        rest = after;
    }
    runs
}

/// The text before the first code in `text`, the numbers of that code when it
/// sets a style, and the text after it.
fn next_code(text: &str) -> (&str, Option<&str>, &str) {
    const NUMBERS: RangeInclusive<u8> = b'0'..=b'?';
    const BETWEEN: RangeInclusive<u8> = b' '..=b'/';
    const END: RangeInclusive<u8> = b'@'..=b'~';
    let bytes = text.as_bytes();
    for (start, _) in text.match_indices("\x1b[") {
        let count = |from: usize, kind: RangeInclusive<u8>| {
            bytes[from..]
                .iter()
                .take_while(|byte| kind.contains(byte))
                .count()
        };
        let numbers = start + 2;
        let between = numbers + count(numbers, NUMBERS);
        let end = between + count(between, BETWEEN);
        // Not a whole code: it shows as typed.
        let Some(letter) = bytes.get(end).filter(|byte| END.contains(byte)) else {
            continue;
        };
        let styles = *letter == b'm' && end == between;
        return (
            &text[..start],
            styles.then(|| &text[numbers..between]),
            &text[end + 1..],
        );
    }
    (text, None, "")
}

impl Style {
    /// What `numbers`, split by `;`, set. As in Discord's client, a code's
    /// resets all count before anything it sets, whatever their order.
    fn apply(&mut self, numbers: &str) {
        let mut set = Style::default();
        let mut numbers = numbers.split(';');
        while let Some(number) = numbers.next() {
            let Ok(number) = number.parse::<u32>() else {
                continue;
            };
            match number {
                0 => *self = Style::default(),
                1 => set.bold = true,
                3 => set.italic = true,
                4 => set.underline = true,
                9 => set.strike = true,
                21 | 22 => self.bold = false,
                23 => self.italic = false,
                24 => self.underline = false,
                29 => self.strike = false,
                30..=37 => set.color = indexed(number - 30),
                38 => set.color = extended(&mut numbers).or(set.color),
                39 => self.color = None,
                40..=47 => set.ground = indexed(number - 40),
                48 => set.ground = extended(&mut numbers).or(set.ground),
                49 => self.ground = None,
                90..=97 => set.color = indexed(number - 90 + 8),
                100..=107 => set.ground = indexed(number - 100 + 8),
                _ => {}
            }
        }
        self.color = set.color.or(self.color);
        self.ground = set.ground.or(self.ground);
        self.bold |= set.bold;
        self.italic |= set.italic;
        self.underline |= set.underline;
        self.strike |= set.strike;
    }
}

/// The colour after a 38 or 48: `2` and its red, green and blue, or `5` and
/// one of the 256 colours.
fn extended<'a>(numbers: &mut impl Iterator<Item = &'a str>) -> Option<u32> {
    let mut number = || numbers.next()?.parse::<u32>().ok();
    match number()? {
        2 => {
            let (red, green, blue) = (number(), number(), number());
            Some(rgb(red?, green?, blue?))
        }
        5 => indexed(number()?),
        _ => None,
    }
}

/// One of a terminal's 256 colours: the palette, a cube of 6 by 6 by 6, and
/// 24 greys.
fn indexed(index: u32) -> Option<u32> {
    const LEVELS: [u32; 6] = [0, 95, 135, 175, 215, 255];
    match index {
        0..=15 => Some(PALETTE[index as usize]),
        16..=231 => {
            let level = |step: u32| LEVELS[((index - 16) / step % 6) as usize];
            Some(rgb(level(36), level(6), level(1)))
        }
        232..=255 => {
            let grey = 8 + (index - 232) * 10;
            Some(rgb(grey, grey, grey))
        }
        _ => None,
    }
}

fn rgb(red: u32, green: u32, blue: u32) -> u32 {
    red.min(255) << 16 | green.min(255) << 8 | blue.min(255)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each run's text, colour and whether it's bold.
    fn drawn(text: &str) -> Vec<(String, Option<u32>, bool)> {
        runs(text)
            .into_iter()
            .map(|run| (run.text, run.color, run.bold))
            .collect()
    }

    #[test]
    fn codes_go_and_what_they_set_stays() {
        let text = "\x1b[2;1;2m\x1b[38;2;64;222;64mอย่าเชื่อ\x1b[0m ถ้า \x1b[7;31mwin10\x1b[0m > bios";
        assert_eq!(
            drawn(text),
            [
                ("อย่าเชื่อ".to_owned(), Some(0x40de40), true),
                (" ถ้า ".to_owned(), None, false),
                ("win10".to_owned(), Some(PALETTE[1]), false),
                (" > bios".to_owned(), None, false),
            ]
        );
    }

    #[test]
    fn every_kind_of_colour() {
        for (code, color, ground) in [
            ("30", Some(0x000000), None),
            ("97", Some(0xffffff), None),
            ("41", None, Some(PALETTE[1])),
            ("104", None, Some(PALETTE[12])),
            ("38;5;9", Some(PALETTE[9]), None),
            ("38;5;16", Some(0x000000), None),
            ("38;5;208", Some(0xff8700), None),
            ("48;5;255", None, Some(0xeeeeee)),
            ("38;2;999;0;1", Some(0xff0001), None),
            // Resets count first, whatever their order.
            ("31;0", Some(PALETTE[1]), None),
            // Nothing Discord has a colour for.
            ("38;5;256", None, None),
            ("38;2;1;2", None, None),
            ("38", None, None),
            ("", None, None),
            ("7", None, None),
        ] {
            let runs = runs(&format!("\x1b[{code}mx"));
            assert_eq!(runs.len(), 1, "{code}");
            assert_eq!(runs[0].text, "x", "{code}");
            assert_eq!((runs[0].color, runs[0].ground), (color, ground), "{code}");
        }
    }

    #[test]
    fn styles_start_and_stop() {
        let runs = runs("\x1b[1;3;4;9ma\x1b[22;23mb\x1b[24;29mc");
        let styles: Vec<_> = runs
            .iter()
            .map(|run| (run.bold, run.italic, run.underline, run.strike))
            .collect();
        assert_eq!(
            styles,
            [
                (true, true, true, true),
                (false, false, true, true),
                (false, false, false, false),
            ]
        );
    }

    #[test]
    fn text_that_is_no_code_shows_as_typed() {
        for text in [
            "",
            "plain",
            "[31mred",
            "\x1b",
            "\x1b[",
            "\x1b[31",
            "\x1b[31ก",
        ] {
            let shown: String = runs(text).into_iter().map(|run| run.text).collect();
            assert_eq!(shown, text);
        }
        // Codes that set no style go too.
        assert_eq!(
            drawn("a\x1b[2Kb\x1b[?25lc"),
            [("abc".to_owned(), None, false)]
        );
    }
}
