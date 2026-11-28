//! Sending a file: picking the way the instance allows, and getting to a
//! finished upload that leaves nothing behind when it is cancelled.

use std::time::Duration;

use crate::error::Error;
use crate::instance::Limits;

/// How an instance takes a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Straight to the API endpoint.
    Direct,
    /// Through the instance's upload relay.
    Relay,
    /// In parts, each its own request, and then a finish.
    Multipart,
}

/// What one upload will do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// How it is sent.
    pub method: Method,
    /// The file's size.
    pub size: u64,
    /// How much goes in each part, for a multipart upload.
    pub part_size: u64,
    /// How many parts that makes.
    pub parts: u32,
    /// What is being uploaded, for the request.
    pub filename: String,
    /// Its type.
    pub content_type: String,
}

impl Plan {
    /// The largest a file may be on this instance, and how it will go.
    ///
    /// Refused here, before a byte is read, so an oversized file costs the
    /// person nothing but the dialog they already had open.
    pub fn choose(
        limits: &Limits,
        relay: bool,
        shields: bool,
        filename: &str,
        size: u64,
        content_type: &str,
    ) -> Result<Self, Error> {
        if size == 0 {
            return Err(Error::validation("an empty file cannot be uploaded"));
        }
        if size > limits.upload_bytes {
            return Err(Error::capability(format!(
                "this file is {size} bytes; this instance takes up to {}",
                limits.upload_bytes
            )));
        }
        let safe = filename
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(filename)
            .trim_matches('.');
        if safe.is_empty() {
            return Err(Error::validation("the file has no name"));
        }
        // A relay is used when the instance has one and the file is big enough
        // that the instance's own body would be in the way.
        let method = if shields && relay && size > limits.attachment_bytes {
            Method::Relay
        } else if size > limits.attachment_bytes {
            Method::Multipart
        } else {
            Method::Direct
        };
        let part_size = if method == Method::Multipart {
            limits.attachment_bytes.max(1)
        } else {
            size
        };
        let parts = if method == Method::Multipart {
            u32::try_from(size.div_ceil(part_size)).unwrap_or(u32::MAX)
        } else {
            1
        };
        Ok(Self {
            method,
            size,
            part_size,
            parts,
            filename: safe.to_owned(),
            content_type: content_type.to_owned(),
        })
    }

    /// Where each part starts and how long it is.
    #[must_use]
    pub fn parts(&self) -> Vec<(u64, u64)> {
        (0..self.parts)
            .map(|index| {
                let start = u64::from(index) * self.part_size;
                let length = (self.size - start).min(self.part_size);
                (start, length)
            })
            .collect()
    }
}

/// Where an upload has got to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Deciding how it will go.
    Planning,
    /// Sending.
    Sending {
        /// How much has been accepted.
        sent: u64,
    },
    /// Waiting for the instance to confirm the file.
    Finishing,
    /// Done, with the attachment's id.
    Done(String),
    /// Stopped, and what was sent is forgotten.
    Cancelled,
    /// Failed, with the reason to show.
    Failed(String),
}

impl State {
    /// Whether nothing more will happen.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        matches!(self, Self::Done(_) | Self::Cancelled | Self::Failed(_))
    }

    /// How much of `plan` has been sent, as a fraction of the whole.
    #[must_use]
    pub fn progress(&self, plan: &Plan) -> f32 {
        match self {
            Self::Sending { sent } if plan.size > 0 => {
                (u64::min(*sent, plan.size) as f32 / plan.size as f32).clamp(0.0, 1.0)
            }
            Self::Done(_) => 1.0,
            _ => 0.0,
        }
    }
}

/// One upload, as it moves through its states.
#[derive(Debug)]
pub struct Upload {
    /// How it was planned.
    pub plan: Plan,
    state: State,
}

impl Upload {
    /// Starts sending `plan`.
    #[must_use]
    pub fn start(plan: Plan) -> Self {
        Self {
            plan,
            state: State::Sending { sent: 0 },
        }
    }

    /// Where it is.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// How much of the file has been sent, from 0 to 1.
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.state.progress(&self.plan)
    }

    /// Reports that `bytes` more were accepted, refusing to go past the end.
    pub fn sent(&mut self, bytes: u64) -> Result<(), Error> {
        let State::Sending { sent } = &mut self.state else {
            return Err(Error::validation("this upload is not sending"));
        };
        *sent = sent.saturating_add(bytes).min(self.plan.size);
        if *sent == self.plan.size {
            self.state = State::Finishing;
        }
        Ok(())
    }

    /// The instance confirmed the file.
    pub fn done(&mut self, id: impl Into<String>) {
        self.state = State::Done(id.into());
    }

    /// Stops it, whatever was sent forgotten. Nothing is left on disk.
    pub fn cancel(&mut self) {
        self.state = State::Cancelled;
    }

    /// Fails it, with the reason to show.
    pub fn failed(&mut self, reason: impl Into<String>) {
        self.state = State::Failed(reason.into());
    }
}

