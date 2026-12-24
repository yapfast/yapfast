//! Acknowledging reads on Discord: reads within a second go together, as
//! one acknowledgement for a single channel or one bulk acknowledgement for
//! several, such as a whole server marked read.

use std::{collections::HashMap, pin::Pin, sync::Arc};

use tokio::time::{Duration, Instant, Sleep};

use crate::api::{ACK_BULK_LIMIT, Api};

/// Reads within this long go to Discord as one acknowledgement per channel.
const ACK_DELAY: Duration = Duration::from_secs(1);

pub(super) struct ReadAcks {
    api: Arc<Api>,
    /// The newest read message per channel, waiting to be acknowledged.
    waiting: HashMap<String, String>,
    at: Pin<Box<Sleep>>,
    // One sender per session. Dropping the session aborts its outstanding ACK.
    sending: tokio::task::JoinSet<()>,
}

impl ReadAcks {
    pub(super) fn new(api: Arc<Api>) -> Self {
        Self {
            api,
            waiting: HashMap::new(),
            sending: tokio::task::JoinSet::new(),
            at: Box::pin(tokio::time::sleep(ACK_DELAY)),
        }
    }

    /// Acknowledges `message` in `channel` with the next batch.
    pub(super) fn read(&mut self, channel: String, message: String) {
        if self.waiting.is_empty() {
            self.at.as_mut().reset(Instant::now() + ACK_DELAY);
        }
        self.waiting.insert(channel, message);
    }

    /// Drops a read of `channel` still waiting, as one marked unread since.
    pub(super) fn forget(&mut self, channel: &str) {
        self.waiting.remove(channel);
    }

    pub(super) fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    // Leave later batches here so Mark Unread can still retract a read
    // while the first request is in flight.
    fn next_batch(&mut self) -> Vec<(String, String)> {
        if self.waiting.len() <= ACK_BULK_LIMIT {
            return self.waiting.drain().collect();
        }
        self.waiting
            .extract_if(|_, _| true)
            .take(ACK_BULK_LIMIT)
            .collect()
    }

    /// Sends the batch once it's due.
    pub(super) async fn send_when_due(&mut self) {
        // join_next is cancel safe. Until both waits finish, newer reads
        // can supersede any queued message and forget can still retract it.
        if let Some(Err(error)) = self.sending.join_next().await {
            tracing::warn!(%error, "Discord read acknowledgement task failed");
        }
        self.at.as_mut().await;
        let reads = self.next_batch();
        let api = self.api.clone();
        self.sending.spawn(async move {
            if let [(channel, message)] = reads.as_slice() {
                if let Err(error) = api.ack(channel, message).await {
                    tracing::debug!(failure = ?crate::api::request_failure(&error), "could not mark a Discord channel read");
                }
            } else if let Err(error) = api.ack_bulk(&reads).await {
                tracing::debug!(failure = ?crate::api::request_failure(&error), channels = reads.len(), "could not mark Discord channels read");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn marking_unread_can_retract_a_read_from_a_later_batch() {
        let mut acks = ReadAcks::new(Arc::new(Api::anonymous().unwrap()));
        for channel in 0..=ACK_BULK_LIMIT {
            acks.read(channel.to_string(), "42".into());
        }
        assert_eq!(acks.next_batch().len(), ACK_BULK_LIMIT);
        let pending = acks.waiting.keys().next().unwrap().clone();
        acks.forget(&pending);
        assert!(!acks.waiting());
    }

    #[tokio::test]
    async fn busy_sender_preserves_pending_reads_and_stops_with_the_session() {
        let mut acks = ReadAcks::new(Arc::new(Api::new(String::new()).unwrap()));
        let (alive, stopped) = tokio::sync::oneshot::channel::<()>();
        acks.sending.spawn(async move {
            let _alive = alive;
            std::future::pending::<()>().await;
        });
        acks.read("1".into(), "2".into());
        acks.at.as_mut().reset(Instant::now());
        assert!(
            tokio::time::timeout(Duration::from_millis(20), acks.send_when_due())
                .await
                .is_err()
        );
        acks.read("1".into(), "3".into());
        assert_eq!(acks.waiting["1"], "3");
        acks.forget("1");
        assert!(!acks.waiting());
        drop(acks);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), stopped)
                .await
                .unwrap()
                .is_err()
        );
    }
}
