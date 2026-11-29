//! The HTTP client that talks to providers, and the Test of a provider.
//!
//! The client verifies TLS always, follows no redirect, and reads no proxy from the environment:
//! `reqwest` would honour `HTTPS_PROXY` and hand the key to whatever it names. It uses a proxy only
//! when a launch chose the Pass-through proxy. Plain HTTP reaches this machine only.

use super::{
    keys::Secret,
    settings::{check_model, is_loopback_url, KeyHeader},
};
use reqwest::{blocking::Client, redirect::Policy, Url};
use serde::Serialize;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// A long answer can stream for many minutes.
pub const STREAM_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const TEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_LIST: u64 = 4 * 1024 * 1024;
/// A provider such as OpenRouter lists hundreds of models. The picker filters them as the user types.
const MAX_MODELS: usize = 5000;
const MAX_PAGES: usize = 5;
/// Ids per page on the Anthropic side, which answers 20 by default.
const ANTHROPIC_PAGE: &str = "1000";
/// No new page starts after this. Each request keeps `TEST_TIMEOUT`.
const LIST_DEADLINE: Duration = Duration::from_secs(30);

/// rustls needs one crypto provider for the process. The updater installs the same one.
pub fn install_crypto() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

/// `proxy` is the `host:port` of the Pass-through proxy, or `None` to go direct.
pub fn client(proxy: Option<&str>, timeout: Duration) -> Result<Client, &'static str> {
    install_crypto();
    let builder = Client::builder()
        .redirect(Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        .tcp_keepalive(Duration::from_secs(30))
        .http1_only()
        .no_proxy();
    let builder = match proxy {
        Some(address) => {
            let proxy = reqwest::Proxy::all(format!("http://{address}")).map_err(|_| "providerProxyInvalid")?;
            builder.proxy(proxy)
        }
        None => builder,
    };
    builder.build().map_err(|_| "providerClientFailed")
}

/// Joins a saved base and a path. Plain HTTP only to this machine, checked again here.
pub fn target(base: &str, path: &str, query: Option<&str>) -> Result<Url, &'static str> {
    let mut url = Url::parse(&format!("{base}{path}")).map_err(|_| "providerUrlInvalid")?;
    match url.scheme() {
        "https" => {}
        "http" if is_loopback_url(&url) => {}
        _ => return Err("providerUrlNotLocal"),
    }
    url.set_query(query);
    Ok(url)
}

/// Puts the key in the header the provider expects. A provider on this machine may have none.
pub fn authorize(
    request: reqwest::blocking::RequestBuilder,
    key: Option<&Secret>,
    style: KeyHeader,
) -> reqwest::blocking::RequestBuilder {
    let Some(key) = key.and_then(Secret::as_str) else {
        return request;
    };
    let mut value = match style {
        KeyHeader::Bearer => reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")),
        KeyHeader::XApiKey => reqwest::header::HeaderValue::from_str(key),
    };
    if let Ok(value) = value.as_mut() {
        value.set_sensitive(true);
    }
    match (value, style) {
        (Ok(value), KeyHeader::Bearer) => request.header(reqwest::header::AUTHORIZATION, value),
        (Ok(value), KeyHeader::XApiKey) => request.header("x-api-key", value),
        (Err(_), _) => request,
    }
}

/// What a Test found. The error says what went wrong in our own words, never the provider's.
///
/// Each side has its own list, because Claude Code and Codex name models differently: OpenRouter, for
/// one, answers `anthropic/…` ids on its Anthropic side. A side without an address has an empty list.
/// A side that gave no list has the template's list.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    /// The models for Claude Code, from the Anthropic side.
    pub anthropic_models: Vec<String>,
    /// The models for Codex, from the Responses side.
    pub responses_models: Vec<String>,
    /// `providerKeyRejected`, `providerUnreachable`, `providerTimeout`, `providerNoList`.
    pub error: Option<&'static str>,
}

/// Where a Test asks for the model lists, and how it sends the key.
pub struct Probe<'a> {
    pub anthropic_url: Option<&'a str>,
    pub responses_url: Option<&'a str>,
    pub key_header: KeyHeader,
    pub headers: &'a [(String, String)],
}

/// The Anthropic list pages by `after_id`; the Responses list by `after`, when it pages at all.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Anthropic,
    Responses,
}

