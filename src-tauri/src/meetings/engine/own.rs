//! The person's own model server on this machine: Ollama or LM Studio, with the model they loaded there. The app
//! recommends none, so it reads what each model can do and says it, and it speaks each server's own API, where the
//! things a meeting needs can be set: how much text the model reads at once, a JSON answer, and no thinking.
//!
//! - Ollama (https://docs.ollama.com/api/chat, /api/show, /api/tags, read 2026-12-19): `POST /api/chat` with `format` (the
//!   JSON schema), `options.num_ctx` (its compatible API cannot set it, and Ollama cuts a longer prompt without a word),
//!   `think: false` for a model that thinks, and `keep_alive`.
//! - LM Studio (https://lmstudio.ai/docs/developer/rest, read 2026-12-19): `GET /api/v1/models` says each model's type,
//!   its longest context and its loaded copies; `POST /api/v1/models/load` loads one with the context a meeting needs;
//!   `POST /v1/chat/completions` takes the JSON schema in `response_format`. A copy that is already loaded is used as it is,
//!   never loaded again over the person's own settings.
//!
//! The server is on this machine, so it is reached directly, whatever way out the services take. An error is a code of
//! ours, never the server's text.

use super::{
    chat::{completions_text, completions_tokens, names_context_limit, stopped},
    effort::ModelChoice,
    Prompt, Service, Tokens, Writer, BUSY, FAILED, KEY_REJECTED, NO_SERVER, TIMEOUT, TOO_LONG, TRUNCATED, UNREACHABLE,
};
use crate::{
    meetings::settings::Role,
    platform::{Code, Secret},
    providers::{upstream_client, upstream_target, KeyHeader, ProviderServer},
};
use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    header::HeaderValue,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    io::Read,
    sync::{Mutex, OnceLock},
    time::Duration,
};

/// A long summary on a slow model, the load of the model included.
const TIMEOUT_CALL: Duration = Duration::from_secs(900);
const TIMEOUT_LIST: Duration = Duration::from_secs(30);
const MAX_BODY: u64 = 4 * 1024 * 1024;
const MAX_TEXT: usize = 256 * 1024;

/// The context a meeting asks of a model: room for a window of transcript and the summary.
pub const WANTED_CONTEXT: u32 = 32_768;
/// The least context each job takes. Under it the model is blocked for that job, and the list says why.
pub const SUMMARY_CONTEXT: u32 = 16_384;
pub const FORMAT_CONTEXT: u32 = 4_096;
/// What a call keeps of the context for the instructions and the answer.
const RESERVED_TOKENS: u32 = 10_000;
/// Characters of transcript for one token, counted low so a window fits in any language.
const CHARS_PER_TOKEN: usize = 3;
/// The most transcript one call takes, as the local model before: a small model loses the middle of a longer one.
const MOST_CHARS: usize = 48_000;
/// The most lines one statement cites, and the most entries of any other list of an answer.
const MOST_SOURCES: u32 = 12;
const MOST_ITEMS: u32 = 24;
/// How long Ollama keeps the model after a call, so the next window of the same meeting finds it loaded.
const KEEP_ALIVE: &str = "10m";

/// The model is not on the server.
pub const MODEL_MISSING: Code = "meetingsOwnModelMissing";
/// The model writes no text (an embedding model).
pub const NOT_TEXT: Code = "meetingsOwnNotText";
/// The model reads too little at once for the job.
pub const SHORT_CONTEXT: Code = "meetingsOwnShortContext";

/// What a model of the person's server can do, and why a job may not use it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnFit {
    /// The longest context of the model, in tokens.
    pub context: u32,
    /// Why the formatting may not use it, or nothing.
    pub format: Option<Code>,
    /// Why the summaries may not use it, or nothing.
    pub summary: Option<Code>,
}

impl OwnFit {
    pub fn new(writes: bool, context: u32) -> Self {
        let why = |least: u32| if !writes { Some(NOT_TEXT) } else if context < least { Some(SHORT_CONTEXT) } else { None };
        Self { context, format: why(FORMAT_CONTEXT), summary: why(SUMMARY_CONTEXT) }
    }

