//! The calls of the engine to a service, over HTTPS from this app (`upstream::client`: TLS always checked, no redirect, no
//! proxy from the environment, plain HTTP to this machine only). Three wires:
//!
//! - Chat Completions (`POST {base}/chat/completions`): every OpenAI-compatible server (OpenRouter, Kimi, GLM, DeepSeek,
//!   Gemini's compatible endpoint, ...) and GitHub Copilot. Ollama and LM Studio use their own APIs (`own.rs`). The address is the `responses_url` of the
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
    effort::{self, Balance, ModelChoice},
    plans::Plans, Prompt, Tokens, Writer, BUSY, FAILED, FORBIDDEN, KEY_REJECTED, NO_SERVER, NO_ZDR, REMOTE_BUDGET, SIGNED_OUT, TIMEOUT, TOO_LONG, TRUNCATED, UNREACHABLE,
};
use crate::{
    meetings::settings::{Effort, Plan},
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
const TIMEOUT_LIST: Duration = Duration::from_secs(30);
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
pub const CHATGPT_ORIGINATOR: &str = "codex_cli_rs";
pub const CHATGPT_AGENT: &str = "codex_cli_rs/0.0.0 (Unknown 0; unknown) unknown";
/// Read 2026-11-29 on https://docs.litellm.ai/docs/providers/chatgpt (the page names `gpt-6.1-sol` and `gpt-6-luna`). A plan
/// may not offer them: the call then fails with `meetingsEngineFailed`, and the list of the plan (`Chat::list_models`) shows
/// what it offers. They are the suggested picks of `effort::suggested_model`; the person's own choice is saved. The owner
/// chose Sol 6.2 with low effort for Resumen (2026-11-30); `gpt-6.2-sol` is in the OpenAI template (`providers/templates.rs`).
pub const CHATGPT_MODEL: &str = "gpt-6.2-sol";
pub const CHATGPT_FAST_MODEL: &str = "gpt-6-luna";
/// What the Codex client sends with its model list (`GET /models?client_version=`): its own release. The backend lists only the
/// models whose `minimal_client_version` this reaches, so `0.0.0` lists none. Codex 0.177.4, read 2026-12-13 on
/// https://github.com/openai/codex/releases (its `models-manager/models.json` asks up to 0.177.0). Raise it when a newer model
/// is missing from the list.
const CHATGPT_CLIENT_VERSION: &str = "0.177.4";
/// Read 2026-11-29 on https://docs.litellm.ai/docs/providers/github_copilot (served on Chat Completions).
pub const COPILOT_MODEL: &str = "claude-sonnet-5.5";
/// The cheap model of the same family, for the formatting while the model list has not been read (10 and 50 credits for a
/// million tokens, against 200 and 1000 of Sonnet, read 2026-12-15).
pub const COPILOT_FAST_MODEL: &str = "claude-haiku-5.5";
/// The integration that Copilot serves the tokens of `plans::COPILOT_CLIENT_ID` as (LiteLLM's `copilot_integration_id`).
pub const COPILOT_INTEGRATION: &str = "vscode-chat";
/// The API version that the Copilot extension of VS Code sends with its model list (`networking.ts`, read 2026-12-15).
const COPILOT_LIST_VERSION: &str = "2026-01-09";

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
    /// The template of the server (`openai`, `openrouter`, ...), or `chatgpt` and `copilot`: how effort is sent follows it.
    template: String,
    /// How much the model thinks, sent the way its service documents (`apply_effort`). `None` leaves the model's own.
    effort: Option<Effort>,
    /// OpenRouter routes every call only to an endpoint with zero data retention (`provider.zdr`).
    zdr: bool,
}

impl Chat {
    /// A provider server of Proxy: Chat Completions at its Responses address, or Messages when it has only an Anthropic one.
    pub fn provider(server: &ProviderServer, model: &str, key: Option<Secret>, route: Option<EngineRoute>, effort: Option<Effort>) -> Result<Self, Code> {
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
        let effort = effort.filter(|_| effort::supported(template, model));
        Ok(Self { wire, base, model: model.to_owned(), auth, headers, route, cap, structured: documented, anthropic_version, template: template.to_owned(), effort, zdr: false })
    }

    /// With `on`, an OpenRouter call goes only to an endpoint that keeps no prompt, and fails with `NO_ZDR` when the model
    /// has none (https://openrouter.ai/docs/guides/features/zdr, read 2026-12-19). Other services ignore it.
    pub fn zero_retention(mut self, on: bool) -> Self {
        self.zdr = on && self.template == "openrouter";
        self
    }

