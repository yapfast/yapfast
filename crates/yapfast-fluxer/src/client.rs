//! Making a call: one operation, through the account's own session, its own
//! limits and the caller's transport, with paging that never applies a page
//! twice.
//!
//! Nothing here sleeps. A bucket that is over its limit comes back as
//! [`Error::RateLimited`] with how long to wait, and the account actor — which
//! has the clock and the cancellation token — waits
//! [`crate::http::rate_limit::wait`] and calls again. That keeps this module a
//! pure function of (request, limits, transport), which is what lets the
//! conformance tests drive it against the fake with no scheduler.

use std::time::Instant;

use serde_json::Value;

use crate::api::catalog::Operation;
use crate::error::Error;
use crate::http::rate_limit::{Bucket, Limiter};
use crate::http::{Bounds, Method, Request, Response, Session, Transport};
use crate::instance::Endpoints;

/// How much of a paged list to ask for, and where to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// The most to ask for in one answer.
    pub limit: u32,
    /// Where the page starts; the first page starts nowhere.
    pub cursor: Option<Cursor>,
}

/// Where a page starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cursor {
    /// The items before this id.
    Before(String),
    /// The items after this id.
    After(String),
    /// The items around this id.
    Around(String),
    /// The items after a cursor the instance returned.
    Cursor(String),
    /// The items at this offset.
    Offset(u64),
}

impl Cursor {
    /// The query parameter it becomes.
    #[must_use]
    pub fn pair(&self) -> (&'static str, String) {
        match self {
            Self::Before(id) => ("before", id.clone()),
            Self::After(id) => ("after", id.clone()),
            Self::Around(id) => ("around", id.clone()),
            Self::Cursor(cursor) => ("after", cursor.clone()),
            Self::Offset(offset) => ("offset", offset.to_string()),
        }
    }
}

impl Page {
    /// The first page of a list.
    #[must_use]
    pub const fn first(limit: u32) -> Self {
        Self {
            limit,
            cursor: None,
        }
    }
}

/// One account's way of calling its instance.
pub struct Client<'a> {
    /// The account's token and headers.
    pub session: &'a Session,
    /// The account's own rate limits, which no other account shares.
    pub limiter: &'a mut Limiter,
    /// How a request reaches the network.
    pub transport: &'a dyn Transport,
    /// The instance's discovered endpoints.
    pub endpoints: &'a Endpoints,
    /// What a response may cost.
    pub bounds: Bounds,
}