/// How long an upload may stall before it gives up.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(60);

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits {
            upload_bytes: 1_000,
            attachment_bytes: 400,
            ..Limits::default()
        }
    }

    #[test]
    fn a_small_file_goes_straight_to_the_api() {
        let plan = Plan::choose(&limits(), true, true, "a.png", 399, "image/png").unwrap();
        assert_eq!(plan.method, Method::Direct);
        assert_eq!(plan.parts, 1);
        assert_eq!(plan.parts(), vec![(0, 399)]);
    }

    #[test]
    fn a_file_within_the_whole_limit_but_over_one_body_goes_in_parts() {
        let plan = Plan::choose(
            &limits(),
            false,
            true,
            "a.bin",
            900,
            "application/octet-stream",
        )
        .unwrap();
        assert_eq!(plan.method, Method::Multipart);
        assert_eq!(plan.part_size, 400);
        assert_eq!(plan.parts, 3);
        assert_eq!(plan.parts(), vec![(0, 400), (400, 400), (800, 100)]);
    }

    #[test]
    fn a_relay_is_used_when_the_instance_has_one() {
        let plan = Plan::choose(
            &limits(),
            true,
            true,
            "a.bin",
            900,
            "application/octet-stream",
        )
        .unwrap();
        assert_eq!(plan.method, Method::Relay);
        // Without the relay, the same file goes in parts.
        let plain = Plan::choose(
            &limits(),
            false,
            true,
            "a.bin",
            900,
            "application/octet-stream",
        )
        .unwrap();
        assert_eq!(plain.method, Method::Multipart);
    }

    #[test]
    fn an_oversized_or_empty_file_is_refused_before_anything_is_read() {
        let too_big = Plan::choose(
            &limits(),
            true,
            true,
            "a.bin",
            1_001,
            "application/octet-stream",
        )
        .expect_err("over the limit");
        assert!(
            too_big
                .to_string()
                .contains("this instance takes up to 1000")
        );
        assert!(Plan::choose(&limits(), true, true, "a.bin", 0, "x").is_err());
        assert!(Plan::choose(&limits(), true, true, "", 10, "x").is_err());
        assert!(Plan::choose(&limits(), true, true, "../", 10, "x").is_err());
        // A file exactly at the limit is allowed.
        assert!(Plan::choose(&limits(), true, true, "a.bin", 1_000, "x").is_ok());
    }

    #[test]
    fn a_filename_is_reduced_to_one_segment() {
        let plan =
            Plan::choose(&limits(), true, true, "../../etc/passwd", 10, "text/plain").unwrap();
        assert_eq!(plan.filename, "passwd");
        let windows =
            Plan::choose(&limits(), true, true, "C:\\Users\\a.png", 10, "image/png").unwrap();
        assert_eq!(windows.filename, "a.png");
    }

    #[test]
    fn an_upload_walks_its_states_and_reports_progress() {
        let plan = Plan::choose(&limits(), true, true, "a.bin", 100, "x").unwrap();
        let mut upload = Upload::start(plan);
        assert_eq!(upload.state(), &State::Sending { sent: 0 });
        upload.sent(25).unwrap();
        assert_eq!(upload.progress(), 0.25);
        assert_eq!(upload.state(), &State::Sending { sent: 25 });
        upload.sent(75).unwrap();
        assert_eq!(upload.state(), &State::Finishing);
        upload.done("9");
        assert_eq!(upload.state(), &State::Done("9".to_owned()));
        assert!(upload.state().is_finished());
        assert_eq!(upload.progress(), 1.0);
        // A finished upload cannot be sent into again.
        assert!(upload.sent(1).is_err());
    }

    #[test]
    fn a_cancelled_upload_is_finished_and_says_nothing_was_kept() {
        let plan = Plan::choose(&limits(), true, true, "a.bin", 100, "x").unwrap();
        let mut upload = Upload::start(plan);
        upload.sent(50).unwrap();
        upload.cancel();
        assert_eq!(upload.state(), &State::Cancelled);
        assert!(upload.state().is_finished());
        assert_eq!(upload.progress(), 0.0);
        assert!(upload.sent(1).is_err());
    }

    #[test]
    fn sending_more_than_was_planned_stops_at_the_end() {
        let plan = Plan::choose(&limits(), true, true, "a.bin", 10, "x").unwrap();
        let mut upload = Upload::start(plan);
        upload.sent(50).unwrap();
        assert_eq!(upload.state(), &State::Finishing);
        upload.failed("the instance refused the last part");
        assert!(matches!(upload.state(), State::Failed(_)));
    }
}