    pub fn plan(plans: Arc<Plans>, plan: Plan, place: Place, model: &str, route: Option<EngineRoute>, effort: Option<Effort>) -> Self {
        let (wire, base, template) = match place {
            Place::Chatgpt => (Wire::Responses, plans.chatgpt_api(), "chatgpt"),
            // The address of a Copilot account is asked once, on the first call (`Plans::copilot_base`).
            Place::Copilot => (Wire::Chat("max_tokens"), String::new(), "copilot"),
        };
        let cap = matches!(wire, Wire::Chat(_)).then_some(CAP_DEFAULT);
        // The ChatGPT backend takes `reasoning.effort`, as Codex sends it, and Copilot `reasoning_effort`, as its extension of
        // VS Code sends it. The view offers only the levels that the list of the plan names for the model.
        Self {
            wire, base, model: model.to_owned(), auth: Auth::Plan(plans, plan), headers: Vec::new(), route, cap, structured: false,
            anthropic_version: "2023-06-01", template: template.to_owned(), effort, zdr: false,
        }
    }

    /// The models of the service, as its own list says (never a list of ours). A plan lists them for the account.
    pub fn list_models(&self) -> Result<Vec<ModelChoice>, Code> {
        let client = upstream_client(self.route.as_ref().map(EngineRoute::proxy), TIMEOUT_LIST).map_err(|_| FAILED)?;
        self.renewing(|used| self.fetch_models(&client, used))
    }

    fn fetch_models(&self, client: &Client, used: &mut Option<String>) -> Result<Vec<ModelChoice>, Code> {
        let base = match &self.auth {
            Auth::Plan(plans, _) if self.base.is_empty() => plans.copilot_base(client)?,
            _ => self.base.clone(),
        };
        let (path, query) = match (&self.wire, self.template.as_str()) {
            (Wire::Messages, _) => ("/v1/models", Some("limit=1000".to_owned())),
            (_, "chatgpt") => ("/models", Some(format!("client_version={CHATGPT_CLIENT_VERSION}"))),
            _ => ("/models", None),
        };
        let url = upstream_target(&base, path, query.as_deref()).map_err(|_| NO_SERVER)?;
        let mut request = client.get(url);
        for (name, value) in &self.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        let response = self.status(self.authorize(request, used, true)?.send().map_err(|error| self.send_error(&error))?)?;
        let mut models = parse_models(&read_body(response)?, &self.template);
        if self.template == "openrouter" {
            // The models with an endpoint that keeps no prompt. A list that does not come counts none as such, and the models
            // stay: each call with zero retention on still asks OpenRouter for it (`provider.zdr`).
            let url = upstream_target(&base, "/endpoints/zdr", None).map_err(|_| NO_SERVER)?;
            let kept = self
                .authorize(client.get(url), used, true)?
                .send()
                .ok()
                .and_then(|response| check_status(response).ok())
                .and_then(|response| read_body(response).ok())
                .map(|body| zdr_models(&body))
                .unwrap_or_default();
            for model in &mut models {
                if let Some(router) = &mut model.router {
                    router.zdr = kept.contains(&model.id);
                }
            }
        }
        if models.is_empty() { Err(FAILED) } else { Ok(models) }
    }

    /// What is left on an OpenRouter account: the credits bought less the credits used (`GET /credits`), else what the key may
    /// still spend (`GET /key`, `limit_remaining`), and the requests to free models left today (`free_model_daily_requests`).
    /// https://openrouter.ai/docs/api/reference/limits, read 2026-12-19. A part the key may not read (403) is left out.
    pub fn balance(&self) -> Result<Option<Balance>, Code> {
        if self.template != "openrouter" {
            return Ok(None);
        }
        let client = upstream_client(self.route.as_ref().map(EngineRoute::proxy), TIMEOUT_LIST).map_err(|_| FAILED)?;
        let read = |path: &str| -> Result<Option<Value>, Code> {
            let url = upstream_target(&self.base, path, None).map_err(|_| NO_SERVER)?;
            let mut request = client.get(url);
            for (name, value) in &self.headers {
                request = request.header(name.as_str(), value.as_str());
            }
            let response = self.authorize(request, &mut None, true)?.send().map_err(|error| self.send_error(&error))?;
            match self.status(response) {
                Ok(response) => Ok(serde_json::from_slice::<Value>(&read_body(response)?).ok().and_then(|value| value.get("data").cloned())),
                Err(FORBIDDEN) => Ok(None),
                Err(code) => Err(code),
            }
        };
        let money = |value: Option<&Value>| value.and_then(Value::as_f64).filter(|number| number.is_finite());
        let key = read("/key")?;
        let credits = read("/credits")?.and_then(|data| Some(money(data.get("total_credits"))? - money(data.get("total_usage"))?));
        let key_left = key.as_ref().and_then(|data| money(data.get("limit_remaining")));
        let free = key.as_ref().and_then(|data| data.get("free_model_daily_requests"));
        let count = |name: &str| free.and_then(|free| free.get(name)).and_then(Value::as_u64);
        Ok(Some(Balance {
            // The account's credits, and no more than what the key may still spend.
            credits: match (credits, key_left) {
                (Some(credits), Some(left)) => Some(credits.min(left).max(0.0)),
                (one, other) => one.or(other).map(|left| left.max(0.0)),
            },
            free_left: count("remaining"),
            free_limit: count("limit"),
        }))
    }

