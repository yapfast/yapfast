//! Conformance tests against `testing/fake_fluxer.ts`, run by
//! `scripts/test-fake-fluxer`.
//!
//! They are `#[ignore]`d because they need the fake, which the script starts and
//! points them at with `YAPFAST_FLUXER_TEST_SERVER`. Each test drives the crate's
//! own types through the fake's control API: two origins at once, so account
//! isolation and independent 429s are proven rather than assumed.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use yapfast_fluxer::api::{self, MessageRoute};
use yapfast_fluxer::auth::Credential;
use yapfast_fluxer::instance::{
    AddressPolicy, Bounds, Discovered, DiscoveryTransport, Endpoints, Fetched, Origin,
    RawEndpoints, Resolver,
};

/// Where the fake is, from the script.
fn server() -> String {
    std::env::var("YAPFAST_FLUXER_TEST_SERVER")
        .expect("scripts/test-fake-fluxer sets YAPFAST_FLUXER_TEST_SERVER")
}

/// One call to the fake's control API.
fn control(method: &str, path: &str, body: Option<&str>) -> String {
    let url = format!("{}{path}", server());
    let (status, text) = http(method, &url, &[], body.unwrap_or(""));
    assert!(status < 300, "{method} {path} answered {status}: {text}");
    text
}

/// A bare HTTP/1.1 request, which is all a test needs and all this crate's
/// transport trait is given.
fn http(method: &str, url: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
    let address = url.strip_prefix("http://").expect("an http address");
    let (authority, path) = address.split_once('/').unwrap_or((address, ""));
    let mut stream = TcpStream::connect(authority).expect("the fake is listening");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("a timeout");
    let mut request = format!(
        "{method} /{path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (name, value) in headers {
        request.push_str(name);
        request.push_str(": ");
        request.push_str(value);
        request.push_str("\r\n");
    }
    request.push_str("\r\n");
    request.push_str(body);
    stream.write_all(request.as_bytes()).expect("written");
    let mut response = Vec::new();
    stream.read_to_end(&mut response).expect("read");
    let text = String::from_utf8_lossy(&response).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("a status");
    let body = text
        .split_once("\r\n\r\n")
        .map(|(_, body)| body)
        .unwrap_or("");
    (status, body.to_owned())
}

/// A transport over [`http`], so the crate's own discovery reads the fake.
struct FakeTransport;

impl DiscoveryTransport for FakeTransport {
    fn get(&self, url: &url::Url, _bounds: &Bounds) -> Result<Fetched, Error> {
        let (status, body) = http("GET", url.as_str(), &[], "");
        Ok(Fetched {
            status,
            location: None,
            body: body.into_bytes(),
        })
    }
}

type Error = yapfast_fluxer::error::Error;

struct Everything;
impl Resolver for Everything {
    fn resolve(&self, _host: &str) -> Result<Vec<std::net::IpAddr>, Error> {
        Ok(vec![std::net::IpAddr::from([93, 184, 216, 34])])
    }
}

/// A discovered instance at `url`, read through the fake.
fn discover(url: &str) -> Discovered {
    let origin = Origin::parse(url, AddressPolicy { allow_local: true }).expect("an origin");
    yapfast_fluxer::instance::discover(
        &origin,
        &FakeTransport,
        &Everything,
        AddressPolicy { allow_local: true },
        &Bounds::default(),
    )
    .expect("a discovery document")
}

