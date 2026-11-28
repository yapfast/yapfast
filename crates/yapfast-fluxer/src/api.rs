//! The Fluxer REST operations Yapfast uses, typed.
//!
//! Two layers, one source of truth. [`catalog`] is every operation Fluxer
//! documents — the method, the base, the template, the credential class and how
//! far Yapfast exposes it — and it is checked against `PLAN.md`'s appendix in
//! both directions by `tests/coverage.rs`. The enums here name the ones an area
//! of the window uses, so calling code says `MessageRoute::Send` rather than
//! spelling a path.

pub mod catalog;
pub mod channels;
pub mod discovery;
pub mod expressions;
pub mod gifs;
pub mod guilds;
pub mod messages;
pub mod threads;
pub mod users;

pub use catalog::{Base, Exposure, Operation, all as operations, find};
pub use channels::ChannelRoute;
pub use discovery::DiscoveryRoute;
pub use expressions::ExpressionRoute;
pub use gifs::GifRoute;
pub use guilds::GuildRoute;
pub use messages::MessageRoute;
pub use threads::ThreadRoute;
pub use users::UserRoute;

/// A permission a route needs, as Fluxer names it.
pub type Permission = &'static str;

/// How an operation's results page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Pagination {
    /// All at once.
    #[default]
    None,
    /// Before, after or around a message, as the message list pages.
    Messages,
    /// After a cursor the instance returns.
    Cursor,
    /// By limit and offset.
    Offset,
}

/// Every operation the window's areas name, in the catalog's order.
///
/// This is what a caller may reach with a person's session; the rest of the
/// catalog is typed and refused. `tests/coverage.rs` proves the catalog and the
/// appendix are the same set.
#[must_use]
pub fn window() -> Vec<&'static Operation> {
    catalog::all()
        .iter()
        .filter(|operation| operation.is_window())
        .collect()
}