    /// Runs `attempt`, and once more after renewing the token of a plan that the service refused (HTTP 401): an access
    /// token may only be old. Only the token that was refused is renewed; a call that renewed it meanwhile is not repeated.
    /// A refusal after the renewal, or a refused renewal, means the sign-in ended (`SIGNED_OUT`).
    fn renewing<T>(&self, attempt: impl Fn(&mut Option<String>) -> Result<T, Code>) -> Result<T, Code> {
        let mut used = None;
        match attempt(&mut used) {
            Err(KEY_REJECTED) => match &self.auth {
                Auth::Plan(plans, plan) => {
                    plans.refresh(*plan, used.as_deref())?;
                    attempt(&mut used).map_err(|code| if code == KEY_REJECTED { SIGNED_OUT } else { code })
                }
                _ => Err(KEY_REJECTED),
            },
            result => result,
        }
    }

    /// The bound to send: the larger of the cap and the prompt's own.
    fn bound(&self, prompt: &Prompt) -> Option<u32> {
        self.cap.map(|cap| cap.max(prompt.max_tokens))
    }

    /// `used` gets the access token that went into the request, so a refusal renews that one and no other.
    fn attempt(&self, client: &Client, prompt: &Prompt, schema: Option<&Value>, effort: Option<Effort>, used: &mut Option<String>) -> Result<(String, Tokens), Code> {
        let user = prompt.user_text();
        let bound = self.bound(prompt);
        let (path, mut body) = match &self.wire {
            Wire::Chat(_) => (
                "/chat/completions",
                json!({
                    "model": self.model,
                    "messages": [{"role": "system", "content": prompt.system}, {"role": "user", "content": prompt.chat_content()}],
                    "stream": false,
                }),
            ),
            Wire::Messages => (
                "/v1/messages",
                json!({
                    "model": self.model,
                    "system": prompt.system,
                    "messages": [{"role": "user", "content": match prompt.image_base64() {
                        Some(data) => json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": data}}, {"type": "text", "text": user}]),
                        None => json!(user),
                    }}],
                }),
            ),
            Wire::Responses => (
                "/responses",
                json!({
                    "model": self.model,
                    "instructions": prompt.system,
                    "input": [{"type": "message", "role": "user", "content": match prompt.image_url() {
                        Some(url) => json!([{"type": "input_text", "text": user}, {"type": "input_image", "image_url": url}]),
                        None => json!([{"type": "input_text", "text": user}]),
                    }}],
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
        if let Some(effort) = effort {
            self.apply_effort(&mut body, effort);
        }
        if self.zdr {
            body["provider"] = json!({"zdr": true});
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
        request = self.authorize(request, used, false)?;
        // Copilot takes a picture only when the request says it carries one (LiteLLM's `github_copilot` transformation).
        if prompt.image.is_some() && matches!(self.auth, Auth::Plan(_, Plan::Copilot)) {
            request = request.header("copilot-vision-request", "true");
        }
        let response = request.send().map_err(|error| self.send_error(&error))?;
        // With zero data retention asked, OpenRouter says 404 when no endpoint of the model keeps no prompt.
        if self.zdr && response.status().as_u16() == 404 {
            return Err(NO_ZDR);
        }
        let response = self.status(response)?;
        let (text, tokens) = match &self.wire {
            Wire::Responses => read_stream(response)?,
            wire => {
                let body = read_body(response)?;
                if let Some(code) = stopped(&body, matches!(wire, Wire::Messages)) {
                    return Err(code);
                }
                match wire {
                    Wire::Messages => messages_text(&body).map(|text| (text, messages_tokens(&body))),
                    _ => completions_text(&body).map(|text| (text, completions_tokens(&body))),
                }
                .ok_or(FAILED)?
            }
        };
        if text.trim().is_empty() || text.len() > MAX_TEXT {
            return Err(FAILED);
        }
        Ok((text, tokens))
    }

    /// How each service documents it: OpenAI Chat Completions and Gemini's compatible endpoint take `reasoning_effort`
    /// (Gemini maps it to its thinking level or budget), OpenRouter `reasoning.effort`, the Responses API of OpenAI and of the
    /// ChatGPT backend `reasoning.effort`, and Anthropic `output_config.effort`, which sits beside the structured format.
    fn apply_effort(&self, body: &mut Value, effort: Effort) {
        let effort = effort.as_str();
        match &self.wire {
            Wire::Chat(_) if self.template == "openrouter" => body["reasoning"] = json!({"effort": effort}),
            Wire::Chat(_) => body["reasoning_effort"] = json!(effort),
            Wire::Messages => body["output_config"]["effort"] = json!(effort),
            Wire::Responses => body["reasoning"] = json!({"effort": effort}),
        }
    }

    /// Adds the credentials and the headers of the service. `listing` is the request of the model list: Copilot answers
    /// it as its own client asks it (`modelMetadataFetcher.ts` of the Copilot extension of VS Code, read 2026-12-15: intent
    /// `model-access`, API version 2026-01-09), which is the version whose list says what each model costs.
    fn authorize(&self, request: RequestBuilder, used: &mut Option<String>, listing: bool) -> Result<RequestBuilder, Code> {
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
                    // Headers that LiteLLM sends with its default client (`get_copilot_default_headers`, read 2026-12-15).
                    // `Engines::remote` gives this plan to `claude`.
                    Plan::Claude => return Err(FAILED),
                    Plan::Copilot => request
                        .header("copilot-integration-id", COPILOT_INTEGRATION)
                        .header("editor-version", "vscode/1.95.0")
                        .header("editor-plugin-version", "copilot-chat/0.26.7")
                        .header("user-agent", "GitHubCopilotChat/0.26.7")
                        .header("openai-intent", if listing { "model-access" } else { "conversation-panel" })
                        .header("x-initiator", "user")
                        .header("x-github-api-version", if listing { COPILOT_LIST_VERSION } else { "2025-04-01" }),
                }
            }
        })
    }

    fn is_messages(&self) -> bool {
        matches!(self.wire, Wire::Messages)
    }

    fn send_error(&self, error: &reqwest::Error) -> Code {
        if self.route.as_ref().is_some_and(EngineRoute::failed) {
            return super::EXIT_OFFLINE;
        }
        if error.is_timeout() { TIMEOUT } else { UNREACHABLE }
    }

    fn status(&self, response: Response) -> Result<Response, Code> {
        if !response.status().is_success() && self.route.as_ref().is_some_and(EngineRoute::failed) {
            return Err(super::EXIT_OFFLINE);
        }
        check_status(response)
    }

    /// One call. When a server refuses it (HTTP 400), the same call without the structured field, and then without the
    /// effort: a model that does not take them still answers.
    fn call(&self, client: &Client, prompt: &Prompt, used: &mut Option<String>) -> Result<(String, Tokens), Code> {
        let mut schema = prompt.schema.as_ref().filter(|_| self.structured);
        let mut effort = self.effort;
        loop {
            match self.attempt(client, prompt, schema, effort, used) {
                Err(BAD_REQUEST) if schema.is_some() => schema = None,
                Err(BAD_REQUEST) if effort.is_some() => effort = None,
                result => return result.map_err(|code| if code == BAD_REQUEST { FAILED } else { code }),
            }
        }
    }
}

impl super::Service for Chat {
    fn list_models(&self) -> Result<Vec<ModelChoice>, Code> {
        Chat::list_models(self)
    }

