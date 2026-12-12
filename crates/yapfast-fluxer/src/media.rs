//! Media: the URLs a message's pictures and files live at, when they expire,
//! and how a download is bounded.
//!
//! Fluxer serves media from the instance's own discovered media endpoint, and
//! signs an external URL so it stops working after a while. Both are handled
//! here: a signed URL is refreshed before it expires, and a download streams to
//! a file with a ceiling on what it may take.

use std::time::{Duration, Instant};

use url::Url;

use crate::error::Error;
use crate::instance::Endpoints;

/// What the window asks for of a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transform {
    /// The width wanted, in pixels.
    pub width: Option<u32>,
    /// The height wanted, in pixels.
    pub height: Option<u32>,
    /// Whether the picture is cropped to those dimensions rather than fitted.
    pub crop: bool,
    /// Whether an animated picture is sent still.
    pub still: bool,
}

impl Transform {
    /// The query parameters that ask for it.
    #[must_use]
    pub fn query(&self) -> Vec<(&'static str, String)> {
        let mut query = Vec::new();
        if let Some(width) = self.width {
            query.push(("width", width.to_string()));
        }
        if let Some(height) = self.height {
            query.push(("height", height.to_string()));
        }
        if self.crop {
            query.push(("fit", "crop".to_owned()));
        }
        if self.still {
            query.push(("animated", "false".to_owned()));
        }
        query
    }

    /// Whether it asks for nothing, so the URL needs no query.
    #[must_use]
    pub const fn is_identity(&self) -> bool {
        self.width.is_none() && self.height.is_none() && !self.crop && !self.still
    }
}

/// Where a piece of media is, and how long the address lasts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaUrl {
    /// The address.
    pub url: Url,
    /// When it stops working, for a signed address.
    pub expires_at: Option<Instant>,
}

impl MediaUrl {
    /// An address that does not expire: one on the instance's own media route.
    #[must_use]
    pub fn permanent(url: Url) -> Self {
        Self {
            url,
            expires_at: None,
        }
    }

    /// A signed address, good until `expires_at`.
    #[must_use]
    pub fn signed(url: Url, expires_at: Instant) -> Self {
        Self {
            url,
            expires_at: Some(expires_at),
        }
    }

    /// Whether the address is too close to expiring to be used.
    ///
    /// `margin` is how long before its expiry a refresh is due, so a download
    /// that starts just in time is not cut off halfway.
    #[must_use]
    pub fn needs_refresh(&self, now: Instant, margin: Duration) -> bool {
        self.expires_at
            .is_some_and(|expires_at| now + margin >= expires_at)
    }
}

/// The address of an attachment, on the instance's media route.
///
/// The path is the attachment's own, so an id cannot become a different route.
pub fn attachment_url(
    endpoints: &Endpoints,
    channel: &str,
    attachment: &str,
    filename: &str,
    transform: Transform,
) -> Result<Url, Error> {
    let path = format!(
        "attachments/{}/{}/{}",
        crate::http::encode_segment(channel),
        crate::http::encode_segment(attachment),
        crate::http::encode_segment(filename)
    );
    let mut url = endpoints.media_url(&path)?;
    if !transform.is_identity() {
        let mut pairs = url.query_pairs_mut();
        for (name, value) in transform.query() {
            pairs.append_pair(name, &value);
        }
    }
    Ok(url)
}

/// The address of a guild's icon, a user's avatar or a guild's emoji.
pub fn asset_url(
    endpoints: &Endpoints,
    kind: &str,
    id: &str,
    hash: &str,
    transform: Transform,
) -> Result<Url, Error> {
    let path = format!(
        "{}/{}/{}",
        crate::http::encode_segment(kind),
        crate::http::encode_segment(id),
        crate::http::encode_segment(hash)
    );
    let mut url = endpoints.static_url(&path)?;
    if !transform.is_identity() {
        let mut pairs = url.query_pairs_mut();
        for (name, value) in transform.query() {
            pairs.append_pair(name, &value);
        }
    }
    Ok(url)
}

