//! Plugins' curated actions that go straight to Discord's REST, through the
//! session's own client. Round 14b.

use super::*;

impl Discord {
    /// Has the session ask `filter` about the activities it publishes, or
    /// stop asking: the plugins' `activity_pre_publish` chain.
    pub fn set_presence_filter(&self, filter: Option<crate::presence_filter::Filter>) {
        let _ = self.requests.send(Request::PresenceFilter(filter));
    }

    /// See [`Api::suppress_embeds`](crate::api::Api::suppress_embeds).
    pub async fn suppress_embeds(
        &self,
        channel: &str,
        message: &str,
        suppress: bool,
    ) -> Result<()> {
        self.api.suppress_embeds(channel, message, suppress).await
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

    /// See [`Api::unfurl`](crate::api::Api::unfurl).
    pub async fn unfurl(&self, urls: &[String]) -> Result<Vec<Value>> {
        self.api.unfurl(urls).await
    }
}