    fn balance(&self) -> Result<Option<Balance>, Code> {
        Chat::balance(self)
    }
}

impl Writer for Chat {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        let client = upstream_client(self.route.as_ref().map(EngineRoute::proxy), TIMEOUT_CALL).map_err(|_| FAILED)?;
        self.renewing(|used| self.call(&client, prompt, used))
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
pub(super) fn names_context_limit(body: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return false };
    let error = value.get("error").unwrap_or(&value);
    if error.get("code").and_then(Value::as_str) == Some("context_length_exceeded") {
        return true;
    }
    let message = error.get("message").and_then(Value::as_str).unwrap_or_default().to_lowercase();
    ["context length", "context window", "prompt is too long", "too many tokens"].iter().any(|phrase| message.contains(phrase))
}

/// Why an answer that came with status 200 stopped, when it stopped for a reason that is no answer.
pub(super) fn stopped(body: &[u8], messages: bool) -> Option<Code> {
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

/// The models of a list in any of its shapes: `{"data": [{"id"}]}` (OpenAI, Anthropic, OpenRouter, Gemini, Copilot) or the
/// ChatGPT backend's `{"models": [{"slug", "display_name", "visibility", "supported_reasoning_levels": [{"effort"}]}]}`, which
/// Codex reads. A model that the service hides from pickers is left out. Copilot lists only the chat models that answer
/// on Chat Completions, each with its efforts and its cost, the cheapest first (`copilot_cost`).
pub fn parse_models(body: &[u8], template: &str) -> Vec<ModelChoice> {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return Vec::new() };
    let Some(list) = value.get("data").or_else(|| value.get("models")).and_then(Value::as_array) else { return Vec::new() };
    let copilot = template == "copilot";
    let router = template == "openrouter";
    let levels = |named: &dyn Fn(Effort) -> bool| [Effort::Low, Effort::Medium, Effort::High].into_iter().filter(|effort| named(*effort)).collect::<Vec<_>>();
    let mut seen = std::collections::HashSet::new();
    let mut models: Vec<ModelChoice> = list
        .iter()
        .filter_map(|entry| {
            let id = ["id", "slug", "name"].iter().find_map(|key| entry.get(key).and_then(Value::as_str))?;
            let id = id.strip_prefix("models/").unwrap_or(id);
            if id.is_empty() || id.len() > 200 || id.chars().any(char::is_control) || !seen.insert(id.to_owned()) {
                return None;
            }
            if matches!(entry.get("visibility").and_then(Value::as_str), Some("hide" | "none")) {
                return None;
            }
            if copilot && !copilot_serves(entry) {
                return None;
            }
            // OpenRouter lists models that write only pictures or sound too; a summary needs text.
            let writes = entry.pointer("/architecture/output_modalities").and_then(Value::as_array);
            if router && writes.is_some_and(|kinds| !kinds.iter().any(|kind| kind.as_str() == Some("text"))) {
                return None;
            }
            // Copilot names a model in `name` beside its `id`; elsewhere `name` may be the id itself.
            let named: &[&str] = if copilot { &["display_name", "displayName", "name"] } else { &["display_name", "displayName"] };
            let name = named.iter().find_map(|key| entry.get(key).and_then(Value::as_str)).filter(|name| !name.trim().is_empty()).unwrap_or(id);
            let efforts = match (entry.get("supported_reasoning_levels").and_then(Value::as_array), copilot) {
                (Some(named), _) => levels(&|effort| named.iter().any(|level| level.get("effort").and_then(Value::as_str) == Some(effort.as_str()))),
                (None, true) => {
                    let named = entry.pointer("/capabilities/supports/reasoning_effort").and_then(Value::as_array);
                    levels(&|effort| named.is_some_and(|named| named.iter().any(|level| level.as_str() == Some(effort.as_str()))))
                }
                // OpenRouter names the levels of each model (`reasoning.supported_efforts`); a model that names none takes none.
                (None, false) if router => {
                    let named = entry.pointer("/reasoning/supported_efforts").and_then(Value::as_array);
                    levels(&|effort| named.is_some_and(|named| named.iter().any(|level| level.as_str() == Some(effort.as_str()))))
                }
                (None, false) => effort::choices(template, id),
            };
            let cost = if copilot { entry.get("billing").and_then(copilot_cost) } else if router { router_cost(entry) } else { None };
            // The zero data retention of each model comes from its own list (`fetch_models`).
            let free = id.ends_with(":free") || cost.is_some_and(|cost| cost.input == Some(0.0) && cost.output == Some(0.0));
            let router = router.then(|| effort::Router { free, zdr: false, context: entry.get("context_length").and_then(Value::as_u64), about: about(entry) });
            let sees = if copilot {
                entry.pointer("/capabilities/supports/vision").and_then(Value::as_bool).or(Some(false))
            } else {
                entry.pointer("/architecture/input_modalities").and_then(Value::as_array).map(|kinds| kinds.iter().any(|kind| kind.as_str() == Some("image")))
            };
            Some(ModelChoice { id: id.to_owned(), name: name.chars().take(200).collect(), efforts, cost, own: None, router, sees })
        })
        .collect();
    if copilot || router {
        // The cheapest first; a model with no cost in the list goes last. The order of the service breaks a tie.
        let weight = |model: &ModelChoice| model.cost.map_or(f64::MAX, |cost| cost.weight());
        models.sort_by(|a, b| weight(a).total_cmp(&weight(b)));
    }
    models
}

/// The first sentences of OpenRouter's description of a model, up to 280 characters on a word, with no line breaks.
fn about(entry: &Value) -> Option<String> {
    let text = entry.get("description")?.as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= 280 {
        return Some(text);
    }
    let cut: String = text.chars().take(280).collect();
    let cut = cut.rfind(". ").map(|at| cut[..=at].to_owned()).unwrap_or_else(|| format!("{}…", cut[..cut.rfind(' ').unwrap_or(cut.len())].trim_end()));
    Some(cut)
}

/// What an OpenRouter model costs, in credits (US dollars) for a million tokens: its `pricing` names US dollars for one token,
/// as text. A negative price (a router that picks the model itself) says nothing.
fn router_cost(entry: &Value) -> Option<effort::Cost> {
    let price = |name: &str| {
        let text = entry.get("pricing")?.get(name)?.as_str()?;
        text.parse::<f64>().ok().filter(|price| price.is_finite() && *price >= 0.0).map(|price| price * 1_000_000.0)
    };
    let (input, output) = (price("prompt"), price("completion"));
    (input.is_some() || output.is_some()).then_some(effort::Cost { multiplier: None, input, output })
}

/// The models of OpenRouter's list of endpoints with zero data retention (`{"data": [{"model_id"}]}`).
fn zdr_models(body: &[u8]) -> std::collections::HashSet<String> {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return Default::default() };
    let list = value.get("data").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|entry| entry.get("model_id").and_then(Value::as_str)).map(str::to_owned).collect()
}