    fn for_role(&self, role: Role) -> Option<Code> {
        match role {
            Role::Format => self.format,
            Role::Summary => self.summary,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ollama,
    LmStudio,
}

impl Kind {
    pub fn of(template: &str) -> Option<Self> {
        match template {
            "ollama" => Some(Self::Ollama),
            "lmstudio" => Some(Self::LmStudio),
            _ => None,
        }
    }
}

/// The copies of LM Studio models that this app loaded, by server address: the ones it may unload again.
fn loaded_by_us() -> &'static Mutex<Vec<(String, String)>> {
    static LOADED: OnceLock<Mutex<Vec<(String, String)>>> = OnceLock::new();
    LOADED.get_or_init(Mutex::default)
}

pub struct Own {
    kind: Kind,
    /// The server's address with no path, such as `http://127.0.0.1:11434`.
    origin: String,
    model: String,
    role: Role,
    key: Option<(Secret, KeyHeader)>,
    /// The context of this engine once it is known (`ready`): the model's, bounded by `WANTED_CONTEXT`.
    context: Mutex<Option<u32>>,
    /// Ollama: the model thinks, so a call turns its thinking off.
    thinks: Mutex<bool>,
}

impl Own {
    pub fn new(kind: Kind, server: &ProviderServer, model: &str, key: Option<Secret>, role: Role) -> Result<Self, Code> {
        let origin = match (&server.anthropic_url, &server.responses_url) {
            (Some(url), _) => url.trim_end_matches('/').to_owned(),
            (None, Some(url)) => url.trim_end_matches('/').trim_end_matches("/v1").to_owned(),
            (None, None) => return Err(NO_SERVER),
        };
        Ok(Self { kind, origin, model: model.to_owned(), role, key: key.map(|key| (key, server.key_header)), context: Mutex::new(None), thinks: Mutex::new(false) })
    }

    fn client(timeout: Duration) -> Result<Client, Code> {
        upstream_client(None, timeout).map_err(|_| FAILED)
    }

    fn url(&self, path: &str) -> Result<reqwest::Url, Code> {
        upstream_target(&self.origin, path, None).map_err(|_| NO_SERVER)
    }

    fn authorize(&self, request: RequestBuilder) -> Result<RequestBuilder, Code> {
        let Some((key, style)) = &self.key else { return Ok(request) };
        let key = std::str::from_utf8(key).map_err(|_| KEY_REJECTED)?;
        let (name, value) = match style {
            KeyHeader::Bearer => ("authorization", format!("Bearer {key}")),
            KeyHeader::XApiKey => ("x-api-key", key.to_owned()),
        };
        let mut value = HeaderValue::from_str(&value).map_err(|_| KEY_REJECTED)?;
        value.set_sensitive(true);
        Ok(request.header(name, value))
    }

    fn get(&self, client: &Client, path: &str) -> Result<Value, Code> {
        let response = self.authorize(client.get(self.url(path)?))?.send().map_err(sent)?;
        parse(checked(response)?)
    }

    fn post(&self, client: &Client, path: &str, body: &Value) -> Result<Value, Code> {
        let response = self.authorize(client.post(self.url(path)?).json(body))?.send().map_err(sent)?;
        parse(checked(response)?)
    }

    /// What the model can do: Ollama's `/api/show`, or the model's entry in LM Studio's list.
    fn fit_of(&self, client: &Client, model: &str) -> Result<(OwnFit, Option<Value>), Code> {
        match self.kind {
            Kind::Ollama => {
                let shown = self.post(client, "/api/show", &json!({"model": model}))?;
                Ok((ollama_fit(&shown), Some(shown)))
            }
            Kind::LmStudio => {
                let listed = self.get(client, "/api/v1/models")?;
                let entry = lmstudio_models(&listed).into_iter().find(|entry| entry["key"].as_str() == Some(model)).ok_or(MODEL_MISSING)?;
                Ok((lmstudio_fit(&entry), Some(entry)))
            }
        }
    }

