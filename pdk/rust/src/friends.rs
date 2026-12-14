//! The account's friends: requests sent, accepted, ignored or cancelled,
//! friendships ended (`relationships.add`, `relationships.remove`, with a
//! click), and friend invites (`friends.invites`, `friends.invite_create`,
//! `friends.invites_revoke`). All with `relationships.write`, answered later.
//! A plugin marks friends' rows with [`crate::places`] (`Place::Friend`).

use serde_json::json;

use crate::Error;
use crate::Result;
use crate::call::{self, HostReturn, Pending, method};

fn ask(method: &str, payload: serde_json::Value) -> Result<Pending> {
    match call::send(method, payload)? {
        HostReturn::Pending { tag } => Ok(Pending::from_tag(tag)),
        other => call::value(method, other)
            .and_then(|value| Err(Error::msg(format!("`{method}` answered at once: {value}")))),
    }
}

/// A friend request to `person`, or accepting theirs.
pub fn add(person: &str) -> Result<Pending> {
    ask(method::RELATIONSHIPS_ADD, json!({ "person": person }))
}

/// A friend request to whoever has `username`.
pub fn add_by_username(username: &str) -> Result<Pending> {
    ask(method::RELATIONSHIPS_ADD, json!({ "username": username }))
}

/// Ends a friendship, or ignores or cancels a request.
pub fn remove(person: &str) -> Result<Pending> {
    ask(method::RELATIONSHIPS_REMOVE, json!({ "person": person }))
}

/// The account's friend invites, as Discord lists them.
pub fn invites() -> Result<Pending> {
    ask(method::FRIENDS_INVITES, json!({}))
}

/// A new friend invite: answered as Discord's invite, its `code` among it.
pub fn create_invite() -> Result<Pending> {
    ask(method::FRIENDS_INVITE_CREATE, json!({}))
}

/// Revokes every friend invite the account made.
pub fn revoke_invites() -> Result<Pending> {
    ask(method::FRIENDS_INVITES_REVOKE, json!({}))
}
