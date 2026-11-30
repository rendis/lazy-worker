//! The calls of the engine to a service, over HTTPS from this app (`upstream::client`: TLS always checked, no redirect, no
//! proxy from the environment, plain HTTP to this machine only). Three wires:
//!
//! - Chat Completions (`POST {base}/chat/completions`): every OpenAI-compatible server (OpenRouter, Kimi, GLM, DeepSeek,
//!   Gemini's compatible endpoint, Ollama, LM Studio, ...) and GitHub Copilot. The address is the `responses_url` of the
//!   server in Proxy, which is the same `/v1` base. OpenAI's own API takes `max_completion_tokens`.
//! - Messages (`POST {base}/v1/messages`): a server that has only an Anthropic side, such as Anthropic's own API.
//! - Responses over a stream (`POST /responses` of the ChatGPT backend that Codex uses): ChatGPT with a plan. It needs
//!   `instructions`, `store: false` and `stream: true`, and `input` as a list of messages (LiteLLM's ChatGPT provider docs).
//!
//! The length of an answer: a thinking model spends the same bound on its thoughts and its text, so a service gets a
//! larger bound than the local model (`Chat::cap`), or none where the field is optional and the model's own limit applies.
//! A stop at that bound is `TRUNCATED`, never an empty answer.
//!
//! An answer that must be JSON asks for it through the structured outputs that OpenAI, OpenRouter, Gemini
//! (`response_format` with a JSON schema) and Anthropic (`output_config.format`) document. A server that refuses the field
//! (HTTP 400) is asked again without it, and the tolerant parser of the summary stays the fallback.
//!
//! An error is a code of ours, never the provider's text. No header, body or key goes to a log.

use super::{
    plans::Plans, Prompt, Writer, BUSY, FAILED, FORBIDDEN, KEY_REJECTED, NO_SERVER, REMOTE_BUDGET, SIGNED_OUT, TIMEOUT, TOO_LONG, TRUNCATED, UNREACHABLE,
};
use crate::{
    meetings::settings::Plan,
    platform::{Code, Secret},
    providers::{upstream_client, upstream_target, EngineRoute, KeyHeader, ProviderServer},
};
use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    header::HeaderValue,
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read},
    sync::Arc,
    time::Duration,
};

/// A long summary on a slow server. The call stops after this.
const TIMEOUT_CALL: Duration = Duration::from_secs(600);
const MAX_BODY: u64 = 4 * 1024 * 1024;
/// The most text an answer may hold. A longer one is a server that does not stop.
const MAX_TEXT: usize = 256 * 1024;
/// How much of an error body is read to tell a too long prompt from another refusal.
const MAX_ERROR: u64 = 64 * 1024;

/// The bound of an answer where the field is required or the server is unknown: it holds the thoughts of a thinking model
/// and the text. 8192 is the most that the smallest of the servers of the templates (DeepSeek chat) accepts.
const CAP_DEFAULT: u32 = 8192;
/// Anthropic's models take 128 K of output, and a request of this size still needs no stream.
const CAP_ANTHROPIC: u32 = 16_000;
/// The schema is named for the servers that ask a name.
const SCHEMA_NAME: &str = "meeting_summary";
/// A request that the server refused with HTTP 400 for another reason than a long prompt. Never leaves this module.
const BAD_REQUEST: Code = "meetingsEngineBadRequest";

pub const CHATGPT_API: &str = "https://chatgpt.com/backend-api/codex";
/// What LiteLLM's ChatGPT provider sends, which the backend of the Codex client accepts.
const CHATGPT_ORIGINATOR: &str = "codex_cli_rs";
const CHATGPT_AGENT: &str = "codex_cli_rs/0.0.0 (Unknown 0; unknown) unknown";
/// Read 2026-11-29 on https://docs.litellm.ai/docs/providers/chatgpt. A plan may not offer it: the call then fails with
/// `meetingsEngineFailed`.
pub const CHATGPT_MODEL: &str = "gpt-6.1-sol";
/// Read 2026-11-29 on https://docs.litellm.ai/docs/providers/github_copilot (served on Chat Completions).
pub const COPILOT_MODEL: &str = "claude-sonnet-5.5";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Chatgpt,
    Copilot,
}