/// Asks the provider for both lists at once: the Anthropic side as `GET /v1/models` with
/// `anthropic-version`, the Responses side as `GET /models` with Bearer and no Anthropic header,
/// which would make some providers answer their Anthropic list. A Test passes when a side lists
/// models and no side refused the key.
pub fn test(probe: &Probe, key: Option<&Secret>, fallback: &[&str]) -> TestResult {
    let fallback: Vec<String> = fallback.iter().map(|model| (*model).to_owned()).collect();
    let client = match client(None, TEST_TIMEOUT) {
        Ok(client) => client,
        Err(error) => {
            return TestResult {
                ok: false,
                anthropic_models: probe.anthropic_url.map(|_| fallback.clone()).unwrap_or_default(),
                responses_models: probe.responses_url.map(|_| fallback.clone()).unwrap_or_default(),
                error: Some(error),
            }
        }
    };
    let (anthropic, responses) = std::thread::scope(|scope| {
        let anthropic = probe.anthropic_url.map(|base| {
            let client = &client;
            scope.spawn(move || list(client, base, Side::Anthropic, key, probe.key_header, probe.headers))
        });
        let responses = probe
            .responses_url
            .map(|base| list(&client, base, Side::Responses, key, KeyHeader::Bearer, probe.headers));
        let anthropic = anthropic.map(|handle| handle.join().unwrap_or(Err("providerNoList")));
        (anthropic, responses)
    });
    let outcomes = [&anthropic, &responses];
    let errors: Vec<&'static str> = outcomes.iter().filter_map(|outcome| outcome.as_ref()?.as_ref().err().copied()).collect();
    let listed = outcomes.iter().any(|outcome| matches!(outcome, Some(Ok(_))));
    let rejected = errors.contains(&"providerKeyRejected");
    let ok = listed && !rejected;
    // The most telling error first: a refused key, then no answer, then no list.
    let error = (!ok).then(|| {
        ["providerKeyRejected", "providerTimeout", "providerUnreachable", "providerClientFailed", "providerUrlInvalid", "providerUrlNotLocal"]
            .into_iter()
            .find(|code| errors.contains(code))
            .unwrap_or("providerNoList")
    });
    let side = |outcome: Option<Result<Vec<String>, &'static str>>| match outcome {
        Some(Ok(models)) if ok => models,
        Some(_) => fallback.clone(),
        None => Vec::new(),
    };
    TestResult { ok, anthropic_models: side(anthropic), responses_models: side(responses), error }
}

/// Reads every page of a list, up to `MAX_PAGES` pages, `MAX_MODELS` ids, and `LIST_DEADLINE` in all.
/// A later page that fails keeps the ids already read.
fn list(
    client: &Client,
    base: &str,
    side: Side,
    key: Option<&Secret>,
    style: KeyHeader,
    headers: &[(String, String)],
) -> Result<Vec<String>, &'static str> {
    let path = match side {
        Side::Anthropic => "/v1/models",
        Side::Responses => "/models",
    };
    let first = target(base, path, None)?;
    let started = Instant::now();
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    let mut url = first.clone();
    if side == Side::Anthropic {
        url.query_pairs_mut().append_pair("limit", ANTHROPIC_PAGE);
    }
    for page in 0..MAX_PAGES {
        let body = match fetch(client, url.clone(), side, key, style, headers) {
            Ok(body) => body,
            Err(error) if page == 0 => return Err(error),
            Err(_) => break,
        };
        let Some(list) = read_page(&body) else {
            if page == 0 {
                return Err("providerNoList");
            }
            break;
        };
        for id in list.ids {
            if ids.len() >= MAX_MODELS {
                break;
            }
            if seen.insert(id.clone()) {
                ids.push(id);
            }
        }
        if ids.len() >= MAX_MODELS || started.elapsed() >= LIST_DEADLINE {
            break;
        }
        let Some(next) = next_page(&first, &url, side, &list.next) else { break };
        url = next;
    }
    Ok(ids)
}

fn fetch(
    client: &Client,
    url: Url,
    side: Side,
    key: Option<&Secret>,
    style: KeyHeader,
    headers: &[(String, String)],
) -> Result<Vec<u8>, &'static str> {
    let mut request = client.get(url);
    if side == Side::Anthropic {
        request = request.header("anthropic-version", "2023-06-01");
    }
    for (name, value) in headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let response = authorize(request, key, style).send().map_err(|error| {
        if error.is_timeout() {
            "providerTimeout"
        } else {
            "providerUnreachable"
        }
    })?;
    match response.status().as_u16() {
        401 | 403 => return Err("providerKeyRejected"),
        200..=299 => {}
        _ => return Err("providerNoList"),
    }
    if response.content_length().is_some_and(|length| length > MAX_LIST) {
        return Err("providerNoList");
    }
    let mut body = Vec::new();
    use std::io::Read;
    response
        .take(MAX_LIST + 1)
        .read_to_end(&mut body)
        .map_err(|_| "providerTimeout")?;
    if body.len() as u64 > MAX_LIST {
        return Err("providerNoList");
    }
    Ok(body)
}