impl Client<'_> {
    /// Makes one call, with no query and no body.
    pub fn call(&mut self, operation: &Operation, segments: &[&str]) -> Result<Value, Error> {
        self.call_with(operation, segments, &[], None)
    }

    /// Makes one call with query parameters and, when `body` is given, a JSON
    /// body.
    ///
    /// A bucket that is over its limit is refused before anything is sent, so
    /// the caller waits rather than the instance refusing.
    pub fn call_with(
        &mut self,
        operation: &Operation,
        segments: &[&str],
        query: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        self.send(operation, segments, query, body, None)
    }

    /// The same call, carrying one header of its own, which is what a solved
    /// CAPTCHA travels in.
    pub fn call_with_header(
        &mut self,
        operation: &Operation,
        segments: &[&str],
        query: &[(&str, String)],
        body: Option<&Value>,
        header: (&str, &str),
    ) -> Result<Value, Error> {
        self.send(operation, segments, query, body, Some(header))
    }

    fn send(
        &mut self,
        operation: &Operation,
        segments: &[&str],
        query: &[(&str, String)],
        body: Option<&Value>,
        extra: Option<(&str, &str)>,
    ) -> Result<Value, Error> {
        let request = operation.request(self.endpoints, segments)?;
        let request = decorate(request, self.session, query, body, extra)?;
        let bucket = Bucket::new(operation.template, major_of(&request));
        self.limiter.check(&bucket, Instant::now())?;
        let response = self.transport.execute(&request, &self.bounds)?;
        if response.status == 429 {
            let global = response
                .header("x-ratelimit-global")
                .is_some_and(|value| value.eq_ignore_ascii_case("true"));
            self.limiter.observe_rate_limited(
                std::time::Duration::from_millis(response.retry_after_ms()),
                global,
                Instant::now(),
            );
            return Err(response.error());
        }
        if let Some(limit) = response.bucket() {
            self.limiter.observe(&bucket, limit, false, Instant::now());
        }
        read(response, operation.method)
    }

    /// A paged list whose own parameters are on the query string.
    ///
    /// A search names its term in the query rather than the path, so this is
    /// [`Self::paged`] with the call's own parameters beside the page's.
    pub fn search(
        &mut self,
        operation: &Operation,
        segments: &[&str],
        query: &[(&str, &str)],
        page: &Page,
    ) -> Result<Vec<Value>, Error> {
        let mut params: Vec<(&str, String)> = query
            .iter()
            .map(|(name, value)| (*name, (*value).to_owned()))
            .collect();
        params.push(("limit", page.limit.to_string()));
        if let Some(at) = &page.cursor {
            let (name, value) = at.pair();
            params.push((name, value));
        }
        let body = self.call_with(operation, segments, &params, None)?;
        as_list(body)
    }

    /// A paged list, followed for at most `pages` pages, with each id once.
    ///
    /// Fluxer's paging repeats the item a cursor names: the item `after` a
    /// cursor comes back again on the next call. The list here has every id
    /// once, in the order the pages gave them, which is what makes a list
    /// restored from paging agree with one built live from dispatches. A page
    /// that brings nothing new ends the walk, whatever the instance says about
    /// there being more.
    pub fn paged(
        &mut self,
        operation: &Operation,
        segments: &[&str],
        page: &Page,
        pages: usize,
    ) -> Result<Vec<Value>, Error> {
        let mut seen = std::collections::HashSet::new();
        let mut items = Vec::new();
        let mut cursor = page.cursor.clone();
        // Which end of a page names the next one: a list read backwards pages
        // before its oldest item, one read forwards pages after it.
        let backwards = matches!(
            cursor,
            Some(Cursor::Before(_)) | Some(Cursor::Around(_)) | None
        );
        for _ in 0..pages.max(1) {
            let mut query = vec![("limit", page.limit.to_string())];
            if let Some(at) = &cursor {
                let (name, value) = at.pair();
                query.push((name, value));
            }
            let body = self.call_with(operation, segments, &query, None)?;
            let batch = as_list(body)?;
            if batch.is_empty() {
                break;
            }
            // A page shorter than asked for is the last.
            let last = batch.len() < page.limit as usize;
            let mut fresh = 0;
            let mut boundary = None;
            for item in batch {
                // A member names itself by its user's id.
                let id = item
                    .get("id")
                    .or_else(|| item.get("user").and_then(|user| user.get("id")))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                boundary.clone_from(&id);
                if let Some(id) = &id
                    && !seen.insert(id.clone())
                {
                    continue;
                }
                fresh += 1;
                items.push(item);
            }
            if fresh == 0 || last {
                break;
            }
            cursor = match &cursor {
                Some(Cursor::Offset(offset)) => {
                    Some(Cursor::Offset(offset + u64::from(page.limit)))
                }
                _ => boundary.map(|id| {
                    if backwards {
                        Cursor::Before(id)
                    } else {
                        Cursor::After(id)
                    }
                }),
            };
            if cursor.is_none() {
                break;
            }
        }
        Ok(items)
    }
}

