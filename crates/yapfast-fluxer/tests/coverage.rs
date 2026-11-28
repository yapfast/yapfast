//! Every operation Fluxer documents is in the catalog, and the catalog has
//! nothing the documentation does not.
//!
//! `docs/fluxer/api.md` is the inventory: 576 operations across 74 documents,
//! taken from the official source. This test reads it and
//! compares it with `api::catalog::all()` in both directions, so an operation
//! cannot be dropped, invented, or quietly re-pointed at another base.

use std::collections::HashMap;

use yapfast_fluxer::api::catalog::{self, Base, Exposure};
use yapfast_fluxer::auth::Credential;

/// `channels/{channel_id}/messages` becomes `channels/{}/messages`, so the
/// documentation's parameter names do not have to match ours.
fn normalise(template: &str) -> String {
    let mut out = String::with_capacity(template.len());
    let mut in_segment = false;
    for character in template.chars() {
        match character {
            '{' => {
                in_segment = true;
                out.push('{');
            }
            '}' => {
                in_segment = false;
                out.push('}');
            }
            _ if in_segment => {}
            _ => out.push(character),
        }
    }
    out
}

/// Which base the appendix's path names, and the path on it.
///
/// A `/v1` path is the API; an attachment, an external image or the relay are
/// their own bases, and everything else the documentation lists without a
/// version is read from the instance's own pages.
fn base_of(path: &str) -> (Base, &str) {
    if let Some(rest) = path.strip_prefix("/v1/") {
        (Base::Api, rest)
    } else if path.starts_with("/attachments/") || path.starts_with("/external/") {
        (Base::Media, path.trim_start_matches('/'))
    } else if path == "/" || path == "/{}" || path.starts_with("/relay/") {
        (Base::Relay, path.trim_start_matches('/'))
    } else if path.starts_with("/avatars/")
        || path.starts_with("/icons/")
        || path.starts_with("/banners/")
        || path.starts_with("/splashes/")
        || path.starts_with("/embed-splashes/")
        || path.starts_with("/role-icons/")
        || path.starts_with("/branding")
        || path.starts_with("/entrance-sounds/")
        || path.starts_with("/emojis/")
        || path.starts_with("/stickers/")
        || path.starts_with("/guilds/")
    {
        (Base::Static, path.trim_start_matches('/'))
    } else {
        (Base::Instance, path.trim_start_matches('/'))
    }
}

/// The inventory, as `METHOD base path` with its document.
fn inventory() -> Vec<(String, String)> {
    // The manifest's own directory, so the test finds the inventory whichever
    // directory cargo runs it from.
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/fluxer/api.md");
    let plan = std::fs::read_to_string(path).expect("the inventory is in docs/fluxer");
    let mut document = String::new();
    let mut operations = Vec::new();
    for line in plan.lines() {
        if let Some(heading) = line.strip_prefix("### [")
            && let Some((name, _)) = heading.split_once(']')
        {
            name.clone_into(&mut document);
            continue;
        }
        let Some((entry, _)) = line
            .strip_prefix("- `")
            .and_then(|rest| rest.split_once('`'))
        else {
            continue;
        };
        let Some((method, path)) = entry.split_once(' ') else {
            continue;
        };
        let (base, path) = base_of(path);
        operations.push((
            format!("{method} {}/{path}", base.prefix()),
            document.clone(),
        ));
    }
    operations
}

#[test]
fn the_appendix_is_read_whole() {
    let inventory = inventory();
    assert_eq!(inventory.len(), 576, "the appendix's operations");

    let mut documents: Vec<&str> = inventory
        .iter()
        .map(|(_, document)| document.as_str())
        .collect();
    let before = documents.len();
    documents.sort_unstable();
    documents.dedup();
    assert!(
        before > documents.len(),
        "the documents are counted once each"
    );
    assert_eq!(documents.len(), 74, "documents with operations");
}

#[test]
fn every_documented_operation_is_in_the_catalog() {
    let catalog_keys: HashMap<String, &'static catalog::Operation> = catalog::all()
        .iter()
        .map(|operation| (key(operation), operation))
        .collect();

    let mut missing = Vec::new();
    for (documented, document) in inventory() {
        let documented = with_braces(&documented);
        if !catalog_keys.contains_key(&documented) {
            missing.push(format!("{documented} ({document})"));
        }
    }
    assert!(
        missing.is_empty(),
        "{} documented operations are missing from the catalog, such as {:?}",
        missing.len(),
        &missing[..missing.len().min(8)]
    );
}