enum Wire {
    /// Chat Completions, with the name of the field that bounds the answer.
    Chat(&'static str),
    Messages,
    /// The ChatGPT backend of Codex.
    Responses,
}

enum Auth {
    None,
    Key(Secret, KeyHeader),
    Plan(Arc<Plans>, Plan),
}

pub struct Chat {
    wire: Wire,
    base: String,
    model: String,
    auth: Auth,
    /// The headers the person saved on the server. Not secret, and never a key.
    headers: Vec<(String, String)>,
    /// Keeps the way out through another device open while this engine lives.
    route: Option<EngineRoute>,
    /// The bound of an answer, which the prompt's own bound never lowers. `None` leaves it to the model (the field is optional).
    cap: Option<u32>,
    /// The service documents structured outputs.
    structured: bool,
    anthropic_version: &'static str,
}

impl Chat {
    /// A provider server of Proxy: Chat Completions at its Responses address, or Messages when it has only an Anthropic one.
    pub fn provider(server: &ProviderServer, model: &str, key: Option<Secret>, route: Option<EngineRoute>) -> Result<Self, Code> {
        let (wire, base) = match (&server.responses_url, &server.anthropic_url) {
            (Some(url), _) => (Wire::Chat(if server.template == "openai" { "max_completion_tokens" } else { "max_tokens" }), url.clone()),
            (None, Some(url)) => (Wire::Messages, url.clone()),
            (None, None) => return Err(NO_SERVER),
        };
        let template = server.template.as_str();
        // OpenAI, Gemini and OpenRouter take no bound: the model's own limit holds, thoughts included.
        let documented = matches!((&wire, template), (Wire::Chat(_), "openai" | "gemini" | "openrouter") | (Wire::Messages, "anthropic"));
        let cap = match (&wire, template) {
            (Wire::Chat(_), "openai" | "gemini" | "openrouter") => None,
            (Wire::Messages, "anthropic") => Some(CAP_ANTHROPIC),
            _ => Some(CAP_DEFAULT),
        };
        let auth = match key {
            Some(key) => Auth::Key(key, server.key_header),
            None => Auth::None,
        };
        let headers = server.extra_headers.iter().map(|header| (header.name.clone(), header.value.clone())).collect();
        // The newer version is the one that the structured outputs page documents; other servers may know only the first.
        let anthropic_version = if template == "anthropic" { "2026-10-21" } else { "2023-06-01" };
        Ok(Self { wire, base, model: model.to_owned(), auth, headers, route, cap, structured: documented, anthropic_version })
    }

    pub fn plan(plans: Arc<Plans>, plan: Plan, place: Place, route: Option<EngineRoute>) -> Self {
        let (wire, base, model) = match place {
            Place::Chatgpt => (Wire::Responses, plans.chatgpt_api(), CHATGPT_MODEL),
            // The address of a Copilot account is asked once, on the first call (`Plans::copilot_base`).
            Place::Copilot => (Wire::Chat("max_tokens"), String::new(), COPILOT_MODEL),
        };
        let cap = matches!(wire, Wire::Chat(_)).then_some(CAP_DEFAULT);
        Self { wire, base, model: model.to_owned(), auth: Auth::Plan(plans, plan), headers: Vec::new(), route, cap, structured: false, anthropic_version: "2023-06-01" }
    }

    /// The bound to send: the larger of the cap and the prompt's own.
    fn bound(&self, prompt: &Prompt) -> Option<u32> {
        self.cap.map(|cap| cap.max(prompt.max_tokens))
    }