    /// The context this engine calls with, once: the job's least is checked, and LM Studio loads the model when no copy of
    /// it is loaded. A copy that the person loaded keeps its own context.
    fn ready(&self, client: &Client) -> Result<u32, Code> {
        if let Some(context) = *self.context.lock().unwrap() {
            return Ok(context);
        }
        let (fit, entry) = self.fit_of(client, &self.model)?;
        if let Some(why) = fit.for_role(self.role) {
            return Err(why);
        }
        let mut context = fit.context.min(WANTED_CONTEXT);
        if self.kind == Kind::Ollama {
            *self.thinks.lock().unwrap() = entry.as_ref().is_some_and(|shown| capabilities(shown).iter().any(|name| name == "thinking"));
        }
        if self.kind == Kind::LmStudio {
            let loaded = entry.as_ref().map(lmstudio_loaded).unwrap_or_default();
            context = match loaded.into_iter().max() {
                Some(theirs) => theirs,
                None => {
                    let answer = self.post(client, "/api/v1/models/load", &json!({"model": self.model, "context_length": context, "echo_load_config": true}))?;
                    if let Some(instance) = answer["instance_id"].as_str() {
                        loaded_by_us().lock().unwrap().push((self.origin.clone(), instance.to_owned()));
                    }
                    answer.pointer("/load_config/context_length").and_then(Value::as_u64).map_or(context, |loaded| loaded as u32)
                }
            };
            let least = if self.role == Role::Summary { SUMMARY_CONTEXT } else { FORMAT_CONTEXT };
            if context < least {
                return Err(SHORT_CONTEXT);
            }
        }
        *self.context.lock().unwrap() = Some(context);
        Ok(context)
    }

    fn call(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        let client = Self::client(TIMEOUT_CALL)?;
        let context = self.ready(&client)?;
        let user = prompt.user_text();
        let messages = json!([{"role": "system", "content": prompt.system}, {"role": "user", "content": user}]);
        let (text, tokens) = match self.kind {
            Kind::Ollama => {
                let thinks = *self.thinks.lock().unwrap();
                let mut body = json!({
                    "model": self.model, "messages": messages, "stream": false, "keep_alive": KEEP_ALIVE,
                    // No penalty: a model's own file may set one (Qwen 3.5 ships presence_penalty 1.5), and a penalty on
                    // repeated tokens pushes a JSON answer off its keys.
                    "options": {"num_ctx": context, "num_predict": prompt.max_tokens, "temperature": 0, "repeat_penalty": 1.0, "presence_penalty": 0.0, "frequency_penalty": 0.0},
                });
                if thinks {
                    body["think"] = json!(false);
                }
                if let Some(schema) = &prompt.schema {
                    body["format"] = bounded(schema.clone());
                }
                let answer = self.post(&client, "/api/chat", &body)?;
                let tokens = Tokens {
                    known: answer.get("prompt_eval_count").is_some(),
                    input: answer["prompt_eval_count"].as_u64().unwrap_or(0),
                    output: answer["eval_count"].as_u64().unwrap_or(0),
                    cached: answer["prompt_eval_cached_count"].as_u64().unwrap_or(0),
                };
                // Ollama cuts a prompt longer than its context and says nothing: a prompt that filled it was cut.
                if tokens.input + u64::from(prompt.max_tokens) > u64::from(context) {
                    return Err(TOO_LONG);
                }
                if answer["done_reason"].as_str() == Some("length") {
                    return Err(TRUNCATED);
                }
                (answer.pointer("/message/content").and_then(Value::as_str).unwrap_or_default().to_owned(), tokens)
            }
            Kind::LmStudio => {
                let mut body = json!({"model": self.model, "messages": messages, "stream": false, "max_tokens": prompt.max_tokens, "temperature": 0});
                if let Some(schema) = &prompt.schema {
                    body["response_format"] = json!({"type": "json_schema", "json_schema": {"name": "meeting_summary", "strict": true, "schema": bounded(schema.clone())}});
                }
                let response = self.authorize(client.post(self.url("/v1/chat/completions")?).json(&body))?.send().map_err(sent)?;
                let raw = read(checked(response)?)?;
                if let Some(code) = stopped(&raw, false) {
                    return Err(code);
                }
                (completions_text(&raw).ok_or(FAILED)?, completions_tokens(&raw))
            }
        };
        if text.trim().is_empty() || text.len() > MAX_TEXT {
            return Err(FAILED);
        }
        Ok((text, tokens))
    }
}

impl Writer for Own {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        self.call(prompt)
    }