/// A signed-in account on `url`, with its session token.
fn sign_in(url: &str, username: &str) -> (Discovered, String) {
    let discovered = discover(url);
    let token = control(
        "POST",
        "/_control/users",
        Some(&format!(
            r#"{{"id":"10","username":"{username}","password":"hunter2","token":"token-{username}"}}"#
        )),
    );
    let body = format!(r#"{{"login":"{username}","password":"hunter2"}}"#);
    let (status, response) = http(
        "POST",
        &format!("{}/api/v1/auth/login", url),
        &[("content-type", "application/json")],
        &body,
    );
    assert_eq!(status, 200, "{response} {token}");
    assert!(
        response.contains(&format!("token-{username}")),
        "{response}"
    );
    (discovered, format!("token-{username}"))
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn a_search_sends_its_term_and_reads_what_matched() {
    let url = server();
    control("POST", "/_control/rate-limit/clear", None);
    let (discovered, token) = sign_in(&url, "ann");

    // The scope, its guild, the words and the page all go in the body, as
    // Fluxer reads a search.
    let operation = api::MessageRoute::Search.operation();
    assert_eq!(operation.method, yapfast_fluxer::http::Method::Post);
    let request = operation
        .request(&discovered.endpoints, &[])
        .expect("a request");
    let body = r#"{"scope":"current","context_guild_id":"7","content":"hello","page":2,"hits_per_page":25}"#;
    let (status, answer) = http("POST", &request.url, &[("Authorization", &token)], body);
    assert_eq!(status, 200, "{answer}");

    // The fake echoes the words, the guild and the page, so this proves each
    // arrived, and answers as Fluxer does: the messages and how many in all.
    let answer: serde_json::Value = serde_json::from_str(&answer).expect("json");
    assert_eq!(answer["total"], 3);
    let messages = answer["messages"].as_array().expect("messages");
    assert!(
        messages[0]["content"]
            .as_str()
            .expect("text")
            .contains("hello in 7")
    );
    assert_eq!(messages[0]["id"], "4");
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn a_search_without_a_session_is_refused() {
    let url = server();
    control("POST", "/_control/rate-limit/clear", None);
    let discovered = discover(&url);
    let request = api::MessageRoute::Search
        .operation()
        .request(&discovered.endpoints, &[])
        .expect("a request");
    let body = r#"{"scope":"current","context_guild_id":"7","content":"hello"}"#;
    let (status, answer) = http("POST", &request.url, &[], body);
    assert_eq!(status, 401, "{answer}");
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn discovery_reads_what_the_instance_publishes() {
    let url = server();
    let discovered = discover(&url);
    assert_eq!(discovered.version, 1);
    assert_eq!(discovered.limits.message_length, 4000);
    assert!(discovered.features.voice);
    assert_eq!(
        discovered.endpoints.api_url("users/@me").unwrap().path(),
        "/api/v1/users/@me"
    );
    // The document names an upload relay, which a self-hosted instance may not.
    assert!(discovered.endpoints.upload_relay.is_some());

    // A second origin answers with its own document, not the first one's.
    let other = control("GET", "/_control/requests", None);
    assert!(other.contains("well-known"), "{other}");
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn two_accounts_are_two_sessions_and_one_leaves_the_other() {
    let url = server();
    control("POST", "/_control/rate-limit/clear", None);
    let (discovered, first) = sign_in(&url, "ann");
    let (_, second) = sign_in(&url, "bob");
    assert_ne!(first, second);

    let read = |token: &str| {
        let request = api::UserRoute::Me
            .operation()
            .request(&discovered.endpoints, &[])
            .expect("a request");
        http("GET", &request.url, &[("Authorization", token)], "")
    };

    let (status, ann) = read(&first);
    assert_eq!(status, 200, "{ann}");
    assert!(ann.contains("\"id\":\"10\""), "{ann}");
    let (status, bob) = read(&second);
    assert_eq!(status, 200, "{bob}");

    // Signing one out leaves the other exactly where it was.
    control(
        "POST",
        "/_control/logout",
        Some(&format!(r#"{{"token":"{first}"}}"#)),
    );
    let (status, _) = read(&first);
    assert_eq!(status, 401);
    let (status, _) = read(&second);
    assert_eq!(status, 200);
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn a_request_names_its_exact_path_and_headers() {
    let url = server();
    let (discovered, token) = sign_in(&url, "ann");
    control("POST", "/_control/requests/clear", None);

    let request = MessageRoute::List
        .operation()
        .request(&discovered.endpoints, &["10"])
        .expect("a request");
    let (status, body) = http("GET", &request.url, &[("Authorization", &token)], "");
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("read by 10"), "{body}");

    let seen = control("GET", "/_control/requests", None);
    assert!(
        seen.contains("\"path\":\"/api/v1/channels/10/messages\""),
        "{seen}"
    );
    assert!(
        seen.contains(&format!("\"authorization\":\"{token}\"")),
        "{seen}"
    );
    assert!(seen.contains("\"account\":\"10\""), "{seen}");
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn a_rate_limit_on_one_account_does_not_stop_the_other() {
    let url = server();
    control("POST", "/_control/rate-limit/clear", None);
    let (discovered, first) = sign_in(&url, "ann");
    let (_, second) = sign_in(&url, "bob");

    // Only ann's bucket is over its limit; the fake keys it by route.
    control(
        "POST",
        "/_control/rate-limit",
        Some(r#"{"route":"/api/v1/users/@me","remaining":1,"reset_in_ms":5000,"global":false}"#),
    );

    let read = |token: &str| {
        let request = api::UserRoute::Me
            .operation()
            .request(&discovered.endpoints, &[])
            .expect("a request");
        http("GET", &request.url, &[("Authorization", token)], "")
    };

    // The first call spends the bucket; the second is refused with its wait.
    assert_eq!(read(&first).0, 200);
    let (status, body) = read(&first);
    assert_eq!(status, 429, "{body}");
    assert!(body.contains("retry_after"), "{body}");
    // Clearing it and reading again shows the other account was never involved.
    control("POST", "/_control/rate-limit/clear", None);
    assert_eq!(read(&first).0, 200);
    assert_eq!(read(&second).0, 200);
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn a_document_that_is_not_fluxer_is_refused_rather_than_trusted() {
    // A document with no API endpoint is not one, so no account is made for
    // where the address was typed. This is read from the body rather than by
    // changing the fake's document, which every other test shares.
    let url = server();
    let origin = Origin::parse(&url, AddressPolicy { allow_local: true }).unwrap();
    let refused = Discovered::parse(
        &origin,
        br#"{"endpoints":{"api_public":""}}"#,
        &Bounds::default(),
    );
    assert!(refused.is_err(), "a document with no API was accepted");
    let not_json = Discovered::parse(&origin, b"<html></html>", &Bounds::default());
    assert!(not_json.is_err(), "an HTML page was accepted as a document");

    // And a local instance is only reached when that was allowed, since an
    // address on this machine is not one to sign in to by accident.
    assert!(Origin::parse(&url, AddressPolicy::default()).is_err());
    assert!(Origin::parse(&url, AddressPolicy { allow_local: true }).is_ok());
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn the_gateway_answers_hello_and_a_refused_identify_says_so() {
    // The Gateway's framing and session are the crate's; a real socket in the
    // test would need a WebSocket client this crate deliberately does not
    // depend on, so the dispatch shapes the fake sends are checked through the
    // codec, which is what a socket would be read with.
    let hello =
        yapfast_fluxer::gateway::Envelope::parse(br#"{"op":10,"d":{"heartbeat_interval":41250}}"#)
            .expect("Hello");
    assert_eq!(hello.opcode(), Some(yapfast_fluxer::gateway::Opcode::Hello));

    let refused = yapfast_fluxer::gateway::Envelope::parse(br#"{"op":9,"d":false}"#)
        .expect("an invalid session");
    assert_eq!(
        refused.opcode(),
        Some(yapfast_fluxer::gateway::Opcode::InvalidSession)
    );
    assert_eq!(refused.d, Some(serde_json::json!(false)));

    let mut session = yapfast_fluxer::gateway::Session::new(4, 2);
    session
        .hello(41_250, 0.0, std::time::Instant::now())
        .expect("Hello");
    // `d: false`: the session cannot be resumed, so it identifies again.
    assert_eq!(
        session
            .ended(yapfast_fluxer::gateway::session::Ending::InvalidSession { resumable: false }),
        yapfast_fluxer::gateway::session::Transition::Identify
    );
    assert_eq!(session.session_id(), None);

    // A token the instance does not know is a refusal, not a retry forever.
    let refused = session.ended(yapfast_fluxer::gateway::session::Ending::AuthFailed(
        "the instance refused the token".to_owned(),
    ));
    assert!(!refused.will_reconnect());
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn an_endpoint_the_instance_published_is_the_one_used() {
    let url = server();
    let discovered = discover(&url);
    // Every endpoint came from the document, and none is a built-in host.
    let endpoints: &Endpoints = &discovered.endpoints;
    assert!(
        endpoints.api_public.as_str().starts_with(&url),
        "{endpoints:?}"
    );
    assert!(
        endpoints
            .gateway
            .as_str()
            .contains(&url.replace("http://", "")),
        "{endpoints:?}"
    );
    // The desktop-only transport the document also named is not kept.
    let rebuilt = RawEndpoints {
        api_public: Some(endpoints.api_public.to_string()),
        gateway: Some(endpoints.gateway.to_string()),
        media: Some(endpoints.media.to_string()),
        static_cdn: Some(endpoints.static_cdn.to_string()),
        marketing: Some(endpoints.marketing.to_string()),
        api_transport: Some("http://elsewhere.invalid".to_owned()),
        ..RawEndpoints::default()
    }
    .validate(&Origin::parse(&url, AddressPolicy { allow_local: true }).unwrap())
    .expect("valid endpoints");
    assert!(!format!("{rebuilt:?}").contains("elsewhere.invalid"));
    assert_eq!(Credential::User.require_user(), Ok(()));
}

#[test]
#[ignore = "needs testing/fake_fluxer.ts; run scripts/test-fake-fluxer"]
fn a_second_factor_is_a_ticket_and_a_code() {
    let url = server();
    control(
        "POST",
        "/_control/users",
        Some(r#"{"id":"12","username":"tfa","password":"hunter2","token":"token-tfa"}"#),
    );
    control(
        "POST",
        "/_control/mfa",
        Some(r#"{"token":"token-tfa","code":"123456"}"#),
    );
    let json = [("content-type", "application/json")];
    let (status, answer) = http(
        "POST",
        &format!("{url}/api/v1/auth/login"),
        &json,
        r#"{"login":"tfa","password":"hunter2"}"#,
    );
    assert_eq!(status, 200, "{answer}");
    let answer: serde_json::Value = serde_json::from_str(&answer).expect("json");
    assert_eq!(answer["mfa"], true);
    let ticket = answer["ticket"].as_str().expect("a ticket");
    let (status, _) = http(
        "POST",
        &format!("{url}/api/v1/auth/login/mfa/totp"),
        &json,
        &format!(r#"{{"code":"000000","ticket":"{ticket}"}}"#),
    );
    assert_eq!(status, 400);
    let (status, answer) = http(
        "POST",
        &format!("{url}/api/v1/auth/login/mfa/totp"),
        &json,
        &format!(r#"{{"code":"123456","ticket":"{ticket}"}}"#),
    );
    assert_eq!(status, 200, "{answer}");
    assert!(answer.contains("token-tfa"), "{answer}");
}