/// What a download may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// The largest download accepted, in bytes.
    pub max_bytes: u64,
    /// The largest picture accepted, in pixels on one side.
    pub max_pixels: u32,
    /// How long the whole download may take, in milliseconds.
    pub timeout_ms: u64,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            max_bytes: 100 * 1024 * 1024,
            max_pixels: 16_384,
            timeout_ms: 120_000,
        }
    }
}

/// What the instance said a piece of media is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description {
    /// Its type.
    pub content_type: Option<String>,
    /// Its length.
    pub length: Option<u64>,
    /// What to call it on disk.
    pub filename: Option<String>,
    /// Whether ranges are honoured.
    pub ranges: bool,
}

impl Description {
    /// Reads a response's headers.
    #[must_use]
    pub fn of(headers: &[(String, String)]) -> Self {
        let find = |name: &str| {
            headers
                .iter()
                .find(|(header, _)| header.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.clone())
        };
        Self {
            content_type: find("content-type"),
            length: find("content-length").and_then(|value| value.trim().parse().ok()),
            filename: find("content-disposition").and_then(|value| filename_of(&value)),
            ranges: find("accept-ranges").is_some_and(|value| value.eq_ignore_ascii_case("bytes")),
        }
    }

    /// Refuses media larger than `bounds` allows, before it is read.
    pub fn check(&self, bounds: &Bounds) -> Result<(), Error> {
        if let Some(length) = self.length
            && length > bounds.max_bytes
        {
            return Err(Error::capability(format!(
                "this file is {length} bytes; the limit is {}",
                bounds.max_bytes
            )));
        }
        Ok(())
    }

    /// Whether it is a picture the window may decode.
    #[must_use]
    pub fn is_image(&self) -> bool {
        self.content_type
            .as_deref()
            .is_some_and(|content_type| content_type.starts_with("image/"))
    }
}

/// The filename in a `Content-Disposition`, keeping it to one path segment.
fn filename_of(header: &str) -> Option<String> {
    let name = header
        .split(';')
        .find_map(|part| part.trim().strip_prefix("filename="))
        .map(|name| name.trim_matches('"').to_owned())?;
    // A name from the wire is not a path: only the part after the last
    // separator is kept, and nothing that climbs upwards.
    let name = name.rsplit(['/', '\\']).next().unwrap_or(&name);
    let name = name.trim_matches('.');
    if name.is_empty() {
        None
    } else {
        Some(name.to_owned())
    }
}

/// What a download may leave on disk, and how it is counted.
#[derive(Debug, Default)]
pub struct Meter {
    written: u64,
}

impl Meter {
    /// Counts `bytes` more, refusing to pass the bound.
    pub fn take(&mut self, bytes: usize, bounds: &Bounds) -> Result<(), Error> {
        self.written += bytes as u64;
        if self.written > bounds.max_bytes {
            return Err(Error::capability(format!(
                "this file is larger than the {} byte limit",
                bounds.max_bytes
            )));
        }
        Ok(())
    }