    /// `used` gets the access token that went into the request, so a refusal renews that one and no other.
    fn attempt(&self, client: &Client, prompt: &Prompt, schema: Option<&Value>, used: &mut Option<String>) -> Result<String, Code> {
        let user = prompt.user_text();
        let bound = self.bound(prompt);
        let (path, mut body) = match &self.wire {
            Wire::Chat(_) => (
                "/chat/completions",
                json!({
                    "model": self.model,
                    "messages": [{"role": "system", "content": prompt.system}, {"role": "user", "content": user}],
                    "stream": false,
                }),
            ),
            Wire::Messages => (
                "/v1/messages",
                json!({
                    "model": self.model,
                    "system": prompt.system,
                    "messages": [{"role": "user", "content": user}],
                }),
            ),
            Wire::Responses => (
                "/responses",
                json!({
                    "model": self.model,
                    "instructions": prompt.system,
                    "input": [{"type": "message", "role": "user", "content": [{"type": "input_text", "text": user}]}],
                    "store": false,
                    "stream": true,
                }),
            ),
        };
        match &self.wire {
            Wire::Chat(field) => {
                if let Some(bound) = bound {
                    body[*field] = json!(bound);
                }
                if let Some(schema) = schema {
                    body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": SCHEMA_NAME, "strict": true, "schema": schema}});
                }
            }
            Wire::Messages => {
                body["max_tokens"] = json!(bound.unwrap_or(CAP_DEFAULT));
                if let Some(schema) = schema {
                    body["output_config"] = json!({"format": {"type": "json_schema", "schema": schema}});
                }
            }
            Wire::Responses => {}
        }
        let base = match &self.auth {
            Auth::Plan(plans, _) if self.base.is_empty() => plans.copilot_base(client)?,
            _ => self.base.clone(),
        };
        let url = upstream_target(&base, path, None).map_err(|_| NO_SERVER)?;
        let mut request = client.post(url).header("content-type", "application/json").json(&body);
        for (name, value) in &self.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        request = self.authorize(request, used)?;
        let response = request.send().map_err(|error| if error.is_timeout() { TIMEOUT } else { UNREACHABLE })?;
        let response = check_status(response)?;
        let text = match &self.wire {
            Wire::Responses => read_stream(response)?,
            wire => {
                let body = read_body(response)?;
                if let Some(code) = stopped(&body, matches!(wire, Wire::Messages)) {
                    return Err(code);
                }
                match wire {
                    Wire::Messages => messages_text(&body),
                    _ => completions_text(&body),
                }
                .ok_or(FAILED)?
            }
        };
        if text.trim().is_empty() || text.len() > MAX_TEXT {
            return Err(FAILED);
        }
        Ok(text)
    }

    fn authorize(&self, request: RequestBuilder, used: &mut Option<String>) -> Result<RequestBuilder, Code> {
        let sensitive = |value: String| {
            let mut value = HeaderValue::from_str(&value).map_err(|_| KEY_REJECTED)?;
            value.set_sensitive(true);
            Ok::<_, Code>(value)
        };
        Ok(match &self.auth {
            Auth::None => request,
            Auth::Key(key, style) => {
                let key = std::str::from_utf8(key).map_err(|_| KEY_REJECTED)?;
                let request = if self.is_messages() { request.header("anthropic-version", self.anthropic_version) } else { request };
                match style {
                    KeyHeader::Bearer => request.header("authorization", sensitive(format!("Bearer {key}"))?),
                    KeyHeader::XApiKey => request.header("x-api-key", sensitive(key.to_owned())?),
                }
            }
            Auth::Plan(plans, plan) => {
                let token = plans.token(*plan)?;
                *used = Some(token.bearer().to_owned());
                let request = request.header("authorization", sensitive(format!("Bearer {}", token.bearer()))?);
                match plan {
                    Plan::Chatgpt => {
                        let request = request.header("accept", "text/event-stream").header("originator", CHATGPT_ORIGINATOR).header("user-agent", CHATGPT_AGENT);
                        match token.account_id() {
                            Some(account) => request.header("chatgpt-account-id", account),
                            None => request,
                        }
                    }
                    // Headers that LiteLLM sends for a custom GitHub App (read 2026-11-29, docs.litellm.ai/docs/providers/github_copilot).
                    Plan::Copilot => request
                        .header("copilot-integration-id", "copilot-developer-cli")
                        .header("editor-version", "vscode/1.95.0")
                        .header("editor-plugin-version", "copilot-chat/0.26.7")
                        .header("user-agent", "GitHubCopilotChat/0.26.7")
                        .header("openai-intent", "conversation-panel")
                        .header("x-initiator", "user")
                        .header("x-github-api-version", "2025-04-01"),
                }
            }
        })
    }

