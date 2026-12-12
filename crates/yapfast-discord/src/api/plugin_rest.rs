//! The REST calls plugins' curated actions need that Yapfast's own interface
//! doesn't make, each as Discord's client sends it. Round 14b.

use super::*;

impl Api {
    /// Hides a message's embeds for everyone, or shows them again: the
    /// message's flags with `SUPPRESS_EMBEDS` (4) set or cleared, the rest
    /// kept, as the X on an embed does.
    pub async fn set_embed_suppression(
        &self,
        channel: &str,
        message: &str,
        suppress: bool,
    ) -> Result<()> {
        const SUPPRESS_EMBEDS: u64 = 1 << 2;
        let flags = self
            .message(channel, message)
            .await?
            .and_then(|message| message["flags"].as_u64())
            .unwrap_or_default();
        let flags = if suppress {
            flags | SUPPRESS_EMBEDS
        } else {
            flags & !SUPPRESS_EMBEDS
        };
        let path = format!("/channels/{channel}/messages/{message}");
        self.json(with_json(
            self.request(Method::PATCH, &path),
            &json!({ "flags": flags }),
        ))
        .await
        .map(|_| ())
    }

    /// Who reacted to a message with `emoji`, as its reaction list shows
    /// them: a page of up to 100 users `after` one, normal reactions or
    /// `burst` (super) ones.
    pub async fn reaction_users(
        &self,
        channel: &str,
        message: &str,
        emoji: &str,
        burst: bool,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Value>> {
        let mut path = format!(
            "/channels/{channel}/messages/{message}/reactions/{}?limit={limit}&type={}",
            encode(emoji),
            u8::from(burst)
        );
        if let Some(after) = after {
            let _ = write!(path, "&after={after}");
        }
        match self.json(self.request(Method::GET, &path)).await? {
            Value::Array(users) => Ok(users),
            _ => bail!("could not understand Discord's answer"),
        }
    }

    /// The account's friend invites, as the Add Friend page lists them.
    pub async fn friend_invites(&self) -> Result<Value> {
        self.json(self.request(Method::GET, "/users/@me/invites"))
            .await
    }

    /// A new friend invite, as the Add Friend page makes one.
    pub async fn create_friend_invite(&self) -> Result<Value> {
        self.json(with_json(
            self.request(Method::POST, "/users/@me/invites"),
            &json!({}),
        ))
        .await
    }

    /// Revokes every friend invite the account made.
    pub async fn revoke_friend_invites(&self) -> Result<Value> {
        self.json(self.request(Method::DELETE, "/users/@me/invites"))
            .await
    }

    /// An invite to a channel, as Invite People makes one; its code.
    pub async fn plugin_invite(
        &self,
        channel: &str,
        max_age: u32,
        max_uses: u32,
        temporary: bool,
    ) -> Result<String> {
        let path = format!("/channels/{channel}/invites");
        let body = json!({ "max_age": max_age, "max_uses": max_uses, "temporary": temporary });
        self.invite(with_json(self.request(Method::POST, &path), &body))
            .await
    }

    /// Pauses a server's invites for good, or lets them in again: its
    /// features with `INVITES_DISABLED` added or taken out, the rest kept.
    pub async fn set_invites_disabled(&self, guild: &str, disabled: bool) -> Result<()> {
        let held = self.guild(guild).await?;
        let mut features: Vec<String> = held["features"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|feature| *feature != "INVITES_DISABLED")
            .map(str::to_owned)
            .collect();
        if disabled {
            features.push("INVITES_DISABLED".to_owned());
        }
        self.modify_guild(guild, &json!({ "features": features }))
            .await
            .map(|_| ())
    }

    /// The embeds Discord makes for links, as its client asks before it
    /// sends them: `POST /unfurl-embed-urls`.
    pub async fn unfurl(&self, urls: &[String]) -> Result<Vec<Value>> {
        let answer = self
            .json(with_json(
                self.request(Method::POST, "/unfurl-embed-urls"),
                &json!({ "urls": urls }),
            ))
            .await?;
        match answer.get("embeds") {
            Some(Value::Array(embeds)) => Ok(embeds.clone()),
            _ => bail!("could not understand Discord's answer"),
        }
    }
}
