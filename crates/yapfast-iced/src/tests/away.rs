//! Whether anyone is using the computer: the window's input and the
//! system's idle time, which a test gives as a made-up reading.

use std::time::Duration;

use super::preview;
use crate::away::{self, Event, QUIET, Verdict, judge, last_input};

const NOW: u64 = 10_000_000;

fn seconds(count: u64) -> Duration {
    Duration::from_secs(count)
}

fn ago(count: u64) -> u64 {
    NOW - count * 1000
}

#[test]
fn input_in_the_window_alone_decides_where_the_system_cant_say() {
    assert_eq!(last_input(ago(40), None, NOW), ago(40));
    assert_eq!(judge(None, ago(40), NOW), Verdict::Quiet(ago(40)));
    assert_eq!(judge(None, ago(3), NOW), Verdict::Busy(QUIET - seconds(3)));
}

#[test]
fn someone_in_another_app_is_there_though_the_window_was_left_alone() {
    // The window saw nothing for an hour; a game did 2 s ago.
    let last = last_input(ago(3600), Some(seconds(2)), NOW);
    assert_eq!(last, ago(2));
    assert_eq!(judge(None, last, NOW), Verdict::Busy(QUIET - seconds(2)));
}

#[test]
fn input_in_the_window_counts_whatever_the_system_says() {
    // A system reading that is out of date can't make the window's input
    // older.
    let last = last_input(ago(1), Some(seconds(3600)), NOW);
    assert_eq!(last, ago(1));
    assert_eq!(judge(None, last, NOW), Verdict::Busy(QUIET - seconds(1)));
}

#[test]
fn nobody_for_the_whole_time_goes_quiet_since_the_last_input() {
    let last = last_input(ago(600), Some(seconds(300)), NOW);
    assert_eq!(judge(None, last, NOW), Verdict::Quiet(ago(300)));
    // Just short of QUIET it is still being used.
    let near = last_input(ago(600), Some(seconds(14)), NOW);
    assert_eq!(judge(None, near, NOW), Verdict::Busy(seconds(1)));
}

#[test]
fn quiet_ends_at_input_after_it_and_not_at_a_reading_of_the_same_input() {
    let since = ago(300);
    // The same input read again a poll later, a tick off.
    assert_eq!(judge(Some(since), since + 1_000, NOW), Verdict::Away);
    assert_eq!(judge(Some(since), since + 2_000, NOW), Verdict::Away);
    assert_eq!(judge(Some(since), since + 2_001, NOW), Verdict::Back);
    assert_eq!(judge(Some(since), ago(1), NOW), Verdict::Back);
}

/// A person at a made-up system's idle time, polled as the window does:
/// every 10 s while quiet, and when the 15 s timer says before.
fn run(inputs: &[(u64, u64)], until: u64) -> Vec<(u64, &'static str)> {
    // `inputs` are the spans, in seconds, someone presses something every
    // second in; the window never sees any of it.
    let idle_at = |now_s: u64| -> Duration {
        let last = inputs
            .iter()
            .filter(|(from, _)| *from <= now_s)
            .map(|(from, to)| (*to).min(now_s).max(*from))
            .max();
        seconds(now_s - last.unwrap_or(0))
    };
    let mut told = Vec::new();
    let mut quiet_since: Option<u64> = None;
    let mut next = 15;
    while next <= until {
        let now = 1_000_000_000 + next * 1000;
        let window = 1_000_000_000;
        let last = last_input(window, Some(idle_at(next)), now);
        match judge(quiet_since, last, now) {
            Verdict::Busy(wait) => next += wait.as_secs().max(1),
            Verdict::Quiet(since) => {
                quiet_since = Some(since);
                told.push(((since - 1_000_000_000) / 1000, "quiet"));
                next += 10;
            }
            Verdict::Away => next += 10,
            Verdict::Back => {
                quiet_since = None;
                told.push(((last - 1_000_000_000) / 1000, "back"));
                next += 15;
            }
        }
    }
    told
}

#[test]
fn a_game_for_ten_minutes_never_goes_quiet_and_leaving_it_does_since_the_last_key() {
    // Keys until 600 s, nothing until 900 s, keys again from 900 s to 960 s.
    // Quiet from 615 s and read every 10 s: the reading at 905 s finds them
    // back.
    let told = run(&[(0, 600), (900, 960)], 1000);
    assert_eq!(told, vec![(600, "quiet"), (905, "back"), (960, "quiet")]);
}

#[test]
fn a_stale_watch_is_let_go() {
    let (mut app, _folder) = preview();
    app.away.inactive = true;
    app.away.since = 1;
    let old = app.away.watch;
    // Someone used the window: a new watch starts.
    let _ = away::update(&mut app, Event::Used);
    assert!(!app.away.inactive);
    assert_eq!(app.away.watch, old + 1);
    // The answer to the old watch's question changes nothing.
    app.away.inactive = true;
    app.away.since = 1;
    let _ = away::update(&mut app, Event::Read(old, Some(Duration::ZERO)));
    assert!(app.away.inactive, "an old answer is let go");
}

#[test]
fn the_systems_input_ends_the_quiet() {
    let (mut app, _folder) = preview();
    app.away.inactive = true;
    app.away.since = 1;
    let watch = app.away.watch;
    // Someone used another app just now.
    let _ = away::update(&mut app, Event::Read(watch, Some(Duration::ZERO)));
    assert!(!app.away.inactive);
    assert_eq!(app.away.watch, watch + 1);
}

#[test]
fn no_answer_leaves_the_quiet_to_the_windows_input() {
    let (mut app, _folder) = preview();
    app.away.inactive = true;
    // Quiet since a time nothing in the window comes after.
    app.away.since = u64::MAX / 2;
    let watch = app.away.watch;
    let _ = away::update(&mut app, Event::Read(watch, None));
    assert!(app.away.inactive);
}