    fn is_messages(&self) -> bool {
        matches!(self.wire, Wire::Messages)
    }

    /// One call, and when a server refuses the structured field (HTTP 400), the same call without it.
    fn call(&self, client: &Client, prompt: &Prompt, used: &mut Option<String>) -> Result<String, Code> {
        let schema = prompt.schema.as_ref().filter(|_| self.structured);
        let result = match self.attempt(client, prompt, schema, used) {
            Err(BAD_REQUEST) if schema.is_some() => self.attempt(client, prompt, None, used),
            result => result,
        };
        result.map_err(|code| if code == BAD_REQUEST { FAILED } else { code })
    }
}

impl Writer for Chat {
    fn complete(&self, prompt: &Prompt) -> Result<String, Code> {
        let client = upstream_client(self.route.as_ref().map(EngineRoute::proxy), TIMEOUT_CALL).map_err(|_| FAILED)?;
        let mut used = None;
        match self.call(&client, prompt, &mut used) {
            // A token that the service refuses (HTTP 401) may only be old: renew it once, and ask again. Only the token that
            // was refused is renewed; a call that renewed it meanwhile is not repeated.
            Err(KEY_REJECTED) => match &self.auth {
                Auth::Plan(plans, plan) => {
                    plans.refresh(*plan, used.as_deref())?;
                    self.call(&client, prompt, &mut used).map_err(|code| if code == KEY_REJECTED { SIGNED_OUT } else { code })
                }
                _ => Err(KEY_REJECTED),
            },
            result => result,
        }
    }

    fn budget(&self) -> usize {
        REMOTE_BUDGET
    }
}

/// A status as a code of ours. Only 401 says the key or token is not valid; 403 says the account may not do this, and it
/// leaves the sign-in as it is.
fn check_status(response: Response) -> Result<Response, Code> {
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 => Err(KEY_REJECTED),
        403 => Err(FORBIDDEN),
        408 | 504 => Err(TIMEOUT),
        413 => Err(TOO_LONG),
        // OpenAI, Anthropic and OpenRouter refuse an over-long prompt with 400.
        400 => {
            let mut body = Vec::new();
            let _ = response.take(MAX_ERROR).read_to_end(&mut body);
            Err(if names_context_limit(&body) { TOO_LONG } else { BAD_REQUEST })
        }
        429 | 503 | 529 => Err(BUSY),
        _ => Err(FAILED),
    }
}

/// Whether an error body says that the prompt does not fit the window. Only looked at, never kept or logged.
fn names_context_limit(body: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return false };
    let error = value.get("error").unwrap_or(&value);
    if error.get("code").and_then(Value::as_str) == Some("context_length_exceeded") {
        return true;
    }
    let message = error.get("message").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    ["context length", "context window", "prompt is too long", "too many tokens"].iter().any(|phrase| message.contains(phrase))
}

/// Why an answer that came with status 200 stopped, when it stopped for a reason that is no answer.
fn stopped(body: &[u8], messages: bool) -> Option<Code> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let reason = if messages { value.get("stop_reason") } else { value.pointer("/choices/0/finish_reason") }?.as_str()?;
    match reason {
        "length" | "max_tokens" => Some(TRUNCATED),
        "model_context_window_exceeded" => Some(TOO_LONG),
        _ => None,
    }
}

fn read_body(response: Response) -> Result<Vec<u8>, Code> {
    let mut body = Vec::new();
    response.take(MAX_BODY + 1).read_to_end(&mut body).map_err(|_| TIMEOUT)?;
    if body.len() as u64 > MAX_BODY { Err(FAILED) } else { Ok(body) }
}

/// The text of a Chat Completions answer: `choices[0].message.content`, a string or a list of text parts.
pub fn completions_text(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let content = value.pointer("/choices/0/message/content")?;
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(parts) => Some(parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str)).collect()),
        _ => None,
    }
}