    /// The transcript that fits the context next to the instructions and the answer, and never more than a small model reads
    /// well. Until the first call the model's context is not read, so the wanted one stands.
    fn budget(&self) -> usize {
        let context = self.context.lock().unwrap().unwrap_or(WANTED_CONTEXT);
        (context.saturating_sub(RESERVED_TOKENS) as usize * CHARS_PER_TOKEN).min(MOST_CHARS)
    }
}

impl Service for Own {
    /// Every model of the server, each with what it can do for each job.
    fn list_models(&self) -> Result<Vec<ModelChoice>, Code> {
        let client = Self::client(TIMEOUT_LIST)?;
        let choice = |id: &str, name: &str, fit: OwnFit| ModelChoice { id: id.to_owned(), name: name.chars().take(200).collect(), efforts: Vec::new(), cost: None, own: Some(fit) };
        let models = match self.kind {
            Kind::Ollama => {
                let tags = self.get(&client, "/api/tags")?;
                let names: Vec<String> = tags["models"].as_array().into_iter().flatten().filter_map(|entry| entry["name"].as_str().map(str::to_owned)).collect();
                names.iter().filter_map(|name| self.fit_of(&client, name).ok().map(|(fit, _)| choice(name, name, fit))).collect::<Vec<_>>()
            }
            Kind::LmStudio => {
                let listed = self.get(&client, "/api/v1/models")?;
                lmstudio_models(&listed)
                    .iter()
                    .filter_map(|entry| {
                        let key = entry["key"].as_str()?;
                        Some(choice(key, entry["display_name"].as_str().unwrap_or(key), lmstudio_fit(entry)))
                    })
                    .collect()
            }
        };
        if models.is_empty() { Err(MODEL_MISSING) } else { Ok(models) }
    }
}

fn sent(error: reqwest::Error) -> Code {
    if error.is_timeout() {
        TIMEOUT
    } else {
        UNREACHABLE
    }
}

fn read(response: Response) -> Result<Vec<u8>, Code> {
    let mut body = Vec::new();
    response.take(MAX_BODY + 1).read_to_end(&mut body).map_err(|_| TIMEOUT)?;
    if body.len() as u64 > MAX_BODY { Err(FAILED) } else { Ok(body) }
}

fn parse(response: Response) -> Result<Value, Code> {
    serde_json::from_slice(&read(response)?).map_err(|_| FAILED)
}

/// A status as a code of ours. Both servers answer 404 for a model they do not have.
fn checked(response: Response) -> Result<Response, Code> {
    match response.status().as_u16() {
        200..=299 => Ok(response),
        401 | 403 => Err(KEY_REJECTED),
        404 => Err(MODEL_MISSING),
        408 | 504 => Err(TIMEOUT),
        429 | 503 => Err(BUSY),
        400 | 500 => {
            let body = read(response).unwrap_or_default();
            Err(if names_context_limit(&body) { TOO_LONG } else if String::from_utf8_lossy(&body).contains("not found") { MODEL_MISSING } else { FAILED })
        }
        _ => Err(FAILED),
    }
}

/// The schema with a bound on every list: a small model that writes greedily can count without end (`sources`: 89, 90,
/// 91, ... until the answer's bound), and the servers' grammar keeps a list within `maxItems`. The parser keeps no more
/// sources than this anyway.
fn bounded(mut schema: Value) -> Value {
    fn walk(value: &mut Value, name: Option<&str>) {
        if let Some(object) = value.as_object_mut() {
            if object.get("type").and_then(Value::as_str) == Some("array") && !object.contains_key("maxItems") {
                object.insert("maxItems".into(), json!(if name == Some("sources") { MOST_SOURCES } else { MOST_ITEMS }));
            }
            for (key, child) in object.iter_mut() {
                walk(child, Some(key));
            }
        } else if let Some(items) = value.as_array_mut() {
            for child in items {
                walk(child, name);
            }
        }
    }
    walk(&mut schema, None);
    schema
}

