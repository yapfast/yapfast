//! Message times in a pattern a plugin gives (`ui.time_options`), as
//! moment.js writes them, which is what Vencord's and BetterDiscord's
//! timestamp plugins take: `YYYY`, `YY`, `MMMM`, `MMM`, `MM`, `M`, `DD`, `D`,
//! `Do`, `dddd`, `ddd`, `HH`, `H`, `hh`, `h`, `mm`, `m`, `ss`, `s`, `A`, `a`,
//! and words in `[brackets]` as they are. One pattern per day: the same day,
//! the day before, the week before, and any other.

use std::sync::RwLock;

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};

/// The patterns for a message's time by how long ago it was sent; one left
/// out keeps Yapfast's own words for that day.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeFormats {
    pub same_day: Option<String>,
    pub last_day: Option<String>,
    pub last_week: Option<String>,
    pub other: Option<String>,
}

impl TimeFormats {
    pub fn is_empty(&self) -> bool {
        self.same_day.is_none()
            && self.last_day.is_none()
            && self.last_week.is_none()
            && self.other.is_none()
    }
}

static FORMATS: RwLock<Option<TimeFormats>> = RwLock::new(None);

/// Sets the patterns for what follows; none goes back to Yapfast's own.
pub fn set(formats: Option<TimeFormats>) {
    *FORMATS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        formats.filter(|formats| !formats.is_empty());
}

/// `seconds` in the pattern for its day from `now`, when a plugin gave one.
pub fn sent(seconds: u64, now: u64) -> Option<String> {
    let formats = FORMATS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let formats = formats.as_ref()?;
    sent_in(&Local, formats, seconds, now)
}

fn sent_in<Tz: TimeZone>(
    zone: &Tz,
    formats: &TimeFormats,
    seconds: u64,
    now: u64,
) -> Option<String> {
    let at = |seconds: u64| {
        DateTime::from_timestamp(i64::try_from(seconds).unwrap_or(i64::MAX), 0)
            .unwrap_or_default()
            .with_timezone(zone)
    };
    let then = at(seconds);
    let days = (at(now).date_naive() - then.date_naive()).num_days();
    let pattern = match days {
        0 => formats.same_day.as_deref(),
        1 => formats.last_day.as_deref(),
        2..=6 => formats.last_week.as_deref(),
        _ => formats.other.as_deref(),
    }?;
    Some(format(&then, pattern))
}

/// `time` in a moment.js `pattern`.
pub fn format<Tz: TimeZone>(time: &DateTime<Tz>, pattern: &str) -> String {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    const DAYS: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    let month = MONTHS[time.month0() as usize];
    let weekday = DAYS[time.weekday().num_days_from_monday() as usize];
    let hour12 = match time.hour() % 12 {
        0 => 12,
        hour => hour,
    };
    let ordinal = |day: u32| {
        let suffix = match (day % 10, day % 100) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        };
        format!("{day}{suffix}")
    };
    // The longest tokens first, so `MMMM` isn't read as two `MM`s.
    let tokens: [(&str, String); 21] = [
        ("YYYY", format!("{:04}", time.year())),
        ("MMMM", month.to_owned()),
        ("dddd", weekday.to_owned()),
        ("MMM", month[..3].to_owned()),
        ("ddd", weekday[..3].to_owned()),
        ("YY", format!("{:02}", time.year().rem_euclid(100))),
        ("MM", format!("{:02}", time.month())),
        ("DD", format!("{:02}", time.day())),
        ("Do", ordinal(time.day())),
        ("HH", format!("{:02}", time.hour())),
        ("hh", format!("{hour12:02}")),
        ("mm", format!("{:02}", time.minute())),
        ("ss", format!("{:02}", time.second())),
        ("M", time.month().to_string()),
        ("D", time.day().to_string()),
        ("H", time.hour().to_string()),
        ("h", hour12.to_string()),
        ("m", time.minute().to_string()),
        ("s", time.second().to_string()),
        ("A", if time.hour() < 12 { "AM" } else { "PM" }.to_owned()),
        ("a", if time.hour() < 12 { "am" } else { "pm" }.to_owned()),
    ];
    let mut out = String::with_capacity(pattern.len() + 8);
    let mut rest = pattern;
    'next: while !rest.is_empty() {
        if let Some(inner) = rest.strip_prefix('[')
            && let Some(end) = inner.find(']')
        {
            out.push_str(&inner[..end]);
            rest = &inner[end + 1..];
            continue;
        }
        for (token, value) in &tokens {
            if let Some(after) = rest.strip_prefix(token) {
                out.push_str(value);
                rest = after;
                continue 'next;
            }
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            out.push(c);
        }
        rest = chars.as_str();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

    #[test]
    fn a_moment_pattern_writes_the_time_and_keeps_bracketed_words() {
        let zone = FixedOffset::east_opt(0).unwrap();
        let time = zone.with_ymd_and_hms(2026, 3, 1, 21, 5, 9).unwrap();
        assert_eq!(format(&time, "YYYY-MM-DD HH:mm:ss"), "2026-03-01 21:05:09");
        assert_eq!(
            format(&time, "dddd, MMMM Do [at] h:mm A"),
            "Sunday, March 1st at 9:05 PM"
        );
        assert_eq!(format(&time, "ddd D MMM YY"), "Sun 1 Mar 26");
    }

    #[test]
    fn each_day_takes_its_pattern_and_a_missing_one_yapfasts_own() {
        let zone = FixedOffset::east_opt(0).unwrap();
        let formats = TimeFormats {
            same_day: Some("[Today] HH:mm".into()),
            last_week: Some("dddd".into()),
            ..TimeFormats::default()
        };
        let now = zone
            .with_ymd_and_hms(2026, 3, 6, 12, 0, 0)
            .unwrap()
            .timestamp() as u64;
        let earlier = now - 3600;
        assert_eq!(
            sent_in(&zone, &formats, earlier, now).as_deref(),
            Some("Today 11:00")
        );
        assert_eq!(
            sent_in(&zone, &formats, now - 86_400, now),
            None,
            "yesterday's own"
        );
        assert_eq!(
            sent_in(&zone, &formats, now - 3 * 86_400, now).as_deref(),
            Some("Tuesday")
        );
    }
}
