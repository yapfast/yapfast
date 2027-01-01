//! What the person let an app do: its access token, as Discord says of it.

use std::{
    collections::HashSet,
    time::{Duration, Instant, SystemTime},
};

use serde_json::{Value, json};

use super::{
    control::{Refusal, code, refused},
    shapes,
};
use crate::{
    event::Event,
    rpc_client::{Host, Told},
};

pub(super) struct Grant {
    pub token: String,
    pub scopes: Vec<String>,
    /// The gateway session it was checked in, as it was before Discord was
    /// asked. Discord doesn't repeat, in a later one, that a token was taken
    /// back.
    pub epoch: u64,
    /// Discord named the user, so the token is this account's.
    named: bool,
    expires: SystemTime,
}

impl Grant {
    /// Asks Discord what `token` lets the application `client` do, for the
    /// person Yapfast is signed in as; also Discord's answer. Only
    /// [`code::TOKEN`] says that the token is no good. A token that doesn't
    /// name its user is taken only with the scopes the person `approved` on
    /// this connection.
    pub async fn check(
        host: &Host,
        client: &str,
        token: String,
        approved: &[String],
    ) -> Result<(Self, Value), Refusal> {
        if host.snapshots.borrow().user_id.is_none() {
            return refused(code::UNAVAILABLE, "Discord isn't connected");
        }
        // A header can't carry anything else.
        if !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return refused(code::TOKEN, "Invalid access token");
        }
        {
            let mut checks = host.token_checks.lock().unwrap();
            let now = Instant::now();
            if checks.full(now).is_some() {
                return refused(code::RATE_LIMITED, "Too many tokens were checked lately");
            }
            checks.push(now);
        }
        Self::check_again(host, client, token, approved).await
    }

    /// The same for a token taken before. It isn't counted with the tokens
    /// checked lately, which any program can fill with wrong ones.
    pub async fn check_again(
        host: &Host,
        client: &str,
        token: String,
        approved: &[String],
    ) -> Result<(Self, Value), Refusal> {
        let snapshot = host.snapshots.borrow().clone();
        let Some(me) = snapshot.user_id.as_deref() else {
            return refused(code::UNAVAILABLE, "Discord isn't connected");
        };
        let unknown = || refused(code::UNAVAILABLE, "Discord didn't say whose token it is");
        let mut data = match host.api.authorization(&token).await {
            Ok(Some(data)) => data,
            Ok(None) => return refused(code::TOKEN, "Invalid access token"),
            Err(_) => return unknown(),
        };
        if data["application"]["id"] != client {
            return refused(code::TOKEN, "The token is another application's");
        }
        let Some(expires) = data["expires"]
            .as_str()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        else {
            return unknown();
        };
        let mut scopes = texts(&data["scopes"]);
        let named = data["user"]["id"].is_string();
        match data["user"]["id"].as_str() {
            Some(user) if user == me => {}
            Some(_) => return refused(code::TOKEN, "The token is another account's"),
            // Discord names the user only with the `identify` scope. Without
            // it the token may be anyone's, so it does no more than this
            // account let the application do, and only what the person
            // approved for this program.
            None if approved.is_empty() => {
                return refused(
                    code::TOKEN,
                    "The token doesn't say whose it is: ask for the identify scope, \
                     or AUTHORIZE on this connection first",
                );
            }
            None => {
                let Ok(authorized) = host.api.oauth_tokens().await else {
                    return unknown();
                };
                let allowed: HashSet<String> = authorized
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|one| one["application"]["id"] == client)
                    .flat_map(|one| texts(&one["scopes"]))
                    .collect();
                scopes.retain(|scope| allowed.contains(scope) && approved.contains(scope));
                if scopes.is_empty() {
                    return refused(code::TOKEN, "This account didn't authorize the token");
                }
                data["scopes"] = json!(scopes);
                data["user"] = shapes::own_user(&snapshot);
            }
        }
        data["access_token"] = json!(token);
        let grant = Self {
            token,
            scopes,
            epoch: snapshot.gateway_epoch,
            named,
            expires: expires.into(),
        };
        Ok((grant, data))
    }

    /// Whether the person took the token back.
    pub fn revoked_by(&self, told: &Told) -> bool {
        told.event == Event::OAuth2TokenRevoke && told.data["access_token"] == self.token.as_str()
    }

    /// Whether the person deauthorized the application `client`, every
    /// token of it with it.
    pub fn deleted_by(told: &Told, client: &str) -> bool {
        told.event == Event::OAuth2TokenDelete && told.data["application_id"] == client
    }

    /// Whether the person may have taken the token of the application
    /// `client` back: one that doesn't name its user may be another
    /// account's, and Discord then names this account's token, and may not
    /// name the application.
    pub fn maybe_revoked_by(&self, told: &Told, client: &str) -> bool {
        !self.named
            && told.event == Event::OAuth2TokenRevoke
            && told.data["application_id"]
                .as_str()
                .is_none_or(|application| application == client)
    }

    /// How long the token lasts yet.
    pub fn left(&self) -> Duration {
        self.expires
            .duration_since(SystemTime::now())
            .unwrap_or_default()
    }
}

fn texts(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}
