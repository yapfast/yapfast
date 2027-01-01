//! Where the GIF picker searches: Discord's own provider, Klipy, through
//! `/gifs/*`, or Tenor or Giphy asked directly, as Vencord's
//! GifProviderSwitcher does. Tenor's and Giphy's answers are read into the
//! same [`Gif`]s and [`Trending`] home Discord's give, so the picker shows,
//! sends and favourites them the same way.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::gifs::{Category, Gif, Trending};

/// Tenor's v1 key from the GBoard app on iOS, as Vencord's plugin uses it.
const TENOR_KEY: &str = "3Z0688EVWYKH";
/// Giphy's key from its own website, as Vencord's plugin uses it.
const GIPHY_KEY: &str = "Gc7131jiJuvI7IdN0HZ1D7nh0ow5BU6g";
/// How many GIFs a search or the trending list asks for, as Discord's does.
const LIMIT: u32 = 50;
/// How many terms a search that found little suggests, as Discord's client asks.
pub const SUGGESTIONS: u32 = 5;

/// The hosts whose APIs the picker asks directly.
pub const API_HOSTS: [&str; 2] = ["api.tenor.com", "api.giphy.com"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    /// Discord's, through `/gifs/*`.
    #[default]
    Klipy,
    Tenor,
    Giphy,
}

impl Provider {
    pub const ALL: [Provider; 3] = [Provider::Klipy, Provider::Tenor, Provider::Giphy];

    pub fn name(self) -> &'static str {
        match self {
            Provider::Klipy => "Klipy",
            Provider::Tenor => "Tenor",
            Provider::Giphy => "Giphy",
        }
    }

    /// The address of the picker's home: trending terms with a GIF each.
    /// `None` for Klipy, which Discord answers.
    pub fn home_url(self) -> Option<String> {
        match self {
            Provider::Klipy => None,
            Provider::Tenor => Some(tenor("categories", &[("type", "featured")])),
            Provider::Giphy => Some(giphy("gifs/categories", &[])),
        }
    }

    /// The address of a search for `query`, or with `None` of the GIFs
    /// trending now.
    pub fn gifs_url(self, query: Option<&str>) -> Option<String> {
        let limit = LIMIT.to_string();
        match (self, query) {
            (Provider::Klipy, _) => None,
            (Provider::Tenor, Some(query)) => {
                Some(tenor("search", &[("q", query), ("limit", &limit)]))
            }
            (Provider::Tenor, None) => Some(tenor("trending", &[("limit", &limit)])),
            (Provider::Giphy, Some(query)) => {
                Some(giphy("gifs/search", &[("q", query), ("limit", &limit)]))
            }
            (Provider::Giphy, None) => Some(giphy("gifs/trending", &[("limit", &limit)])),
        }
    }

    /// The address of terms to try instead of `query`.
    pub fn suggest_url(self, query: &str) -> Option<String> {
        let limit = SUGGESTIONS.to_string();
        match self {
            Provider::Klipy => None,
            Provider::Tenor => Some(tenor(
                "search_suggestions",
                &[("q", query), ("limit", &limit)],
            )),
            Provider::Giphy => Some(giphy(
                "gifs/search/tags",
                &[("q", query), ("limit", &limit)],
            )),
        }
    }

    /// Reads the home's answer.
    pub fn home(self, value: &Value) -> Trending {
        match self {
            Provider::Klipy => Trending::parse(value),
            Provider::Tenor => tenor_home(value),
            Provider::Giphy => giphy_home(value),
        }
    }

    /// Reads a search's or the trending list's answer.
    pub fn gifs(self, value: &Value) -> Vec<Gif> {
        match self {
            Provider::Klipy => crate::gifs::parse_list(value),
            Provider::Tenor => list(&value["results"], tenor_gif),
            Provider::Giphy => list(&value["data"], giphy_gif),
        }
    }

    /// Reads the suggested terms' answer.
    pub fn suggestions(self, value: &Value) -> Vec<String> {
        let terms = match self {
            Provider::Klipy => value,
            Provider::Tenor => &value["results"],
            Provider::Giphy => &value["data"],
        };
        terms
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|term| term.as_str().or_else(|| term["name"].as_str()))
            .map(str::to_owned)
            .collect()
    }
}

fn tenor(path: &str, params: &[(&str, &str)]) -> String {
    address(
        &format!("https://api.tenor.com/v1/{path}?key={TENOR_KEY}&locale=en_US"),
        params,
    )
}

fn giphy(path: &str, params: &[(&str, &str)]) -> String {
    address(
        &format!("https://api.giphy.com/v1/{path}?api_key={GIPHY_KEY}&lang=en"),
        params,
    )
}

fn address(base: &str, params: &[(&str, &str)]) -> String {
    let mut url = base.to_owned();
    for (name, value) in params {
        url.push('&');
        url.push_str(name);
        url.push('=');
        url.push_str(&crate::api::encode(value));
    }
    url
}

fn list(value: &Value, read: fn(&Value) -> Option<Gif>) -> Vec<Gif> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(read)
        .collect()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// A Tenor result: its page to send, its animated WebP to show, as Discord's