/// Whether Copilot offers the model for a chat on Chat Completions, the wire of this engine: a chat model, shown in its
/// pickers, whose `supported_endpoints` (when the list has them) name `/chat/completions`.
fn copilot_serves(entry: &Value) -> bool {
    let chat = entry.pointer("/capabilities/type").and_then(Value::as_str).is_none_or(|kind| kind == "chat");
    let shown = entry.get("model_picker_enabled") != Some(&Value::Bool(false));
    let wire = entry.get("supported_endpoints").and_then(Value::as_array).is_none_or(|paths| paths.iter().any(|path| path.as_str() == Some("/chat/completions")));
    chat && shown && wire
}

/// The cost of a Copilot model from its `billing`, as the Copilot extension of VS Code reads it (`normalizeCAPIBilling`, read
/// 2026-12-15): `multiplier` for a plan billed by request, and `token_prices` for one billed by tokens, in credits for
/// `batch_size` tokens under `default`, or in billionths of a credit for a million tokens in the older flat shape.
fn copilot_cost(billing: &Value) -> Option<effort::Cost> {
    let number = |value: Option<&Value>| value.and_then(Value::as_f64).filter(|number| number.is_finite() && *number >= 0.0);
    let multiplier = number(billing.get("multiplier"));
    let prices = billing.get("token_prices").filter(|prices| prices.is_object());
    let (input, output) = match prices {
        None => (None, None),
        Some(prices) => {
            let batch = number(prices.get("batch_size")).filter(|size| *size > 0.0).unwrap_or(1_000_000.0);
            let scale = 1_000_000.0 / batch;
            let price = |name: &str| match prices.get("default").filter(|tier| tier.is_object()) {
                Some(tier) => number(tier.get(name)),
                None => number(prices.get(name)).map(|nano| nano / 1_000_000_000.0),
            }
            .map(|credits| credits * scale);
            (price("input_price"), price("output_price"))
        }
    };
    (multiplier.is_some() || input.is_some() || output.is_some()).then_some(effort::Cost { multiplier, input, output })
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

/// What a Chat Completions answer says it used: `usage.prompt_tokens` and `completion_tokens` (OpenAI, Gemini, OpenRouter,
/// Copilot), with the cached part in `prompt_tokens_details.cached_tokens`. An answer without them says nothing.
pub fn completions_tokens(body: &[u8]) -> Tokens {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return Tokens::default() };
    let number = |pointer: &str| value.pointer(pointer).and_then(Value::as_u64);
    match (number("/usage/prompt_tokens"), number("/usage/completion_tokens")) {
        (Some(input), Some(output)) => Tokens::of(input, output, number("/usage/prompt_tokens_details/cached_tokens").unwrap_or(0)),
        _ => Tokens::default(),
    }
}

