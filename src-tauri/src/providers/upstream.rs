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
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// A long answer can stream for many minutes.
pub const STREAM_TIMEOUT: Duration = Duration::from_secs(60 * 60);
const TEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_LIST: u64 = 4 * 1024 * 1024;
const MAX_MODELS: usize = 500;

/// rustls needs one crypto provider for the process. The updater installs the same one.
fn install_crypto() {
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
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    pub ok: bool,
    pub models: Vec<String>,
    /// `providerKeyRejected`, `providerUnreachable`, `providerTimeout`, `providerNoList`.
    pub error: Option<&'static str>,
}

/// Where a Test asks for the model list, and how it sends the key.
pub struct Probe<'a> {
    pub anthropic_url: Option<&'a str>,
    pub responses_url: Option<&'a str>,
    pub key_header: KeyHeader,
    pub headers: &'a [(String, String)],
}

/// Asks the provider for its models. Anthropic side first, as `GET /v1/models`. The Responses side,
/// as `GET /models` with Bearer, when there is no Anthropic side or it gave no list.
pub fn test(probe: &Probe, key: Option<&Secret>, fallback: &[&str]) -> TestResult {
    let client = match client(None, TEST_TIMEOUT) {
        Ok(client) => client,
        Err(error) => return failed(error, fallback),
    };
    let mut outcome = Err("providerNoList");
    if let Some(base) = probe.anthropic_url {
        outcome = list(&client, base, "/v1/models", key, probe.key_header, probe.headers);
    }
    if let (Err("providerNoList"), Some(base)) = (&outcome, probe.responses_url) {
        outcome = list(&client, base, "/models", key, KeyHeader::Bearer, probe.headers);
    }
    match outcome {
        Ok(models) => TestResult { ok: true, models, error: None },
        Err(error) => failed(error, fallback),
    }
}

fn failed(error: &'static str, fallback: &[&str]) -> TestResult {
    TestResult {
        ok: false,
        models: fallback.iter().map(|model| (*model).to_owned()).collect(),
        error: Some(error),
    }
}

fn list(
    client: &Client,
    base: &str,
    path: &str,
    key: Option<&Secret>,
    style: KeyHeader,
    headers: &[(String, String)],
) -> Result<Vec<String>, &'static str> {
    let url = target(base, path, None)?;
    let mut request = client.get(url).header("anthropic-version", "2023-06-01");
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
    model_ids(&body).ok_or("providerNoList")
}

/// The ids of a model list in either shape: `{"data": [{"id": …}]}` or `{"models": [{"name": …}]}`.
/// Ids that would not pass as a saved model are left out.
fn model_ids(body: &[u8]) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let entries = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(serde_json::Value::as_array)?;
    let mut ids: Vec<String> = entries
        .iter()
        .filter_map(|entry| entry.get("id").or_else(|| entry.get("name")))
        .filter_map(serde_json::Value::as_str)
        .filter(|id| !id.is_empty() && check_model(id).is_ok())
        .map(str::to_owned)
        .take(MAX_MODELS)
        .collect();
    ids.dedup();
    Some(ids)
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

    #[test]
    fn a_test_lists_models_and_sends_the_key_in_the_chosen_header() {
        let (base, seen) = upstream(reply("200 OK", r#"{"data":[{"id":"kimi-k3"},{"id":"bad id"},{"id":"kimi-k2"}]}"#));
        let key = Secret::new(b"sk-real".to_vec());
        let result = test(&probe(Some(&base), None), Some(&key), &["fallback"]);
        assert_eq!(result, TestResult { ok: true, models: vec!["kimi-k3".into(), "kimi-k2".into()], error: None });
        let head = seen.join().unwrap().to_ascii_lowercase();
        assert!(head.starts_with("get /v1/models http/1.1"), "{head}");
        assert!(head.contains("x-api-key: sk-real"));
        assert!(!head.contains("authorization"));
    }

    #[test]
    fn a_rejected_key_is_coded_and_the_template_list_comes_back() {
        let (base, _seen) = upstream(reply("401 Unauthorized", r#"{"error":"echo: sk-real-key"}"#));
        let result = test(&probe(None, Some(&base)), Some(&Secret::new(b"sk-real-key".to_vec())), &["kimi-k3"]);
        assert_eq!(result, TestResult { ok: false, models: vec!["kimi-k3".into()], error: Some("providerKeyRejected") });
        assert!(!serde_json::to_string(&result).unwrap().contains("sk-real"));
    }

    #[test]
    fn no_list_falls_back_to_the_responses_side_and_a_closed_port_is_unreachable() {
        let (anthropic, _a) = upstream(reply("404 Not Found", ""));
        let (responses, seen) = upstream(reply("200 OK", r#"{"data":[{"id":"qwen3.5"}]}"#));
        let result = test(&probe(Some(&anthropic), Some(&format!("{responses}/v1"))), None, &[]);
        assert_eq!(result.models, ["qwen3.5"]);
        assert!(seen.join().unwrap().starts_with("GET /v1/models HTTP/1.1"));

        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", closed.local_addr().unwrap().port());
        drop(closed);
        assert_eq!(test(&probe(Some(&base), None), None, &[]).error, Some("providerUnreachable"));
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
        assert_eq!(model_ids(br#"{"models":[{"name":"llama3"}]}"#), Some(vec!["llama3".into()]));
        assert_eq!(model_ids(b"not json"), None);
    }
}