/// How a page says that more follow.
#[derive(Debug, Default, PartialEq)]
enum Next {
    #[default]
    None,
    /// `has_more` with `last_id`, as Anthropic and OpenAI page.
    After(String),
    /// A `links.next` address, followed only on the same address as the first page.
    Link(String),
}

struct Page {
    ids: Vec<String>,
    next: Next,
}

/// The ids of a model list in any of its shapes: `{"data": [{"id": …}]}`, `{"models": [{"name": …}]}`, or
/// Codex's own `ModelsResponse`, `{"models": [{"slug": …}]}`, which Vercel's Codex address serves.
/// Ids that would not pass as a saved model are left out.
fn read_page(body: &[u8]) -> Option<Page> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let entries = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(serde_json::Value::as_array)?;
    let ids = entries
        .iter()
        .filter_map(|entry| entry.get("id").or_else(|| entry.get("slug")).or_else(|| entry.get("name")))
        .filter_map(serde_json::Value::as_str)
        .filter(|id| !id.is_empty() && check_model(id).is_ok())
        .map(str::to_owned)
        .collect();
    let more = value.get("has_more").and_then(serde_json::Value::as_bool) == Some(true);
    let last = value.get("last_id").and_then(serde_json::Value::as_str).filter(|id| !id.is_empty());
    let link = value.pointer("/links/next").and_then(serde_json::Value::as_str).filter(|link| !link.is_empty());
    let next = match (more, last, link) {
        (true, Some(last), _) => Next::After(last.to_owned()),
        (_, _, Some(link)) => Next::Link(link.to_owned()),
        _ => Next::None,
    };
    Some(Page { ids, next })
}

