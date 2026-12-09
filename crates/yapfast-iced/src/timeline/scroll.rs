//! Where the timeline is scrolled to, and keeping it there: rows measured
//! as they're built, the row someone reads kept in place, the end, a row
//! jumped to.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use iced::{
    Rectangle, Task, Vector,
    advanced::widget::{
        Id, Operation,
        operation::{Outcome, Scrollable},
    },
};

use crate::app::{App, Message, key};

use super::{Event, JUMP_LIT, TIMELINE};

/// How long a move of the list asked for may go unanswered before it's
/// taken as lost (its window closed, or no list to move): the list's own
/// reports are believed again.
const MOVE_LOST: Duration = Duration::from_secs(1);

/// A move of the list asked for: by this far from the end (further up for
/// more), or to this far from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    By(f32),
    To(f32),
}

/// The moves asked of the list that it hasn't answered yet, and where it
/// was as it answered the last. Moves run later than they're asked for
/// (the runtime carries them), and the list's reports come in between:
/// one made before a move ran says where the list was, not where it is
/// going. Taken as the truth, it moved the view's bookkeeping back by
/// what the moves in flight had moved it, and the next move was worked
/// out from there and went twice as far.
#[derive(Debug, Default)]
pub struct Moves {
    confirmed: f32,
    asked: VecDeque<(Move, Instant)>,
}

impl Moves {
    /// Whether moves are in flight, those taken as lost forgotten.
    pub fn flying(&mut self) -> bool {
        let now = Instant::now();
        while self
            .asked
            .front()
            .is_some_and(|(_, at)| now.duration_since(*at) > MOVE_LOST)
        {
            self.asked.pop_front();
        }
        !self.asked.is_empty()
    }

    /// Where the list will be from its end once the moves in flight ran.
    fn expected(&self) -> f32 {
        self.asked
            .iter()
            .fold(self.confirmed, |from_end, (mv, _)| match *mv {
                Move::By(by) => (from_end + by).max(0.0),
                Move::To(to) => to.max(0.0),
            })
    }

    /// No move is in flight: the room changed, or a window began.
    pub fn clear(&mut self) {
        self.asked.clear();
    }
}

/// Moves the list, which answers with how far from its end it is once it
/// has: a move by (positive further up) or to, as `Move` says.
struct Shift {
    mv: Move,
    found: Option<f32>,
}

impl Operation<f32> for Shift {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<f32>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        translation: Vector,
        state: &mut dyn Scrollable,
    ) {
        if id != Some(&Id::new(TIMELINE)) || self.found.is_some() {
            return;
        }
        // The list's offset counts up from its end; its translation is the
        // distance of the view's top from the content's.
        let room = (content.height - bounds.height).max(0.0);
        let now = (room - translation.y).clamp(0.0, room);
        let (to, next) = match self.mv {
            Move::By(by) => (None, (now + by).clamp(0.0, room)),
            Move::To(to) => (Some(to), to.clamp(0.0, room)),
        };
        match to {
            Some(to) => state.scroll_to(iced::widget::scrollable::AbsoluteOffset {
                x: None,
                y: Some(to),
            }),
            None => state.scroll_by(
                iced::widget::scrollable::AbsoluteOffset {
                    x: 0.0,
                    y: next - now,
                },
                bounds,
                content,
            ),
        }
        self.found = Some(next);
    }

    fn finish(&self) -> Outcome<f32> {
        // Without a list to move, not a number: nothing was found.
        Outcome::Some(self.found.unwrap_or(f32::NAN))
    }
}

/// Asks the list to move, noting the move as in flight until it answers
/// ([`moved`]), and the view's bookkeeping as it will be once it has.
fn shift(app: &mut App, mv: Move) -> Task<Message> {
    if !app.timeline.moves.flying() {
        app.timeline.moves.confirmed = app.timeline.from_end;
    }
    app.timeline.moves.asked.push_back((mv, Instant::now()));
    app.timeline.from_end = app.timeline.moves.expected();
    iced::advanced::widget::operate(Shift { mv, found: None })
        .map(|from_end| Message::Timeline(Event::Moved(from_end)))
}

/// The list ran the oldest move in flight and is `from_end` from its end
/// (not a number when it had no list to move). With no move left in flight
/// that is where it is, wheel and all: its reports are believed again.
pub fn moved(app: &mut App, from_end: f32) {
    let moves = &mut app.timeline.moves;
    moves.asked.pop_front();
    if from_end.is_finite() {
        moves.confirmed = from_end;
    }
    if moves.asked.is_empty() {
        app.timeline.from_end = moves.confirmed;
        app.timeline.at_end = app.timeline.from_end <= super::TAIL;
    } else {
        app.timeline.from_end = moves.expected();
    }
}

/// Heights the timeline's rows found at their last layout, which the
/// layout already made room for (`Rows::measured`): the rows keep them.
/// Taken in before each message, so the view built next places rows
/// where they were drawn.
pub fn take_found(app: &mut App) {
    let found = std::mem::take(&mut *app.timeline.found.borrow_mut());
    if found.is_empty() {
        return;
    }
    let (first, last) = app.timeline.in_view(crate::sync::MARGIN);
    let mut changed = false;
    for (row, height) in found {
        if let Some(index) =
            (first..last).find(|&index| key(&app.timeline.messages[index].item) == row)
            && (app.timeline.heights[index] - height).abs() > 0.5
        {
            app.timeline.heights[index] = height;
            changed = true;
        }
    }
    if changed {
        app.place_rows();
    }
}

