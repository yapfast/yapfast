//! Round 14b's calls Discord answers for a plugin, each on the plugin's own
//! task as `plugin_asks.rs`'s are.

use super::plugin_asks::{failed, listed};
use crate::plugins::bridge::more_calls::MoreCall;
use yapfast_discord::service::Discord;
use yapfast_plugin_api::call::HostReturn;
use yapfast_plugin_api::event::EmbedView;

/// Carries out one call and gives its answer.
pub(super) async fn run(discord: &Discord, call: MoreCall) -> HostReturn {
    match call {
        MoreCall::SuppressEmbeds {
            room,
            message,
            suppress,
        } => {
            let Some((_, channel)) = crate::discord::parse_room(&room) else {
                return not_discord(&room);
            };
            let id = message.strip_prefix("d:").unwrap_or(&message);
            match discord.suppress_embeds(channel, id, suppress).await {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::Pin {
            room,
            message,
            pinned,
        } => {
            let Some((_, channel)) = crate::discord::parse_room(&room) else {
                return not_discord(&room);
            };
            let id = message.strip_prefix("d:").unwrap_or(&message);
            match discord.pin(channel, id, pinned).await {
                Ok(()) => HostReturn::Ok(serde_json::Value::Bool(true)),
                Err(error) => failed(&error),
            }
        }
        MoreCall::Unfurl { urls } => match discord.unfurl(&urls).await {
            Ok(embeds) => {
                let views: Vec<EmbedView> = embeds.iter().map(embed_view).collect();
                // Each link with the embeds Discord made for it, in the order
                // asked.
                let answer: Vec<serde_json::Value> = urls
                    .iter()
                    .map(|url| {
                        let made: Vec<&EmbedView> =
                            views.iter().filter(|view| view.url == *url).collect();
                        serde_json::json!({ "url": url, "embeds": made })
                    })
                    .collect();
                let unmatched: Vec<&EmbedView> = views
                    .iter()
                    .filter(|view| !urls.contains(&view.url))
                    .collect();
                listed(serde_json::json!({ "links": answer, "other": unmatched }))
            }
            Err(error) => failed(&error),
        },
        // The application answers these itself, at once.
        MoreCall::SetPersonVolume { .. } | MoreCall::PersonVolume { .. } => HostReturn::Error {
            message: "this call is the application's, answered at once".to_owned(),
        },
    }
}

fn not_discord(room: &str) -> HostReturn {
    HostReturn::Error {
        message: format!("{room} isn't a Discord conversation"),
    }
}

/// An embed as Discord's JSON writes it, as a plugin reads one.
pub(crate) fn embed_view(embed: &serde_json::Value) -> EmbedView {
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_default().to_owned();
    let url = |value: &serde_json::Value| value["url"].as_str().map(str::to_owned);
    EmbedView {
        kind: text(&embed["type"]),
        url: text(&embed["url"]),
        title: text(&embed["title"]),
        description: text(&embed["description"]),
        provider: text(&embed["provider"]["name"]),
        author: text(&embed["author"]["name"]),
        footer: text(&embed["footer"]["text"]),
        colour: embed["color"].as_u64().map(|colour| colour as u32),
        video: embed["video"].is_object(),
        image: url(&embed["image"]),
        thumbnail: url(&embed["thumbnail"]),
    }
}

/// The session's asks about the activities it publishes, waiting for the
/// application's answer, by id.
static WAITING: std::sync::LazyLock<
    std::sync::Mutex<
        std::collections::BTreeMap<u64, tokio::sync::oneshot::Sender<Option<serde_json::Value>>>,
    >,
> = std::sync::LazyLock::new(Default::default);
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// What the session asks before it publishes: the application, which runs
/// the plugins' `activity_pre_publish` chain.
struct PluginPresence {
    events: tokio::sync::mpsc::UnboundedSender<crate::chat::Event>,
}

impl yapfast_discord::presence_filter::PresenceFilter for PluginPresence {
    fn filter(
        &self,
        activities: serde_json::Value,
    ) -> futures_util::future::BoxFuture<'static, Option<serde_json::Value>> {
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (answer, answered) = tokio::sync::oneshot::channel();
        {
            let mut waiting = WAITING
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // An ask the session stopped waiting for goes with the next.
            while waiting.len() >= 16 {
                waiting.pop_first();
            }
            waiting.insert(id, answer);
        }
        let _ = self
            .events
            .send(crate::chat::Event::PluginPresence { id, activities });
        Box::pin(async move { answered.await.ok().flatten() })
    }
}

/// Installs the filter on the session as it connects.
pub(super) fn filter_presence(
    discord: &Discord,
    connected: bool,
    events: &tokio::sync::mpsc::UnboundedSender<crate::chat::Event>,
) {
    if !connected {
        return;
    }
    discord.set_presence_filter(Some(std::sync::Arc::new(PluginPresence {
        events: events.clone(),
    })));
}

/// The application's answer about the activities asked under `id`.
pub(super) fn presence_answered(id: u64, activities: Option<serde_json::Value>) {
    let waiting = WAITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&id);
    if let Some(waiting) = waiting {
        let _ = waiting.send(activities);
    }
}