/// The address of the next page. A link that leaves the first page's address is not followed, so the
/// key never goes anywhere else.
fn next_page(first: &Url, current: &Url, side: Side, next: &Next) -> Option<Url> {
    match next {
        Next::None => None,
        Next::After(last) => {
            let mut url = first.clone();
            {
                let mut query = url.query_pairs_mut();
                match side {
                    Side::Anthropic => query.append_pair("limit", ANTHROPIC_PAGE).append_pair("after_id", last),
                    Side::Responses => query.append_pair("after", last),
                };
            }
            (url != *current).then_some(url)
        }
        Next::Link(link) => {
            let url = current.join(link).ok()?;
            let same = url.scheme() == first.scheme()
                && url.host_str() == first.host_str()
                && url.port_or_known_default() == first.port_or_known_default()
                && url.path() == first.path()
                && url.username().is_empty()
                && url.password().is_none();
            (same && url != *current).then_some(url)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    /// Answers one request with `reply` and gives back the head it received.
    fn upstream(reply: &'static str) -> (String, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut data = Vec::new();
            let mut chunk = [0; 4096];
            while !data.windows(4).any(|window| window == b"\r\n\r\n") {
                let read = stream.read(&mut chunk).unwrap();
                data.extend_from_slice(&chunk[..read]);
            }
            stream.write_all(reply.as_bytes()).unwrap();
            String::from_utf8(data).unwrap()
        });
        (base, handle)
    }

    fn reply(status: &str, body: &str) -> &'static str {
        Box::leak(
            format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
                .into_boxed_str(),
        )
    }

    fn probe(anthropic: Option<&str>, responses: Option<&str>) -> Probe<'static> {
        Probe {
            anthropic_url: anthropic.map(|url| &*Box::leak(url.to_owned().into_boxed_str())),
            responses_url: responses.map(|url| &*Box::leak(url.to_owned().into_boxed_str())),
            key_header: KeyHeader::XApiKey,
            headers: &[],
        }
    }

    /// Answers one request per reply, in order, and gives back the heads it received. After the last
    /// reply it waits a moment and says whether one more request came.
    fn pages(replies: Vec<String>) -> (String, thread::JoinHandle<(Vec<String>, bool)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let handle = thread::spawn(move || {
            let mut heads = Vec::new();
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut data = Vec::new();
                let mut chunk = [0; 4096];
                while !data.windows(4).any(|window| window == b"\r\n\r\n") {
                    let read = stream.read(&mut chunk).unwrap();
                    data.extend_from_slice(&chunk[..read]);
                }
                stream.write_all(reply.as_bytes()).unwrap();
                heads.push(String::from_utf8(data).unwrap());
            }
            listener.set_nonblocking(true).unwrap();
            thread::sleep(Duration::from_millis(300));
            (heads, listener.accept().is_ok())
        });
        (base, handle)
    }

    fn page(ids: &[&str], tail: &str) -> String {
        let data: Vec<String> = ids.iter().map(|id| format!(r#"{{"id":"{id}"}}"#)).collect();
        reply("200 OK", &format!(r#"{{"data":[{}]{tail}}}"#, data.join(","))).to_owned()
    }

    #[test]
    fn a_test_lists_models_and_sends_the_key_in_the_chosen_header() {
        let (base, seen) = upstream(reply("200 OK", r#"{"data":[{"id":"kimi-k3"},{"id":"bad id"},{"id":"kimi-k2"}]}"#));
        let key = Secret::new(b"sk-real".to_vec());
        let result = test(&probe(Some(&base), None), Some(&key), &["fallback"]);
        assert_eq!(
            result,
            TestResult { ok: true, anthropic_models: vec!["kimi-k3".into(), "kimi-k2".into()], responses_models: vec![], error: None }
        );
        let head = seen.join().unwrap().to_ascii_lowercase();
        assert!(head.starts_with("get /v1/models?limit=1000 http/1.1"), "{head}");
        assert!(head.contains("x-api-key: sk-real"));
        assert!(head.contains("anthropic-version: 2023-06-01"));
        assert!(!head.contains("authorization"));
    }

    #[test]
    fn a_rejected_key_is_coded_and_the_template_list_comes_back() {
        let (base, _seen) = upstream(reply("401 Unauthorized", r#"{"error":"echo: sk-real-key"}"#));
        let result = test(&probe(None, Some(&base)), Some(&Secret::new(b"sk-real-key".to_vec())), &["kimi-k3"]);
        assert_eq!(
            result,
            TestResult { ok: false, anthropic_models: vec![], responses_models: vec!["kimi-k3".into()], error: Some("providerKeyRejected") }
        );
        assert!(!serde_json::to_string(&result).unwrap().contains("sk-real"));
    }

    #[test]
    fn each_side_lists_on_its_own_and_a_closed_port_is_unreachable() {
        let (anthropic, _a) = upstream(reply("404 Not Found", ""));
        let (responses, seen) = upstream(reply("200 OK", r#"{"data":[{"id":"qwen3.5"}]}"#));
        let result = test(&probe(Some(&anthropic), Some(&format!("{responses}/v1"))), None, &["template-model"]);
        assert!(result.ok);
        assert_eq!(result.anthropic_models, ["template-model"]);
        assert_eq!(result.responses_models, ["qwen3.5"]);
        let head = seen.join().unwrap().to_ascii_lowercase();
        assert!(head.starts_with("get /v1/models http/1.1"), "{head}");
        assert!(!head.contains("anthropic-version"), "the Responses side asks for its own list: {head}");

        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", closed.local_addr().unwrap().port());
        drop(closed);
        assert_eq!(test(&probe(Some(&base), None), None, &[]).error, Some("providerUnreachable"));
    }

    #[test]
    fn claude_code_and_codex_get_separate_lists() {
        let (anthropic, _a) = upstream(reply("200 OK", r#"{"data":[{"id":"anthropic/upstage/solar[1m]"}],"has_more":false}"#));
        let (responses, _r) = upstream(reply("200 OK", r#"{"data":[{"id":"upstage/solar"}],"total_count":1,"links":{"next":null}}"#));
        let key = Secret::new(b"sk-or-secret".to_vec());
        let result = test(&probe(Some(&anthropic), Some(&format!("{responses}/v1"))), Some(&key), &[]);
        assert_eq!(result.anthropic_models, ["anthropic/upstage/solar[1m]"]);
        assert_eq!(result.responses_models, ["upstage/solar"]);
        assert!(!serde_json::to_string(&result).unwrap().contains("sk-or"));
    }

    #[test]
    fn the_anthropic_list_follows_its_pages_and_drops_repeats() {
        let (base, seen) = pages(vec![
            page(&["a", "b"], r#","has_more":true,"first_id":"a","last_id":"b""#),
            page(&["b", "c"], r#","has_more":false,"first_id":"b","last_id":"c""#),
        ]);
        let result = test(&probe(Some(&base), None), Some(&Secret::new(b"sk-real".to_vec())), &[]);
        assert_eq!(result.anthropic_models, ["a", "b", "c"]);
        let (heads, extra) = seen.join().unwrap();
        assert!(heads[1].starts_with("GET /v1/models?limit=1000&after_id=b HTTP/1.1"), "{}", heads[1]);
        assert!(!extra);
        assert!(!serde_json::to_string(&result).unwrap().contains("sk-real"));
    }

    #[test]
    fn paging_stops_at_five_pages_and_at_the_id_cap() {
        let replies = (0..5).map(|n| page(&[&format!("m{n}")], &format!(r#","has_more":true,"last_id":"m{n}""#))).collect();
        let (base, seen) = pages(replies);
        let result = test(&probe(Some(&base), None), None, &[]);
        assert_eq!(result.anthropic_models, ["m0", "m1", "m2", "m3", "m4"]);
        let (_, extra) = seen.join().unwrap();
        assert!(!extra, "no sixth page");

        let many: Vec<String> = (0..MAX_MODELS + 1).map(|n| format!("m{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let (base, seen) = pages(vec![page(&many, r#","has_more":true,"last_id":"m5000""#)]);
        let result = test(&probe(Some(&base), None), None, &[]);
        assert_eq!(result.anthropic_models.len(), MAX_MODELS);
        assert!(!seen.join().unwrap().1, "no page after the cap");
    }

    #[test]
    fn a_next_link_is_followed_only_on_the_same_address() {
        let (other, _never) = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            (port, listener)
        };
        let (base, seen) = pages(vec![
            page(&["x"], r#","links":{"next":"/v1/models?page=2"}"#),
            page(&["y"], &format!(r#","links":{{"next":"http://127.0.0.1:{other}/v1/models"}}"#)),
        ]);
        let result = test(&probe(None, Some(&format!("{base}/v1"))), Some(&Secret::new(b"sk-real".to_vec())), &[]);
        assert_eq!(result.responses_models, ["x", "y"]);
        let (heads, extra) = seen.join().unwrap();
        assert!(heads[1].starts_with("GET /v1/models?page=2 HTTP/1.1"), "{}", heads[1]);
        assert!(!extra);
        assert!(_never.accept().is_err(), "the foreign address got no connection");
    }

    #[test]
    fn a_failed_later_page_keeps_the_ids_already_read() {
        let (base, _seen) = pages(vec![
            page(&["a"], r#","has_more":true,"last_id":"a""#),
            reply("500 Internal Server Error", "").to_owned(),
        ]);
        let result = test(&probe(Some(&base), None), None, &[]);
        assert!(result.ok);
        assert_eq!(result.anthropic_models, ["a"]);
    }

    #[test]
    fn a_redirect_is_not_followed() {
        let (second, _never) = {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            (port, listener)
        };
        let reply: &'static str = Box::leak(
            format!("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{second}/v1/models\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .into_boxed_str(),
        );
        let (base, _seen) = upstream(reply);
        let result = test(&probe(Some(&base), None), Some(&Secret::new(b"sk-real".to_vec())), &[]);
        assert_eq!(result.error, Some("providerNoList"));
        assert!(_never.accept().is_err(), "the redirect target got no connection");
    }

    #[test]
    fn plain_http_reaches_only_this_machine() {
        assert!(target("http://127.0.0.1:11434", "/v1/models", None).is_ok());
        assert_eq!(target("http://10.0.0.1", "/v1/models", None).err(), Some("providerUrlNotLocal"));
        assert_eq!(
            target("https://api.example.com/anthropic", "/v1/messages", Some("beta=true")).unwrap().as_str(),
            "https://api.example.com/anthropic/v1/messages?beta=true"
        );
    }

    #[test]
    fn model_lists_in_both_shapes_are_read() {
        assert_eq!(read_page(br#"{"models":[{"name":"llama3"}]}"#).map(|page| page.ids), Some(vec!["llama3".into()]));
        // Codex's `ModelsResponse`, as https://ai-gateway.vercel.sh/codex/v1/models answers it.
        let codex = br#"{"models":[{"slug":"openai/gpt-6-astra","display_name":"GPT 6 Astra"},{"slug":"zai/glm-5.4"}]}"#;
        assert_eq!(read_page(codex).map(|page| page.ids), Some(vec!["openai/gpt-6-astra".into(), "zai/glm-5.4".into()]));
        assert!(read_page(b"not json").is_none());
    }
}