/// The rows built in and below the view of someone reading earlier
/// ones report the heights they took: the rows keep them, and the view
/// stays on what's read ([`timeline::scroll::keep_reading`]).
pub fn measured(app: &mut App, heights: Vec<(u64, f32)>) -> Task<Message> {
    let (first, last) = app.timeline.in_view(crate::sync::MARGIN);
    let reading = reading_at(app);
    let mut changed = false;
    for (row, height) in heights {
        let Some(index) =
            (first..last).find(|&index| key(&app.timeline.messages[index].item) == row)
        else {
            continue;
        };
        if (app.timeline.heights[index] - height).abs() <= 0.5 {
            continue;
        }
        app.timeline.heights[index] = height;
        changed = true;
    }
    if !changed {
        return Task::none();
    }
    app.place_rows();
    Task::batch([keep_reading(app, reading), app.report()])
}

/// What someone reads while the view is not at the end: the row at the
/// view's top, how far into it the view starts, and how far that place is
/// from the end of what's laid out (none when it isn't known).
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub item: String,
    pub into: f32,
    pub to_end: Option<f32>,
}

/// While someone reads earlier messages, the row at the view's top and
/// how far into it the view starts; at the end, none (the scrollable,
/// anchored to the bottom, follows the end).
pub fn reading(app: &App) -> Option<(String, f32)> {
    reading_at(app).map(|reading| (reading.item, reading.into))
}

/// [`reading`], with how far that place is from the end now, which what
/// keeps it in place ([`keep_reading`]) measures its move from.
pub fn reading_at(app: &App) -> Option<Reading> {
    if app.timeline.at_end || app.timeline.messages.is_empty() {
        return None;
    }
    let top = app.timeline.view_top();
    let index = app.timeline.tops[1..]
        .partition_point(|end| *end <= top)
        .min(app.timeline.messages.len() - 1);
    Some(Reading {
        item: app.timeline.messages[index].item.clone(),
        into: top - app.timeline.tops[index],
        to_end: Some(app.timeline.total_height() - top),
    })
}

/// Puts the row [`timeline::scroll::reading`] found back where it was in the view,
/// whatever came, went or changed height above or below it, as Discord
/// keeps what's read in place. The scrollable is moved by the difference
/// rather than to a place, so moves asked for before it reported where
/// it is add up.
pub fn keep_reading(app: &mut App, reading: Option<Reading>) -> Task<Message> {
    let Some(Reading { item, into, to_end }) = reading else {
        return Task::none();
    };
    let Some(index) = app
        .timeline
        .messages
        .iter()
        .position(|message| message.item == item)
    else {
        return Task::none();
    };
    let top = app.timeline.tops[index] + into;
    // The place's distance from the end now against what it was: the move
    // that keeps it where it was in the view, whatever the view's own
    // bookkeeping is as it's worked out, which moves in flight and reports
    // made before them put out of step. Without the old distance (a window
    // opened again), from where the bookkeeping has the view.
    let by = match to_end {
        Some(before) => (app.timeline.total_height() - top) - before,
        None => {
            (app.timeline.total_height() - app.timeline.height - top).max(0.0)
                - app.timeline.from_end
        }
    };
    if by.abs() <= 0.5 {
        return Task::none();
    }
    shift(app, Move::By(by))
}

/// Goes to the newest message.
pub fn go_to_end(app: &mut App) -> Task<Message> {
    let task = shift(app, Move::To(0.0));
    app.timeline.at_end = true;
    task
}

/// Page Up or Down: the list moved by [`crate::paging::PAGE`] of its
/// height; moved down to its end, it follows the newest again.
pub fn page(app: &mut App, up: bool) -> Task<Message> {
    let by = crate::paging::PAGE * app.timeline.height;
    let task = shift(app, Move::By(if up { by } else { -by }));
    app.timeline.at_end = app.timeline.from_end <= super::TAIL;
    task
}

/// Brings row `index` into view: its top at the view's top, or a third
/// of the way down.
pub fn scroll_to_row(app: &mut App, index: usize, third: bool) -> Task<Message> {
    let lead = if third {
        app.timeline.height / 3.0
    } else {
        0.0
    };
    let top = app.timeline.tops[index] - lead;
    let from_end = (app.timeline.total_height() - app.timeline.height - top).max(0.0);
    move_to(app, from_end)
}

/// Moves the list to `from_end` from its end. Every move asked of the list
/// goes through [`shift`], so an answer to an earlier one can't put the
/// view's bookkeeping back where it was before this one.
pub fn move_to(app: &mut App, from_end: f32) -> Task<Message> {
    let task = shift(app, Move::To(from_end));
    app.timeline.at_end = from_end <= super::TAIL;
    task
}

/// Where the core asked the timeline to go, once it has the message:
/// a jump (tinted a moment) or the first unread message.
pub fn follow_jumps(app: &mut App) -> Task<Message> {
    let state = app.client.state();
    let jump = state.jump.clone();
    let unread_jump = state.unread_jump;
    let mut tasks = Vec::new();
    if jump != app.timeline.jumped
        && let Some((item, _)) = &jump
        && let Some(index) = app
            .timeline
            .messages
            .iter()
            .position(|message| &message.item == item)
    {
        app.timeline.jumped.clone_from(&jump);
        app.timeline.jump_lit = Some(item.clone());
        tasks.push(scroll_to_row(app, index, true));
        tasks.push(crate::after(
            JUMP_LIT,
            Message::Timeline(Event::JumpFaded(item.clone())),
        ));
    }
    if unread_jump != app.timeline.unread_jumped
        && let Some(index) = app.timeline.unread_index(app.client.state())
    {
        app.timeline.unread_jumped = unread_jump;
        tasks.push(scroll_to_row(app, index, false));
    }
    Task::batch(tasks)
}