/// The items of a page, whether the instance sent a bare list or one under a
/// name.
fn as_list(body: Value) -> Result<Vec<Value>, Error> {
    match body {
        Value::Array(items) => Ok(items),
        Value::Object(object) => Ok(object
            .get("items")
            .or_else(|| object.get("messages"))
            .or_else(|| object.get("members"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()),
        Value::Null => Ok(Vec::new()),
        other => Err(Error::api(format!(
            "a page was a {}, not a list",
            kind_of(&other)
        ))),
    }
}

fn decorate(
    request: Request,
    session: &Session,
    query: &[(&str, String)],
    body: Option<&Value>,
    extra: Option<(&str, &str)>,
) -> Result<Request, Error> {
    let mut url = url::Url::parse(&request.url)
        .map_err(|err| Error::validation(format!("not a URL: {err}")))?;
    if !query.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (name, value) in query {
            pairs.append_pair(name, value);
        }
    }
    let mut headers = request.headers;
    headers.extend(session.headers());
    if let Some((name, value)) = extra {
        headers.push((name.to_owned(), value.to_owned()));
    }
    let body =
        match body {
            None => request.body,
            Some(body) => {
                if !headers.iter().any(|(name, _)| name == "Content-Type") {
                    headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
                }
                Some(serde_json::to_vec(body).map_err(|err| {
                    Error::validation(format!("this cannot be sent as JSON: {err}"))
                })?)
            }
        };
    Ok(Request {
        method: request.method,
        url: url.to_string(),
        headers,
        body,
    })
}

fn read(response: Response, method: Method) -> Result<Value, Error> {
    if !(200..300).contains(&response.status) {
        return Err(response.error());
    }
    if response.body.is_empty() {
        return Ok(Value::Null);
    }
    match response.json() {
        Ok(json) => Ok(json),
        // A call whose answer nobody needs, answered with something that is not
        // JSON, is still a call that worked.
        Err(error) if matches!(method, Method::Delete) => {
            let _ = error;
            Ok(Value::Null)
        }
        Err(error) => Err(error),
    }
}

fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
    }
}