#[test]
fn the_catalog_has_nothing_the_appendix_does_not() {
    let documented: Vec<String> = inventory()
        .into_iter()
        .map(|(key, _)| with_braces(&key))
        .collect();
    let mut invented = Vec::new();
    for operation in catalog::all() {
        let key = key(operation);
        if !documented.contains(&key) {
            invented.push(key);
        }
    }
    assert!(
        invented.is_empty(),
        "{} catalogued operations are not documented: {invented:?}",
        invented.len()
    );
}

/// The catalog's own key, with every parameter written as `{}` so it compares
/// with the normalised appendix.
fn key(operation: &catalog::Operation) -> String {
    with_braces(&format!(
        "{} {}/{}",
        operation.method.as_str(),
        operation.base.prefix(),
        operation.template
    ))
}

/// `{channel_id}` and `{}` are the same parameter.
fn with_braces(key: &str) -> String {
    normalise(key)
}

#[test]
fn every_operation_says_what_it_is_and_only_a_person_reaches_the_window() {
    for operation in catalog::all() {
        assert!(
            !operation.description.is_empty(),
            "{} has no description",
            operation.key()
        );
        assert!(
            !operation.template.is_empty(),
            "{} has no template",
            operation.key()
        );
        assert!(
            !operation.template.starts_with('/'),
            "{} has a leading slash",
            operation.key()
        );
        // A route the window reaches is a person's; a bot's, an application's
        // or an administrator's is never one.
        if operation.is_window() {
            assert_eq!(
                operation.credential,
                Credential::User,
                "{} is a window route with a credential Yapfast does not hold",
                operation.key()
            );
        }
        if operation.credential != Credential::User {
            assert_eq!(
                operation.exposure,
                Exposure::ServerOnly,
                "{} needs another credential class and is not marked server-only",
                operation.key()
            );
        }
        if let Some(why) = operation.exposure.why() {
            assert!(
                !why.is_empty(),
                "{} is refused for no reason",
                operation.key()
            );
        }
    }
    // The exposure split is the plan's: administration, bot and application
    // operations are server-only, and commerce, experiments, export and
    // reporting are excluded.
    let count = |exposure: Exposure| {
        catalog::all()
            .iter()
            .filter(|operation| operation.exposure == exposure)
            .count()
    };
    assert!(
        count(Exposure::Window) > 250,
        "{} window operations",
        count(Exposure::Window)
    );
    assert!(
        count(Exposure::ServerOnly) > 100,
        "{} server-only",
        count(Exposure::ServerOnly)
    );
    assert!(
        count(Exposure::Excluded) > 20,
        "{} excluded",
        count(Exposure::Excluded)
    );
    assert_eq!(
        count(Exposure::Window) + count(Exposure::ServerOnly) + count(Exposure::Excluded),
        576
    );
}

#[test]
fn every_admin_operation_is_server_only_and_never_a_window_route() {
    let mut admin = 0;
    for operation in catalog::all() {
        if operation.template.starts_with("admin/") {
            admin += 1;
            assert_eq!(
                operation.exposure,
                Exposure::ServerOnly,
                "{} is an administration route the window could reach",
                operation.key()
            );
            assert_eq!(operation.credential, Credential::Admin);
        }
    }
    assert!(admin >= 150, "only {admin} administration operations");
}

#[test]
fn every_area_names_only_catalogued_routes() {
    for route in yapfast_fluxer::api::MessageRoute::ALL {
        assert!(catalog::find(route.key()).is_some(), "{}", route.key());
    }
    for route in yapfast_fluxer::api::GuildRoute::ALL {
        assert!(catalog::find(route.key()).is_some(), "{}", route.key());
    }
    for route in yapfast_fluxer::api::ChannelRoute::ALL {
        assert!(catalog::find(route.key()).is_some(), "{}", route.key());
    }
    for route in yapfast_fluxer::api::UserRoute::ALL {
        assert!(catalog::find(route.key()).is_some(), "{}", route.key());
    }
    // The five routes an earlier pass had wrong, now exact.
    assert_eq!(
        yapfast_fluxer::api::MessageRoute::Pins.key(),
        "GET /v1/channels/{channel_id}/messages/pins"
    );
    assert_eq!(
        yapfast_fluxer::api::MessageRoute::React.key(),
        "PUT /v1/channels/{channel_id}/messages/{message_id}/reactions/{}/@me"
    );
    assert_eq!(
        yapfast_fluxer::api::GuildRoute::Ban.key(),
        "PUT /v1/guilds/{guild_id}/bans/{user_id}"
    );
    assert_eq!(
        yapfast_fluxer::api::ChannelRoute::Typing.key(),
        "POST /v1/channels/{channel_id}/typing"
    );
    assert_eq!(
        yapfast_fluxer::api::UserRoute::Note.key(),
        "GET /v1/users/@me/notes/{target_id}"
    );
}
