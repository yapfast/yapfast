//! Round 14b's asks of the bridge from the application.

use super::*;

impl Bridge {
    /// Hands the plugins subscribed an event the person caused (a pick, a
    /// click), which is each one's gesture as a menu row is.
    pub fn observe_gesture(&mut self, event: EventEnvelope) {
        if self.shared.wanted.load(Ordering::Relaxed) & Subscriptions::bit(event.kind) == 0 {
            return;
        }
        for plugin in self.shared.registry().subscribers(&event) {
            self.shared.gesture(&plugin);
        }
        self.observe(event);
    }
}