    /// How much has been written.
    #[must_use]
    pub const fn written(&self) -> u64 {
        self.written
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{AddressPolicy, Origin, RawEndpoints};

    fn endpoints() -> Endpoints {
        let origin = Origin::parse("https://fluxer.com", AddressPolicy::default()).unwrap();
        RawEndpoints {
            api_public: Some("https://fluxer.com".to_owned()),
            gateway: Some("wss://fluxer.com/gateway".to_owned()),
            media: Some("https://fluxer.com/media".to_owned()),
            static_cdn: Some("https://fluxer.com/static".to_owned()),
            marketing: Some("https://fluxer.com".to_owned()),
            ..RawEndpoints::default()
        }
        .validate(&origin)
        .unwrap()
    }

    #[test]
    fn an_attachment_url_is_built_on_the_discovered_media_route() {
        let url = attachment_url(
            &endpoints(),
            "2",
            "3",
            "a picture.png",
            Transform::default(),
        )
        .unwrap();
        assert_eq!(
            url.as_str(),
            "https://fluxer.com/media/attachments/2/3/a%20picture.png"
        );

        let sized = attachment_url(
            &endpoints(),
            "2",
            "3",
            "a.png",
            Transform {
                width: Some(64),
                height: Some(64),
                crop: true,
                still: true,
            },
        )
        .unwrap();
        assert_eq!(
            sized.as_str(),
            "https://fluxer.com/media/attachments/2/3/a.png?width=64&height=64&fit=crop&animated=false"
        );
    }

    #[test]
    fn an_asset_url_keeps_an_id_from_becoming_a_route() {
        let url = asset_url(
            &endpoints(),
            "avatars",
            "../admin",
            "hash",
            Transform::default(),
        )
        .unwrap();
        assert_eq!(
            url.as_str(),
            "https://fluxer.com/static/avatars/..%2Fadmin/hash"
        );
        let emoji = asset_url(
            &endpoints(),
            "emojis",
            "9",
            "h",
            Transform {
                width: Some(32),
                ..Transform::default()
            },
        )
        .unwrap();
        assert_eq!(
            emoji.as_str(),
            "https://fluxer.com/static/emojis/9/h?width=32"
        );
    }

    #[test]
    fn a_signed_url_is_refreshed_before_it_expires() {
        let now = Instant::now();
        let url = MediaUrl::signed(
            Url::parse("https://cdn.example/a.png?sig=1").unwrap(),
            now + Duration::from_secs(60),
        );
        assert!(!url.needs_refresh(now, Duration::from_secs(10)));
        assert!(url.needs_refresh(now + Duration::from_secs(50), Duration::from_secs(10)));
        assert!(url.needs_refresh(now + Duration::from_secs(60), Duration::from_secs(0)));
        // A permanent address never needs one.
        let permanent = MediaUrl::permanent(Url::parse("https://fluxer.com/media/a").unwrap());
        assert!(!permanent.needs_refresh(now + Duration::from_secs(86_400), Duration::ZERO));
        assert!(!format!("{permanent:?}").contains("sig"));
    }

    #[test]
    fn a_download_is_refused_before_it_is_read_when_it_is_too_large() {
        let bounds = Bounds {
            max_bytes: 100,
            ..Bounds::default()
        };
        let small = Description::of(&[
            ("Content-Length".to_owned(), "99".to_owned()),
            ("Content-Type".to_owned(), "image/png".to_owned()),
            ("Accept-Ranges".to_owned(), "bytes".to_owned()),
        ]);
        assert!(small.check(&bounds).is_ok());
        assert!(small.is_image());
        assert!(small.ranges);

        let large = Description::of(&[("Content-Length".to_owned(), "1000".to_owned())]);
        assert!(large.check(&bounds).is_err());
        assert!(!large.is_image());
        // Unknown length is not a refusal: the meter bounds it as it arrives.
        assert!(Description::of(&[]).check(&bounds).is_ok());
    }

    #[test]
    fn a_filename_from_the_wire_is_one_path_segment() {
        assert_eq!(
            Description::of(&[(
                "Content-Disposition".to_owned(),
                "attachment; filename=\"../../etc/passwd\"".to_owned()
            )])
            .filename
            .as_deref(),
            Some("passwd")
        );
        assert_eq!(
            Description::of(&[(
                "Content-Disposition".to_owned(),
                "attachment; filename=\"a.png\"".to_owned()
            )])
            .filename
            .as_deref(),
            Some("a.png")
        );
        assert_eq!(
            Description::of(&[(
                "Content-Disposition".to_owned(),
                "attachment; filename=\"..\"".to_owned()
            )])
            .filename,
            None
        );
        assert_eq!(
            Description::of(&[("Content-Disposition".to_owned(), "inline".to_owned())]).filename,
            None
        );
    }

    #[test]
    fn the_meter_stops_a_body_that_never_said_how_big_it_was() {
        let bounds = Bounds {
            max_bytes: 10,
            ..Bounds::default()
        };
        let mut meter = Meter::default();
        assert!(meter.take(4, &bounds).is_ok());
        assert!(meter.take(6, &bounds).is_ok());
        assert_eq!(meter.written(), 10);
        assert!(meter.take(1, &bounds).is_err());
    }

    #[test]
    fn a_transform_that_asks_nothing_adds_no_query() {
        assert!(Transform::default().is_identity());
        assert!(
            !Transform {
                crop: true,
                ..Transform::default()
            }
            .is_identity()
        );
        assert!(Transform::default().query().is_empty());
    }
}
