//! Plugins' curated actions that go straight to Discord's REST, through the
//! session's own client. Round 14b.

use super::*;

impl Discord {
    /// Has the session ask `filter` about the activities it publishes, or
    /// stop asking: the plugins' `activity_pre_publish` chain.
    pub fn set_presence_filter(&self, filter: Option<crate::presence_filter::Filter>) {
        let _ = self.requests.send(Request::PresenceFilter(filter));
    }

    /// See [`Api::set_embed_suppression`](crate::api::Api::set_embed_suppression).
    pub async fn set_embed_suppression(
        &self,
        channel: &str,
        message: &str,
        suppress: bool,
    ) -> Result<()> {
        self.api
            .set_embed_suppression(channel, message, suppress)
            .await
    }

    /// See [`Api::reaction_users`](crate::api::Api::reaction_users).
    pub async fn reaction_users(
        &self,
        channel: &str,
        message: &str,
        emoji: &str,
        burst: bool,
        after: Option<&str>,
        limit: u32,
    ) -> Result<Vec<Value>> {
        self.api
            .reaction_users(channel, message, emoji, burst, after, limit)
            .await
    }

    /// The account's friend invites; a new one; every one revoked.
    pub async fn friend_invites(&self) -> Result<Value> {
        self.api.friend_invites().await
    }

    pub async fn create_friend_invite(&self) -> Result<Value> {
        self.api.create_friend_invite().await
    }

    pub async fn revoke_friend_invites(&self) -> Result<Value> {
        self.api.revoke_friend_invites().await
    }

    /// A server channel made from Discord's body for one.
    pub async fn plugin_create_channel(&self, guild: &str, body: &Value) -> Result<Value> {
        self.api.create_channel(guild, body).await
    }

    pub async fn plugin_delete_channel(&self, channel: &str) -> Result<()> {
        self.api.delete_channel(channel).await
    }

    pub async fn plugin_invite(
        &self,
        channel: &str,
        max_age: u32,
        max_uses: u32,
        temporary: bool,
    ) -> Result<String> {
        self.api
            .plugin_invite(channel, max_age, max_uses, temporary)
            .await
    }

    pub async fn plugin_resolve_invite(&self, code: &str) -> Result<Value> {
        self.api.resolve_invite(code, None).await
    }

    pub async fn set_invites_disabled(&self, guild: &str, disabled: bool) -> Result<()> {
        self.api.set_invites_disabled(guild, disabled).await
    }

    /// See [`Api::unfurl`](crate::api::Api::unfurl).
    pub async fn unfurl(&self, urls: &[String]) -> Result<Vec<Value>> {
        self.api.unfurl(urls).await
    }
}