/// Linux client shows a `tinywebp`.
fn tenor_gif(value: &Value) -> Option<Gif> {
    let media = &value["media"][0];
    let webp = &media["webp"];
    let src = text(&webp["url"]);
    let url = text(&value["itemurl"]);
    if src.is_empty() || url.is_empty() {
        return None;
    }
    let side = |at: usize| {
        webp["dims"][at]
            .as_u64()
            .and_then(|side| u32::try_from(side).ok())
            .unwrap_or(0)
    };
    Some(Gif {
        id: value["id"].as_str().map(str::to_owned),
        url,
        src,
        gif_src: text(&media["gif"]["url"]),
        width: side(0),
        height: side(1),
    })
}

/// A Giphy result: its page to send, its 200 px tall WebP to show.
fn giphy_gif(value: &Value) -> Option<Gif> {
    let images = &value["images"];
    let shown = &images["fixed_height"];
    let src = text(&shown["webp"]);
    let url = text(&value["url"]);
    if src.is_empty() || url.is_empty() {
        return None;
    }
    // Giphy gives its sizes as strings.
    let side = |key: &str| {
        shown[key]
            .as_str()
            .and_then(|side| side.parse().ok())
            .unwrap_or(0)
    };
    Some(Gif {
        id: value["id"].as_str().map(str::to_owned),
        url,
        src,
        gif_src: text(&images["original"]["url"]),
        width: side("width"),
        height: side("height"),
    })
}

fn tenor_home(value: &Value) -> Trending {
    let categories: Vec<Category> = value["tags"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|tag| {
            Some(Category {
                name: tag["searchterm"].as_str()?.to_owned(),
                src: tag["image"].as_str()?.to_owned(),
            })
        })
        .collect();
    home(categories)
}

fn giphy_home(value: &Value) -> Trending {
    let categories: Vec<Category> = value["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|category| {
            Some(Category {
                name: category["name"].as_str()?.to_owned(),
                src: category["gif"]["images"]["fixed_height"]["url"]
                    .as_str()?
                    .to_owned(),
            })
        })
        .collect();
    home(categories)
}

/// The "Trending GIFs" tile shows the first term's picture, as Vencord's does.
fn home(categories: Vec<Category>) -> Trending {
    let preview = categories.first().map(|category| Gif {
        src: category.src.clone(),
        ..Default::default()
    });
    Trending {
        categories,
        preview,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Provider;

    #[test]
    fn reads_tenors_answers() {
        let found = json!({"results": [{
            "id": "75",
            "itemurl": "https://tenor.com/view/cat-dance-gif-75",
            "media": [{
                "webp": {"url": "https://media.tenor.com/aAAAx/cat.webp", "dims": [498, 476]},
                "gif": {"url": "https://media.tenor.com/aAAAC/cat.gif"}
            }]
        }, {"id": "no-media", "itemurl": "https://tenor.com/view/x"}]});
        let gifs = Provider::Tenor.gifs(&found);
        assert_eq!(gifs.len(), 1);
        assert_eq!(gifs[0].url, "https://tenor.com/view/cat-dance-gif-75");
        assert_eq!(gifs[0].src, "https://media.tenor.com/aAAAx/cat.webp");
        assert_eq!((gifs[0].width, gifs[0].height), (498, 476));
        assert_eq!(gifs[0].id.as_deref(), Some("75"));

        let home = Provider::Tenor.home(&json!({"tags": [
            {"searchterm": "cry", "image": "https://media.tenor.com/b/cry.gif"}
        ]}));
        assert_eq!(home.categories[0].name, "cry");
        assert_eq!(
            home.preview.map(|gif| gif.src).as_deref(),
            Some("https://media.tenor.com/b/cry.gif")
        );

        let terms = Provider::Tenor.suggestions(&json!({"results": ["cat", "cats"]}));
        assert_eq!(terms, ["cat", "cats"]);
    }

    #[test]
    fn reads_giphys_answers() {
        let found = json!({"data": [{
            "id": "774",
            "url": "https://giphy.com/gifs/cat-774",
            "images": {
                "fixed_height": {"webp": "https://media3.giphy.com/media/774/200.webp", "width": "200", "height": "200"},
                "original": {"url": "https://media3.giphy.com/media/774/giphy.gif"}
            }
        }]});
        let gifs = Provider::Giphy.gifs(&found);
        assert_eq!(gifs.len(), 1);
        assert_eq!(gifs[0].url, "https://giphy.com/gifs/cat-774");
        assert_eq!((gifs[0].width, gifs[0].height), (200, 200));
        assert!(crate::gifs::provider_media(&gifs[0].src));

        let terms = Provider::Giphy.suggestions(&json!({"data": [{"name": "cat"}]}));
        assert_eq!(terms, ["cat"]);
    }

    #[test]
    fn asks_only_the_providers_hosts() {
        for provider in [Provider::Tenor, Provider::Giphy] {
            for url in [
                provider.home_url(),
                provider.gifs_url(Some("a cat")),
                provider.gifs_url(None),
                provider.suggest_url("cat"),
            ] {
                let url = url.expect("an address");
                let host = url
                    .strip_prefix("https://")
                    .and_then(|rest| rest.split('/').next())
                    .unwrap_or_default();
                assert!(super::API_HOSTS.contains(&host), "{url}");
            }
        }
        assert!(
            Provider::Tenor
                .gifs_url(Some("a cat"))
                .unwrap()
                .contains("q=a%20cat")
        );
        assert_eq!(Provider::Klipy.gifs_url(None), None);
    }
}