/// The text blocks of a Messages answer.
pub fn messages_text(body: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(body).ok()?;
    let blocks = value.get("content")?.as_array()?;
    Some(blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("text")).filter_map(|block| block.get("text").and_then(Value::as_str)).collect())
}

/// The text of a Responses stream: the `delta` of each `response.output_text.delta` event, until `response.completed`.
/// A stream with no delta gives the text of the completed response. A failed response, or a stream that ends before it
/// completes, is an error.
fn read_stream(response: Response) -> Result<String, Code> {
    stream_text(BufReader::new(response.take(MAX_BODY)))
}

pub fn stream_text(reader: impl BufRead) -> Result<String, Code> {
    let mut text = String::new();
    let mut done = false;
    for line in reader.lines() {
        let line = line.map_err(|_| TIMEOUT)?;
        let Some(data) = line.strip_prefix("data:") else { continue };
        let Ok(event) = serde_json::from_str::<Value>(data.trim()) else { continue };
        match event.get("type").and_then(Value::as_str) {
            Some("response.output_text.delta") => {
                if let Some(delta) = event.get("delta").and_then(Value::as_str) {
                    text.push_str(delta);
                    if text.len() > MAX_TEXT {
                        return Err(FAILED);
                    }
                }
            }
            Some("response.completed") => {
                if text.is_empty() {
                    text = completed_text(&event);
                }
                done = true;
                break;
            }
            Some("response.incomplete") => {
                let reason = event.pointer("/response/incomplete_details/reason").and_then(Value::as_str);
                return Err(if reason == Some("max_output_tokens") { TRUNCATED } else { FAILED });
            }
            Some("response.failed" | "error") => return Err(FAILED),
            _ => {}
        }
    }
    if done { Ok(text) } else { Err(FAILED) }
}

/// The text of the finished response: the `output_text` parts of its `message` items.
fn completed_text(event: &Value) -> String {
    let Some(items) = event.pointer("/response/output").and_then(Value::as_array) else { return String::new() };
    items
        .iter()
        .filter_map(|item| item.get("content").and_then(Value::as_array))
        .flatten()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("output_text"))
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_of_each_wire_is_read_and_a_wrong_shape_is_refused() {
        assert_eq!(completions_text(br#"{"choices":[{"message":{"content":"hola"}}]}"#).as_deref(), Some("hola"));
        assert_eq!(completions_text(br#"{"choices":[{"message":{"content":[{"type":"text","text":"a"},{"text":"b"}]}}]}"#).as_deref(), Some("ab"));
        assert_eq!(completions_text(br#"{"choices":[]}"#), None);
        assert_eq!(messages_text(br#"{"content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"hi"}]}"#).as_deref(), Some("hi"));
        assert_eq!(messages_text(b"not json"), None);
    }

    #[test]
    fn a_stream_gives_its_deltas_and_only_when_it_completes() {
        let ok = "event: x\ndata: {\"type\":\"response.created\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"Ho\"}\n\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"la\"}\n\ndata: {\"type\":\"response.completed\"}\n";
        assert_eq!(stream_text(ok.as_bytes()).as_deref(), Ok("Hola"));
        let cut = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Ho\"}\n";
        assert_eq!(stream_text(cut.as_bytes()), Err(FAILED));
        let failed = "data: {\"type\":\"response.failed\"}\n";
        assert_eq!(stream_text(failed.as_bytes()), Err(FAILED));
        // A stream with no delta gives the text of the completed response. One cut at its bound says so.
        let whole = "data: {\"type\":\"response.completed\",\"response\":{\"output\":[{\"type\":\"reasoning\"},{\"type\":\"message\",\"content\":[{\"type\":\"output_text\",\"text\":\"Hola\"}]}]}}\n";
        assert_eq!(stream_text(whole.as_bytes()).as_deref(), Ok("Hola"));
        let short = "data: {\"type\":\"response.incomplete\",\"response\":{\"incomplete_details\":{\"reason\":\"max_output_tokens\"}}}\n";
        assert_eq!(stream_text(short.as_bytes()), Err(TRUNCATED));
    }
}