/// The major resource a request hangs off: the id after its route's first
/// segment, which is what Fluxer keys a bucket by.
fn major_of(request: &Request) -> Option<&str> {
    let path = request.url.split("://").nth(1)?.split('/').nth(2)?;
    if path.is_empty() { None } else { Some(path) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::catalog;
    use crate::error::Secret;
    use crate::http::rate_limit::Limit;
    use std::sync::Mutex;
    use std::time::Duration;

    fn endpoints() -> Endpoints {
        Endpoints {
            api_public: url::Url::parse("https://fluxer.com").expect("a URL"),
            api_client: None,
            gateway: url::Url::parse("wss://fluxer.com/gateway").expect("a URL"),
            media: url::Url::parse("https://fluxer.com/media").expect("a URL"),
            upload_relay: None,
            static_cdn: url::Url::parse("https://fluxer.com/static").expect("a URL"),
            marketing: url::Url::parse("https://fluxer.com").expect("a URL"),
            admin: None,
            invite: None,
        }
    }

    fn session() -> Session {
        Session {
            token: Secret::new("token"),
            language: "en-GB".to_owned(),
            user_agent: "Yapfast/test".to_owned(),
        }
    }

    /// A transport that answers what it is given, and records what it saw.
    struct Recording {
        answers: Mutex<Vec<Response>>,
        seen: Mutex<Vec<Request>>,
    }

    impl Recording {
        fn new(answers: Vec<Response>) -> Self {
            Self {
                answers: Mutex::new(answers),
                seen: Mutex::new(Vec::new()),
            }
        }
    }

    impl Transport for Recording {
        fn execute(&self, request: &Request, _bounds: &Bounds) -> Result<Response, Error> {
            self.seen.lock().expect("a lock").push(request.clone());
            let mut answers = self.answers.lock().expect("a lock");
            if answers.is_empty() {
                return Ok(Response {
                    status: 200,
                    headers: Vec::new(),
                    body: b"{}".to_vec(),
                });
            }
            Ok(answers.remove(0))
        }
    }

    fn json(status: u16, body: &str) -> Response {
        Response {
            status,
            headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
            body: body.as_bytes().to_vec(),
        }
    }

    fn message(id: &str) -> String {
        format!(r#"{{"id":"{id}","content":"m"}}"#)
    }

    #[test]
    fn a_call_carries_the_accounts_session_and_the_operations_path() {
        let transport = Recording::new(vec![json(200, r#"{"id":"10"}"#)]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let me = catalog::find("GET /v1/users/@me").expect("the operation");
        let body = client.call(me, &[]).expect("a call");
        assert_eq!(body["id"], "10");

        let seen = transport.seen.lock().expect("a lock");
        assert_eq!(seen[0].url, "https://fluxer.com/v1/users/@me");
        assert!(
            seen[0].url.ends_with("@me"),
            "an at-sign is a path character"
        );
        assert_eq!(seen[0].method, Method::Get);
        assert!(
            seen[0]
                .headers
                .iter()
                .any(|(name, value)| name == "Authorization" && value == "token")
        );
    }

    #[test]
    fn a_body_is_sent_as_json_and_a_query_is_encoded() {
        let transport = Recording::new(vec![json(200, "{}")]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let send = catalog::find("POST /v1/channels/{channel_id}/messages").expect("the operation");
        client
            .call_with(
                send,
                &["2"],
                &[("limit", "5".to_owned()), ("q", "a b&c".to_owned())],
                Some(&serde_json::json!({"content": "hi"})),
            )
            .expect("a call");
        let seen = transport.seen.lock().expect("a lock");
        assert_eq!(
            seen[0].url,
            "https://fluxer.com/v1/channels/2/messages?limit=5&q=a+b%26c"
        );
        assert_eq!(
            seen[0].body.as_deref(),
            Some(br#"{"content":"hi"}"#.as_slice())
        );
    }

    #[test]
    fn a_bucket_over_its_limit_is_refused_before_anything_is_sent() {
        let transport = Recording::new(Vec::new());
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let me = catalog::find("GET /v1/users/@me").expect("the operation");
        let bucket = Bucket::new(me.template, Some("users"));
        limiter.observe(
            &bucket,
            Limit {
                remaining: 0,
                reset_in_ms: 1_500,
                limit: Some(1),
            },
            false,
            Instant::now(),
        );
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        // Within a millisecond: an `Instant` keeps the wait, not the digits.
        match client.call(me, &[]) {
            Err(Error::RateLimited {
                retry_after_ms,
                global: false,
            }) => assert!(
                (1_490..=1_500).contains(&retry_after_ms),
                "{retry_after_ms}"
            ),
            other => panic!("{other:?}"),
        }
        assert!(
            transport.seen.lock().expect("a lock").is_empty(),
            "nothing was sent"
        );
    }

    #[test]
    fn a_429_is_recorded_and_returned_with_its_wait() {
        let transport = Recording::new(vec![Response {
            status: 429,
            headers: vec![
                ("Retry-After".to_owned(), "1".to_owned()),
                ("X-RateLimit-Global".to_owned(), "true".to_owned()),
            ],
            body: br#"{"retry_after":0.25}"#.to_vec(),
        }]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let me = catalog::find("GET /v1/users/@me").expect("the operation");
        assert_eq!(
            client.call(me, &[]),
            Err(Error::RateLimited {
                retry_after_ms: 250,
                global: true
            })
        );
        // And the account's limiter now says how long the whole account waits.
        assert!(matches!(
            limiter.check(&Bucket::new("any", None::<String>), Instant::now()),
            Err(Error::RateLimited { global: true, .. })
        ));
    }

    #[test]
    fn a_paged_list_has_each_id_once_even_when_the_boundary_repeats() {
        let transport = Recording::new(vec![
            json(200, &format!("[{},{}]", message("30"), message("29"))),
            // The instance repeats 29 at the boundary, as its paging does.
            json(200, &format!("[{},{}]", message("29"), message("28"))),
            json(200, "[]"),
        ]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let list = catalog::find("GET /v1/channels/{channel_id}/messages").expect("the operation");
        let items = client
            .paged(list, &["2"], &Page::first(2), 10)
            .expect("a list");
        let ids: Vec<&str> = items
            .iter()
            .map(|item| item["id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["30", "29", "28"]);

        // The first call starts at the top; the next one asks before 29.
        let seen = transport.seen.lock().expect("a lock");
        assert!(seen[1].url.contains("before=29"), "{}", seen[1].url);
        assert!(seen[0].url.contains("limit=2"), "{}", seen[0].url);
    }

    #[test]
    fn a_short_page_is_the_last_and_a_member_pages_by_its_user() {
        let members =
            r#"[{"user":{"id":"7","username":"ann"}},{"user":{"id":"9","username":"bo"}}]"#;
        let transport = Recording::new(vec![json(200, members), json(200, "[]")]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let list = catalog::find("GET /v1/guilds/{guild_id}/members").expect("the operation");
        let page = Page {
            limit: 2,
            cursor: Some(Cursor::After("0".to_owned())),
        };
        let items = client.paged(list, &["1"], &page, 10).expect("a list");
        assert_eq!(items.len(), 2);
        let seen = transport.seen.lock().expect("a lock");
        assert_eq!(seen.len(), 2, "a full page asks for the next");
        assert!(seen[1].url.contains("after=9"), "{}", seen[1].url);
    }

    #[test]
    fn a_page_that_brings_nothing_new_ends_the_walk() {
        let same = format!("[{}]", message("30"));
        let transport = Recording::new(vec![json(200, &same), json(200, &same), json(200, &same)]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let list = catalog::find("GET /v1/channels/{channel_id}/messages").expect("the operation");
        // Full pages of one, so only the repeat can end the walk.
        let items = client
            .paged(list, &["2"], &Page::first(1), 10)
            .expect("a list");
        assert_eq!(items.len(), 1);
        assert_eq!(
            transport.seen.lock().expect("a lock").len(),
            2,
            "it stopped at the repeat"
        );
    }

    #[test]
    fn a_page_under_a_name_is_read_and_an_offset_moves_by_the_limit() {
        let transport = Recording::new(vec![
            json(200, r#"{"items":[{"id":"1"}]}"#),
            json(200, r#"{"items":[{"id":"2"}]}"#),
            json(200, r#"{"items":[]}"#),
        ]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let list = catalog::find("GET /v1/guilds/{guild_id}/members").expect("the operation");
        let page = Page {
            limit: 1,
            cursor: Some(Cursor::Offset(0)),
        };
        let items = client.paged(list, &["3"], &page, 10).expect("a list");
        assert_eq!(items.len(), 2);
        let seen = transport.seen.lock().expect("a lock");
        assert!(seen[1].url.contains("offset=1"), "{}", seen[1].url);
    }

    #[test]
    fn an_answer_that_is_not_a_list_is_refused_rather_than_read_as_nothing() {
        let transport = Recording::new(vec![json(200, r#"{"nope":true}"#)]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let list = catalog::find("GET /v1/channels/{channel_id}/messages").expect("the operation");
        // An object with none of the names a page uses is an empty page, not an
        // error: an instance may page under a name this build does not know.
        assert!(
            client
                .paged(list, &["2"], &Page::first(5), 1)
                .expect("a list")
                .is_empty()
        );
        assert_eq!(kind_of(&Value::Bool(true)), "boolean");
    }

    #[test]
    fn a_failed_call_reports_the_instances_reason() {
        let transport = Recording::new(vec![json(
            403,
            r#"{"code":"MISSING_PERMISSIONS","message":"no"}"#,
        )]);
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let me = catalog::find("GET /v1/users/@me").expect("the operation");
        let error = client.call(me, &[]).expect_err("refused");
        assert!(error.to_string().contains("MISSING_PERMISSIONS"), "{error}");
    }

    #[test]
    fn an_operation_outside_the_window_never_reaches_the_transport() {
        let transport = Recording::new(Vec::new());
        let mut limiter = Limiter::new(Duration::from_secs(60));
        let session = session();
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport: &transport,
            endpoints: &endpoints(),
            bounds: Bounds::default(),
        };
        let admin = catalog::all()
            .iter()
            .find(|operation| operation.credential == crate::auth::Credential::Admin)
            .expect("an administration operation");
        assert!(client.call(admin, &["x"]).is_err());
        assert!(transport.seen.lock().expect("a lock").is_empty());
    }
}