/// A Messages answer: `usage.input_tokens` counts what was not read from the cache, so the cache reads and writes are added.
pub fn messages_tokens(body: &[u8]) -> Tokens {
    let Ok(value) = serde_json::from_slice::<Value>(body) else { return Tokens::default() };
    let number = |pointer: &str| value.pointer(pointer).and_then(Value::as_u64);
    match (number("/usage/input_tokens"), number("/usage/output_tokens")) {
        (Some(input), Some(output)) => {
            let (read, wrote) = (number("/usage/cache_read_input_tokens").unwrap_or(0), number("/usage/cache_creation_input_tokens").unwrap_or(0));
            Tokens::of(input.saturating_add(read).saturating_add(wrote), output, read)
        }
        _ => Tokens::default(),
    }
}

/// The `response.completed` event of a Responses stream: `response.usage.input_tokens`, `output_tokens` and the cached part.
fn responses_tokens(event: &Value) -> Tokens {
    let number = |pointer: &str| event.pointer(pointer).and_then(Value::as_u64);
    match (number("/response/usage/input_tokens"), number("/response/usage/output_tokens")) {
        (Some(input), Some(output)) => Tokens::of(input, output, number("/response/usage/input_tokens_details/cached_tokens").unwrap_or(0)),
        _ => Tokens::default(),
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
fn read_stream(response: Response) -> Result<(String, Tokens), Code> {
    stream_counted(BufReader::new(response.take(MAX_BODY)))
}

#[cfg(test)]
pub fn stream_text(reader: impl BufRead) -> Result<String, Code> {
    stream_counted(reader).map(|(text, _)| text)
}

pub fn stream_counted(reader: impl BufRead) -> Result<(String, Tokens), Code> {
    let mut text = String::new();
    let mut done = false;
    let mut tokens = Tokens::default();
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
                tokens = responses_tokens(&event);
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
    if done { Ok((text, tokens)) } else { Err(FAILED) }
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
    fn each_wire_says_what_a_call_used_and_an_answer_without_counts_says_nothing() {
        let chat = br#"{"choices":[{"message":{"content":"x"}}],"usage":{"prompt_tokens":1200,"completion_tokens":80,"prompt_tokens_details":{"cached_tokens":1024}}}"#;
        assert_eq!(completions_tokens(chat), Tokens::of(1200, 80, 1024));
        // Messages count what was not cached apart, so the cache reads and writes are part of what was read.
        let messages = br#"{"content":[],"usage":{"input_tokens":50,"cache_read_input_tokens":900,"cache_creation_input_tokens":100,"output_tokens":20}}"#;
        assert_eq!(messages_tokens(messages), Tokens::of(1050, 20, 900));
        let stream = "data: {\"type\":\"response.output_text.delta\",\"delta\":\"Hola\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":300,\"output_tokens\":7,\"input_tokens_details\":{\"cached_tokens\":128}}}}\n";
        assert_eq!(stream_counted(stream.as_bytes()), Ok(("Hola".to_owned(), Tokens::of(300, 7, 128))));
        assert!(!completions_tokens(br#"{"choices":[]}"#).known && !messages_tokens(b"not json").known);
    }

    #[test]
    fn the_text_of_each_wire_is_read_and_a_wrong_shape_is_refused() {
        assert_eq!(completions_text(br#"{"choices":[{"message":{"content":"hola"}}]}"#).as_deref(), Some("hola"));
        assert_eq!(completions_text(br#"{"choices":[{"message":{"content":[{"type":"text","text":"a"},{"text":"b"}]}}]}"#).as_deref(), Some("ab"));
        assert_eq!(completions_text(br#"{"choices":[]}"#), None);
        assert_eq!(messages_text(br#"{"content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"hi"}]}"#).as_deref(), Some("hi"));
        assert_eq!(messages_text(b"not json"), None);
    }

    #[test]
    fn copilot_lists_its_chat_models_with_their_efforts_and_cost_the_cheapest_first() {
        let body = json!({"data": [
            {"id": "claude-opus-5.5", "name": "Claude Opus 5.5", "model_picker_enabled": true, "capabilities": {"type": "chat", "supports": {"reasoning_effort": ["low", "medium", "high", "xhigh"]}},
             "billing": {"multiplier": 3.0}, "supported_endpoints": ["/chat/completions", "/v1/messages"]},
            {"id": "claude-sonnet-5.5", "name": "Claude Sonnet 5.5", "capabilities": {"type": "chat", "supports": {"reasoning_effort": ["low", "medium"]}}, "billing": {"multiplier": 1}},
            {"id": "gpt-5-mini", "name": "GPT-5 mini", "capabilities": {"type": "chat", "supports": {}}, "billing": {"multiplier": 0, "is_premium": false}},
            {"id": "plain", "capabilities": {"type": "chat"}},
            {"id": "codex-only", "capabilities": {"type": "chat"}, "billing": {"multiplier": 0}, "supported_endpoints": ["/responses"]},
            {"id": "embed", "capabilities": {"type": "embeddings"}},
            {"id": "hidden", "capabilities": {"type": "chat"}, "model_picker_enabled": false},
        ]});
        let models = parse_models(body.to_string().as_bytes(), "copilot");
        assert_eq!(models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(), vec!["gpt-5-mini", "claude-sonnet-5.5", "claude-opus-5.5", "plain"]);
        assert_eq!(models[0].cost, Some(effort::Cost { multiplier: Some(0.0), input: None, output: None }));
        assert_eq!((models[1].name.as_str(), models[3].name.as_str()), ("Claude Sonnet 5.5", "plain"), "Copilot names a model in `name`");
        assert!(models[0].efforts.is_empty() && models[3].cost.is_none());
        assert_eq!(models[1].efforts, vec![Effort::Low, Effort::Medium]);
        assert_eq!(models[2].efforts, vec![Effort::Low, Effort::Medium, Effort::High], "a level that the app does not offer is left out");
        // An account billed by tokens: credits for `batch_size` tokens become credits for a million, and the older flat
        // shape counts billionths of a credit.
        let tokens = json!({"data": [
            {"id": "dear", "billing": {"token_prices": {"batch_size": 1000, "default": {"input_price": 0.003, "output_price": 0.015}}}},
            {"id": "cheap", "billing": {"token_prices": {"input_price": 250_000_000u64, "output_price": 2_000_000_000u64}}},
        ]});
        let models = parse_models(tokens.to_string().as_bytes(), "copilot");
        assert_eq!(models[0].id, "cheap");
        let round = |cost: Option<effort::Cost>| cost.map(|cost| ((cost.input.unwrap() * 1000.0).round(), (cost.output.unwrap() * 1000.0).round()));
        assert_eq!((round(models[0].cost), round(models[1].cost)), (Some((250.0, 2000.0)), Some((3000.0, 15000.0))));
        // Another service has no cost in its list.
        assert!(parse_models(br#"{"data":[{"id":"gpt-6.1-sol","billing":{"multiplier":1}}]}"#, "openai")[0].cost.is_none());
    }

    #[test]
    fn openrouter_lists_what_each_model_costs_and_whether_it_is_free_and_leaves_out_one_that_writes_no_text() {
        let body = json!({"data": [
            {"id": "anthropic/claude-sonnet-5.5", "pricing": {"prompt": "0.000003", "completion": "0.000015"}, "architecture": {"output_modalities": ["text"]},
             "reasoning": {"supported_efforts": ["max", "high", "low"]}, "context_length": 1000000,
             "description": "Sonnet for everyday work.\nIt reads code well."},
            {"id": "z-ai/glm-5.3:free", "pricing": {"prompt": "0", "completion": "0"}},
            {"id": "mistralai/mistral-nemo", "pricing": {"prompt": "0", "completion": "0"}},
            {"id": "openrouter/auto", "pricing": {"prompt": "-1", "completion": "-1"}},
            {"id": "google/lyria-4", "pricing": {"prompt": "0.00001", "completion": "0"}, "architecture": {"output_modalities": ["audio"]}},
        ]});
        let models = parse_models(body.to_string().as_bytes(), "openrouter");
        assert_eq!(models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(), vec!["z-ai/glm-5.3:free", "mistralai/mistral-nemo", "anthropic/claude-sonnet-5.5", "openrouter/auto"], "the cheapest first, a model with no price last");
        assert_eq!(models[2].cost, Some(effort::Cost { multiplier: None, input: Some(3.0), output: Some(15.0) }), "US dollars for a token become credits for a million");
        assert_eq!(models.iter().map(|model| model.router.as_ref().unwrap().free).collect::<Vec<_>>(), vec![true, true, false, false]);
        assert!(models.iter().all(|model| !model.router.as_ref().unwrap().zdr), "zero retention comes from its own list");
        assert!(models[3].cost.is_none(), "a negative price says nothing");
        assert_eq!(models[2].efforts, vec![Effort::Low, Effort::High], "the levels that the model names, of the ones the app offers");
        assert!(models[0].efforts.is_empty(), "a model that names no level takes none");
        let sonnet = models[2].router.as_ref().unwrap();
        assert_eq!((sonnet.context, sonnet.about.as_deref()), (Some(1_000_000), Some("Sonnet for everyday work. It reads code well.")), "its context, and its description on one line");
        assert_eq!(about(&json!({"description": format!("{}. {}", "a".repeat(200), "b".repeat(200))})).as_deref(), Some(format!("{}.", "a".repeat(200)).as_str()), "a long one ends on a sentence");
        assert_eq!(zdr_models(br#"{"data":[{"model_id":"z-ai/glm-5.3:free"},{"model_id":"z-ai/glm-5.3:free"},{"name":"x"}]}"#).len(), 1);
    }

    #[test]
    fn openrouter_keeps_its_models_when_the_zero_retention_list_fails() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/api/v1", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                }
                let (status, body) = if first.contains("/endpoints/zdr") {
                    ("500 Internal Server Error", "{}".to_owned())
                } else {
                    ("200 OK", json!({"data": [{"id": "z-ai/glm-5.3:free", "pricing": {"prompt": "0", "completion": "0"}}]}).to_string())
                };
                let mut stream = stream;
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let server = ProviderServer { template: "openrouter".into(), responses_url: Some(base), anthropic_url: None, ..crate::providers::sample_server() };
        let models = Chat::provider(&server, "list", None, None, None).unwrap().list_models().unwrap();
        assert_eq!(models.len(), 1);
        assert!(!models[0].router.as_ref().unwrap().zdr);
    }

    #[test]
    fn zero_retention_is_asked_only_of_openrouter() {
        let mut server = crate::providers::sample_server();
        server.responses_url = Some("https://openrouter.ai/api/v1".into());
        server.template = "openrouter".into();
        assert!(Chat::provider(&server, "m", None, None, None).unwrap().zero_retention(true).zdr);
        assert!(!Chat::provider(&server, "m", None, None, None).unwrap().zero_retention(false).zdr);
        server.template = "openai".into();
        assert!(!Chat::provider(&server, "m", None, None, None).unwrap().zero_retention(true).zdr, "another service ignores it");
    }

    #[test]
    fn copilot_gets_the_effort_as_its_extension_sends_it() {
        let secrets = crate::platform::fake::system().secrets;
        let chat = Chat::plan(Plans::new(secrets), Plan::Copilot, Place::Copilot, "claude-sonnet-5.5", None, Some(Effort::Medium));
        assert_eq!(chat.effort, Some(Effort::Medium));
        let mut body = json!({"model": "claude-sonnet-5.5"});
        chat.apply_effort(&mut body, Effort::Medium);
        assert_eq!(body, json!({"model": "claude-sonnet-5.5", "reasoning_effort": "medium"}));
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
