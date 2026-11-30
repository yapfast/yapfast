//! Round 19's calls, answered by the bridge.

use super::super::more_calls::{self, MoreCall};
use super::*;
use yapfast_plugin_api::capability::Capability;

/// `people.platforms` takes ids bare or `discord:`, at most 200, needs
/// `people.read`, and Discord answers it later.
#[test]
fn platforms_are_asked_by_bare_id_and_need_people_read() {
    let request = HostCall::new(
        call::method::PEOPLE_PLATFORMS,
        serde_json::json!({ "people": ["discord:1", "2"] }),
    )
    .expect("a call");
    let parsed = more_calls::parse(call::method::PEOPLE_PLATFORMS, &request).expect("it parses");
    assert_eq!(
        parsed,
        MoreCall::PeoplePlatforms(call::PeoplePlatforms {
            people: vec!["1".into(), "2".into()],
        })
    );
    assert_eq!(parsed.capability(), Some(Capability::PeopleRead));
    assert!(parsed.answered_later());
    let many: Vec<String> = (0..=call::PeoplePlatforms::MOST)
        .map(|n| n.to_string())
        .collect();
    let request = HostCall::new(
        call::method::PEOPLE_PLATFORMS,
        serde_json::json!({ "people": many }),
    )
    .expect("a call");
    assert!(more_calls::parse(call::method::PEOPLE_PLATFORMS, &request).is_err());
}