fn capabilities(shown: &Value) -> Vec<String> {
    shown["capabilities"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect()
}

/// Ollama's `/api/show`: `capabilities` holds `completion` for a model that writes, and `model_info` holds
/// `<architecture>.context_length`.
pub fn ollama_fit(shown: &Value) -> OwnFit {
    let writes = capabilities(shown).iter().any(|name| name == "completion");
    let context = shown["model_info"]
        .as_object()
        .and_then(|info| info.iter().find(|(name, _)| name.ends_with(".context_length")).and_then(|(_, value)| value.as_u64()))
        .unwrap_or(0);
    OwnFit::new(writes, context.min(u64::from(u32::MAX)) as u32)
}

fn lmstudio_models(listed: &Value) -> Vec<Value> {
    listed["models"].as_array().cloned().unwrap_or_default()
}

/// An entry of LM Studio's `/api/v1/models`: `type` is `llm` for a model that writes, `max_context_length` its longest
/// context.
pub fn lmstudio_fit(entry: &Value) -> OwnFit {
    let writes = entry["type"].as_str() == Some("llm");
    let context = entry["max_context_length"].as_u64().unwrap_or(0);
    OwnFit::new(writes, context.min(u64::from(u32::MAX)) as u32)
}

/// The contexts of the copies of a model that LM Studio has loaded now.
fn lmstudio_loaded(entry: &Value) -> Vec<u32> {
    entry["loaded_instances"].as_array().into_iter().flatten().filter_map(|instance| instance.pointer("/config/context_length").and_then(Value::as_u64)).map(|context| context as u32).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_that_writes_with_room_serves_both_jobs_and_the_list_says_why_another_does_not() {
        let shown = json!({"capabilities": ["completion", "thinking"], "model_info": {"mistral3.context_length": 262_144, "general.architecture": "mistral3"}});
        assert_eq!(ollama_fit(&shown), OwnFit { context: 262_144, format: None, summary: None });
        let small = json!({"capabilities": ["completion"], "model_info": {"llama.context_length": 8192}});
        assert_eq!(ollama_fit(&small), OwnFit { context: 8192, format: None, summary: Some(SHORT_CONTEXT) });
        let embedding = json!({"capabilities": ["embedding"], "model_info": {"bert.context_length": 2048}});
        assert_eq!(ollama_fit(&embedding), OwnFit { context: 2048, format: Some(NOT_TEXT), summary: Some(NOT_TEXT) });
        let entry = json!({"type": "llm", "key": "mistralai/ministral-3-8b", "max_context_length": 262_144, "loaded_instances": [{"id": "a", "config": {"context_length": 4096}}]});
        assert_eq!(lmstudio_fit(&entry), OwnFit { context: 262_144, format: None, summary: None });
        assert_eq!(lmstudio_loaded(&entry), vec![4096]);
        assert_eq!(lmstudio_fit(&json!({"type": "embedding", "max_context_length": 2048})).summary, Some(NOT_TEXT));
    }

    #[test]
    fn every_list_of_the_schema_is_bounded_and_a_named_bound_stays() {
        let schema = json!({"type": "object", "properties": {
            "topics": {"type": "array", "items": {"type": "object", "properties": {"sources": {"type": "array", "items": {"type": "integer"}}}}},
            "tags": {"type": "array", "maxItems": 3, "items": {"type": "string"}},
        }});
        let bounded = bounded(schema);
        assert_eq!(bounded.pointer("/properties/topics/maxItems"), Some(&json!(MOST_ITEMS)));
        assert_eq!(bounded.pointer("/properties/topics/items/properties/sources/maxItems"), Some(&json!(MOST_SOURCES)));
        assert_eq!(bounded.pointer("/properties/tags/maxItems"), Some(&json!(3)));
    }

    #[test]
    fn the_budget_follows_the_context_and_never_passes_what_a_small_model_reads_well() {
        let server = ProviderServer { anthropic_url: Some("http://127.0.0.1:11434".into()), ..crate::providers::sample_server() };
        let own = Own::new(Kind::Ollama, &server, "m", None, Role::Summary).unwrap();
        assert_eq!(own.origin, "http://127.0.0.1:11434");
        assert_eq!(own.budget(), MOST_CHARS);
        *own.context.lock().unwrap() = Some(SUMMARY_CONTEXT);
        assert_eq!(own.budget(), (SUMMARY_CONTEXT - RESERVED_TOKENS) as usize * CHARS_PER_TOKEN);
    }
}
