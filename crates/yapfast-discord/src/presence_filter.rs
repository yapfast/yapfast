//! A filter the session asks about the activities it is about to publish
//! on the account's presence, so a plugin's `activity_pre_publish` chain can
//! drop or rewrite one (a game it ignores, a song's own name) before anyone
//! sees it. The application installs one with
//! [`Discord::set_presence_filter`](crate::service::Discord::set_presence_filter);
//! without one the session publishes what it built, as before.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::Value;

/// How long the session waits for an answer before publishing the
/// activities as it built them: the chain's own whole budget, and a little.
pub const WAIT: Duration = Duration::from_millis(150);

/// Answers the activities to publish, or `None` to publish them as they are.
pub trait PresenceFilter: Send + Sync {
    fn filter(&self, activities: Value) -> BoxFuture<'static, Option<Value>>;
}

/// The filter, shared between the session and whoever installed it.
pub type Filter = Arc<dyn PresenceFilter>;

/// Runs `presence`'s activities through `filter`, within [`WAIT`]: an answer
/// that isn't a list of objects, or comes late, leaves them as they were.
/// Returns false when that fallback was needed, so history can fail closed.
pub async fn apply(filter: Option<&Filter>, presence: &mut Value) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    let activities = presence["activities"].clone();
    if !activities.is_array() {
        return false;
    }
    match tokio::time::timeout(WAIT, filter.filter(activities)).await {
        Ok(None) => true,
        Ok(Some(answer))
            if answer
                .as_array()
                .is_some_and(|list| list.iter().all(Value::is_object)) =>
        {
            presence["activities"] = answer;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Answers(Option<Value>);

    impl PresenceFilter for Answers {
        fn filter(&self, _: Value) -> BoxFuture<'static, Option<Value>> {
            let answer = self.0.clone();
            Box::pin(async move { answer })
        }
    }

    struct Late;

    impl PresenceFilter for Late {
        fn filter(&self, _: Value) -> BoxFuture<'static, Option<Value>> {
            Box::pin(async {
                tokio::time::sleep(WAIT * 2).await;
                Some(json!([]))
            })
        }
    }

    #[tokio::test]
    async fn a_filter_rewrites_the_activities_unless_it_answers_nonsense_or_late() {
        let built = json!({ "status": "online", "activities": [{ "type": 0, "name": "Game" }] });
        let mut presence = built.clone();
        apply(None, &mut presence).await;
        assert_eq!(presence, built, "no filter, as built");

        let renamed: Filter = Arc::new(Answers(Some(json!([{ "type": 0, "name": "Other" }]))));
        apply(Some(&renamed), &mut presence).await;
        assert_eq!(presence["activities"][0]["name"], "Other");
        assert_eq!(presence["status"], "online");

        let mut presence = built.clone();
        for answer in [Some(json!("not a list")), Some(json!([1])), None] {
            let filter: Filter = Arc::new(Answers(answer));
            apply(Some(&filter), &mut presence).await;
            assert_eq!(presence, built);
        }
        let late: Filter = Arc::new(Late);
        assert!(!apply(Some(&late), &mut presence).await);
        assert_eq!(presence, built, "too late, as built");
    }
}
