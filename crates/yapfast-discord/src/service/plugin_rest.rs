//! Plugins' curated actions that go straight to Discord's REST, through the
//! session's own client. Round 14b.

use super::*;

impl Discord {
    /// See [`Api::suppress_embeds`](crate::api::Api::suppress_embeds).
    pub async fn suppress_embeds(
        &self,
        channel: &str,
        message: &str,
        suppress: bool,
    ) -> Result<()> {
        self.api.suppress_embeds(channel, message, suppress).await
    }

    /// See [`Api::unfurl`](crate::api::Api::unfurl).
    pub async fn unfurl(&self, urls: &[String]) -> Result<Vec<Value>> {
        self.api.unfurl(urls).await
    }
}
