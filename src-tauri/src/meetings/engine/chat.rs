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
//! An error is a code of ours, never the provider's text. No header, body or key goes to a log.

use super::{plans::Plans, Prompt, Writer, BUSY, FAILED, KEY_REJECTED, NO_SERVER, REMOTE_BUDGET, SIGNED_OUT, TIMEOUT, TOO_LONG, UNREACHABLE};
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
}

impl Chat {
    /// A provider server of Proxy: Chat Completions at its Responses address, or Messages when it has only an Anthropic one.
    pub fn provider(server: &ProviderServer, model: &str, key: Option<Secret>, route: Option<EngineRoute>) -> Result<Self, Code> {
        let (wire, base) = match (&server.responses_url, &server.anthropic_url) {
            (Some(url), _) => (Wire::Chat(if server.template == "openai" { "max_completion_tokens" } else { "max_tokens" }), url.clone()),
            (None, Some(url)) => (Wire::Messages, url.clone()),
            (None, None) => return Err(NO_SERVER),
        };
        let auth = match key {
            Some(key) => Auth::Key(key, server.key_header),
            None => Auth::None,
        };
        let headers = server.extra_headers.iter().map(|header| (header.name.clone(), header.value.clone())).collect();
        Ok(Self { wire, base, model: model.to_owned(), auth, headers, route })
    }

    pub fn plan(plans: Arc<Plans>, plan: Plan, place: Place, route: Option<EngineRoute>) -> Self {
        let (wire, base, model) = match place {
            Place::Chatgpt => (Wire::Responses, plans.chatgpt_api(), CHATGPT_MODEL),
            // The address of a Copilot account is asked once, on the first call (`Plans::copilot_base`).
            Place::Copilot => (Wire::Chat("max_tokens"), String::new(), COPILOT_MODEL),
        };
        Self { wire, base, model: model.to_owned(), auth: Auth::Plan(plans, plan), headers: Vec::new(), route }
    }

    fn attempt(&self, client: &Client, prompt: &Prompt) -> Result<String, Code> {
        let user = prompt.user_text();
        let (path, body) = match &self.wire {
            Wire::Chat(field) => (
                "/chat/completions",
                json!({
                    "model": self.model,
                    "messages": [{"role": "system", "content": prompt.system}, {"role": "user", "content": user}],
                    *field: prompt.max_tokens,
                    "stream": false,
                }),
            ),
            Wire::Messages => (
                "/v1/messages",
                json!({
                    "model": self.model,
                    "max_tokens": prompt.max_tokens,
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
        let base = match &self.auth {
            Auth::Plan(plans, _) if self.base.is_empty() => plans.copilot_base(client)?,
            _ => self.base.clone(),
        };
        let url = upstream_target(&base, path, None).map_err(|_| NO_SERVER)?;
        let mut request = client.post(url).header("content-type", "application/json").json(&body);
        for (name, value) in &self.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        request = self.authorize(request)?;
        let response = request.send().map_err(|error| if error.is_timeout() { TIMEOUT } else { UNREACHABLE })?;
        let response = check_status(response)?;
        let text = match &self.wire {
            Wire::Responses => read_stream(response)?,
            wire => {
                let body = read_body(response)?;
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

    fn authorize(&self, request: RequestBuilder) -> Result<RequestBuilder, Code> {
        let sensitive = |value: String| {
            let mut value = HeaderValue::from_str(&value).map_err(|_| KEY_REJECTED)?;
            value.set_sensitive(true);
            Ok::<_, Code>(value)
        };
        Ok(match &self.auth {
            Auth::None => request,
            Auth::Key(key, style) => {
                let key = std::str::from_utf8(key).map_err(|_| KEY_REJECTED)?;
                let request = if self.is_messages() { request.header("anthropic-version", "2023-06-01") } else { request };
                match style {
                    KeyHeader::Bearer => request.header("authorization", sensitive(format!("Bearer {key}"))?),
                    KeyHeader::XApiKey => request.header("x-api-key", sensitive(key.to_owned())?),
                }
            }
            Auth::Plan(plans, plan) => {
                let token = plans.token(*plan)?;
                let request = request.header("authorization", sensitive(format!("Bearer {}", token.bearer()))?);
                match plan {
                    Plan::Chatgpt => {
                        let request = request.header("accept", "text/event-stream").header("originator", CHATGPT_ORIGINATOR).header("user-agent", CHATGPT_AGENT);
                        match token.account_id() {
                            Some(account) => request.header("chatgpt-account-id", account),
                            None => request,
                        }
                    }
                    // Headers that LiteLLM sends for a custom OAuth app (read 2026-11-29, docs.litellm.ai/docs/providers/github_copilot).
                    Plan::Copilot => request
                        .header("copilot-integration-id", "copilot-developer-cli")
                        .header("editor-version", "vscode/1.95.0")
                        .header("editor-plugin-version", "copilot-chat/0.26.7")
                        .header("user-agent", "GitHubCopilotChat/0.26.7")
                        .header("openai-intent", "conversation-panel")
                        .header("x-github-api-version", "2025-04-01"),
                }
            }
        })
    }

    fn is_messages(&self) -> bool {
        matches!(self.wire, Wire::Messages)
    }
}

impl Writer for Chat {
    fn complete(&self, prompt: &Prompt) -> Result<String, Code> {
        let client = upstream_client(self.route.as_ref().map(EngineRoute::proxy), TIMEOUT_CALL).map_err(|_| FAILED)?;
        match self.attempt(&client, prompt) {
            // A token that the service refuses may only be old: renew it once, and ask again.
            Err(KEY_REJECTED) => match &self.auth {
                Auth::Plan(plans, plan) => {
                    plans.refresh(*plan)?;
                    self.attempt(&client, prompt).map_err(|code| if code == KEY_REJECTED { SIGNED_OUT } else { code })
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

/// A status as a code of ours.
fn check_status(response: Response) -> Result<Response, Code> {
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 | 403 => Err(KEY_REJECTED),
        408 | 504 => Err(TIMEOUT),
        413 => Err(TOO_LONG),
        429 | 503 | 529 => Err(BUSY),
        _ => Err(FAILED),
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
/// A failed response, or a stream that ends before it completes, is an error.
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
                done = true;
                break;
            }
            Some("response.failed" | "response.incomplete" | "error") => return Err(FAILED),
            _ => {}
        }
    }
    if done { Ok(text) } else { Err(FAILED) }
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
    }
}
