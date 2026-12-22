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
    platform::{Code, ModelServer, ModelServers, Secret, StartedServer},
    providers::{upstream_client, upstream_target, KeyHeader, ProviderServer},
};
use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    header::HeaderValue,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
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
/// How long a server that the app started takes to answer, at most.
const START_WAIT: Duration = Duration::from_secs(60);
/// How long a server goes unused before the app gives back what it took: the models it loaded, and the server it started.
const IDLE: Duration = Duration::from_secs(5 * 60);
/// How often the app looks for an idle server.
const SWEEP: Duration = Duration::from_secs(30);
/// How long Ollama keeps the model after a call, so the next window of the same meeting finds it loaded.
const KEEP_ALIVE: &str = "10m";

/// The model is not on the server.
pub const MODEL_MISSING: Code = "meetingsOwnModelMissing";
/// The model writes no text (an embedding model).
pub const NOT_TEXT: Code = "meetingsOwnNotText";
/// The model reads too little at once for the job.
pub const SHORT_CONTEXT: Code = "meetingsOwnShortContext";
/// The model does not see images, which shared screens need.
pub const NO_VISION: Code = "meetingsOwnNoVision";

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
    /// Why shared screens may not use it, or nothing.
    pub slides: Option<Code>,
}

impl OwnFit {
    pub fn new(writes: bool, sees: bool, context: u32) -> Self {
        let why = |least: u32| if !writes { Some(NOT_TEXT) } else if context < least { Some(SHORT_CONTEXT) } else { None };
        let slides = why(FORMAT_CONTEXT).or(if sees { None } else { Some(NO_VISION) });
        Self { context, format: why(FORMAT_CONTEXT), summary: why(SUMMARY_CONTEXT), slides }
    }

    fn for_role(&self, role: Role) -> Option<Code> {
        match role {
            Role::Format => self.format,
            Role::Summary => self.summary,
            Role::Slides => self.slides,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ollama,
    LmStudio,
}

impl From<Kind> for ModelServer {
    fn from(kind: Kind) -> Self {
        match kind {
            Kind::Ollama => ModelServer::Ollama,
            Kind::LmStudio => ModelServer::LmStudio,
        }
    }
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

fn client(timeout: Duration) -> Result<Client, Code> {
    upstream_client(None, timeout).map_err(|_| FAILED)
}

/// One server of the person's: how it is reached.
#[derive(Clone)]
struct Server {
    kind: Kind,
    /// The server's address with no path, such as `http://127.0.0.1:11434`.
    origin: String,
    key: Option<(Secret, KeyHeader)>,
}

impl Server {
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
}

/// What the app keeps of each own server it used, by address: the server it started, the models it loaded there (never one
/// that was loaded before), and when it was last used.
struct Kept {
    server: Server,
    started: Option<Box<dyn StartedServer>>,
    models: HashSet<String>,
    used: Instant,
    /// Calls that run now: an idle server has none.
    busy: usize,
}

fn kept() -> &'static Mutex<HashMap<String, Kept>> {
    static KEPT: OnceLock<Mutex<HashMap<String, Kept>>> = OnceLock::new();
    KEPT.get_or_init(|| {
        // One watch for every server, from the first use on.
        let _ = thread::Builder::new().name("own-model-servers".into()).spawn(|| loop {
            thread::sleep(SWEEP);
            sweep(false);
        });
        Mutex::default()
    })
}

/// A call to a server: it is busy until the call ends, and used when it ends.
struct InUse(String);

impl InUse {
    fn new(server: &Server) -> Self {
        let mut all = kept().lock().unwrap();
        let entry = all.entry(server.origin.clone()).or_insert_with(|| Kept { server: server.clone(), started: None, models: HashSet::new(), used: Instant::now(), busy: 0 });
        entry.busy += 1;
        Self(server.origin.clone())
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        if let Some(entry) = kept().lock().unwrap().get_mut(&self.0) {
            entry.busy = entry.busy.saturating_sub(1);
            entry.used = Instant::now();
        }
    }
}

/// Gives back what the app took on each server that nothing used for `IDLE`, or on every server when the app ends: the
/// models it loaded, and a server that it started, once no other model is loaded there (someone else uses it).
pub fn sweep(all_now: bool) {
    let idle: Vec<String> = {
        let all = kept().lock().unwrap();
        all.iter().filter(|(_, entry)| entry.busy == 0 && (all_now || entry.used.elapsed() >= IDLE)).map(|(origin, _)| origin.clone()).collect()
    };
    for origin in idle {
        let Some(mut entry) = kept().lock().unwrap().remove(&origin) else { continue };
        let Ok(client) = client(TIMEOUT_LIST) else { continue };
        let others = match entry.server.kind {
            Kind::Ollama => {
                for model in &entry.models {
                    let _ = entry.server.post(&client, "/api/generate", &json!({"model": model, "keep_alive": 0}));
                }
                entry.server.get(&client, "/api/ps").map(|running| running["models"].as_array().is_some_and(|models| !models.is_empty()))
            }
            Kind::LmStudio => {
                let ours: Vec<String> = {
                    let mut loaded = loaded_by_us().lock().unwrap();
                    let (ours, rest): (Vec<_>, Vec<_>) = loaded.drain(..).partition(|(server, _)| *server == origin);
                    *loaded = rest;
                    ours.into_iter().map(|(_, instance)| instance).collect()
                };
                for instance in &ours {
                    let _ = entry.server.post(&client, "/api/v1/models/unload", &json!({"instance_id": instance}));
                }
                entry.server.get(&client, "/api/v1/models").map(|listed| lmstudio_models(&listed).iter().any(|model| !lmstudio_loaded(model).is_empty()))
            }
        };
        match (entry.started.as_mut(), others) {
            // Another model is loaded: someone else uses the server. It stays, and is looked at again.
            (Some(_), Ok(true)) if !all_now => {
                let mut all = kept().lock().unwrap();
                match all.get_mut(&origin) {
                    // A call began meanwhile: it keeps the server that the app started.
                    Some(now) => now.started = entry.started.take(),
                    None => {
                        entry.models.clear();
                        entry.used = Instant::now();
                        all.insert(origin, entry);
                    }
                }
            }
            (Some(_), Ok(true)) => {}
            (Some(started), _) => started.stop(),
            (None, _) => {}
        }
    }
}

pub struct Own {
    server: Server,
    model: String,
    role: Role,
    /// Starts the server when it does not run, with the person's leave (`Settings::own_server_start`).
    starter: Option<Arc<dyn ModelServers>>,
    /// The context of this engine once it is known (`ready`): the model's, bounded by `WANTED_CONTEXT`.
    context: Mutex<Option<u32>>,
    /// Ollama: the model thinks, so a call turns its thinking off.
    thinks: Mutex<bool>,
    /// Ollama: the app loaded the model, so it says how long the model stays and unloads it when idle. A model that was loaded
    /// before keeps the person's own setting.
    ours: Mutex<bool>,
}

impl Own {
    pub fn new(kind: Kind, server: &ProviderServer, model: &str, key: Option<Secret>, role: Role, starter: Option<Arc<dyn ModelServers>>) -> Result<Self, Code> {
        let origin = match (&server.anthropic_url, &server.responses_url) {
            (Some(url), _) => url.trim_end_matches('/').to_owned(),
            (None, Some(url)) => url.trim_end_matches('/').trim_end_matches("/v1").to_owned(),
            (None, None) => return Err(NO_SERVER),
        };
        let server = Server { kind, origin, key: key.map(|key| (key, server.key_header)) };
        Ok(Self { server, model: model.to_owned(), role, starter, context: Mutex::new(None), thinks: Mutex::new(false), ours: Mutex::new(false) })
    }

    fn client(timeout: Duration) -> Result<Client, Code> {
        client(timeout)
    }

    /// What the model can do: Ollama's `/api/show`, or the model's entry in LM Studio's list.
    fn fit_of(&self, client: &Client, model: &str) -> Result<(OwnFit, Option<Value>), Code> {
        match self.server.kind {
            Kind::Ollama => {
                let shown = self.server.post(client, "/api/show", &json!({"model": model}))?;
                Ok((ollama_fit(&shown), Some(shown)))
            }
            Kind::LmStudio => {
                let listed = self.server.get(client, "/api/v1/models")?;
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
        let (fit, entry) = match self.fit_of(client, &self.model) {
            Err(UNREACHABLE) if self.starter.is_some() => {
                self.start(client)?;
                self.fit_of(client, &self.model)?
            }
            other => other?,
        };
        if let Some(why) = fit.for_role(self.role) {
            return Err(why);
        }
        let mut context = fit.context.min(WANTED_CONTEXT);
        if self.server.kind == Kind::Ollama {
            *self.thinks.lock().unwrap() = entry.as_ref().is_some_and(|shown| capabilities(shown).iter().any(|name| name == "thinking"));
            // A model that is loaded already is someone else's: it is used as it is, and never unloaded by the app.
            let loaded = self.server.get(client, "/api/ps").map(|running| ollama_running(&running).iter().any(|name| *name == self.model)).unwrap_or(false);
            let mut all = kept().lock().unwrap();
            let ours = all.get(&self.server.origin).is_some_and(|kept| kept.models.contains(&self.model));
            if !loaded || ours {
                *self.ours.lock().unwrap() = true;
                if let Some(kept) = all.get_mut(&self.server.origin) {
                    kept.models.insert(self.model.clone());
                }
            }
        }
        if self.server.kind == Kind::LmStudio {
            let loaded = entry.as_ref().map(lmstudio_loaded).unwrap_or_default();
            context = match loaded.into_iter().max() {
                Some(theirs) => theirs,
                None => {
                    let answer = self.server.post(client, "/api/v1/models/load", &json!({"model": self.model, "context_length": context, "echo_load_config": true}))?;
                    if let Some(instance) = answer["instance_id"].as_str() {
                        loaded_by_us().lock().unwrap().push((self.server.origin.clone(), instance.to_owned()));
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

    /// Starts the server, once for every call that finds it off, and waits until it answers.
    fn start(&self, client: &Client) -> Result<(), Code> {
        let starter = self.starter.as_ref().ok_or(UNREACHABLE)?;
        // Only a server on this device can be started, on the port the person set for it.
        let url = self.server.url("/")?;
        let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]" | "::1"));
        let port = url.port_or_known_default().filter(|_| local).ok_or(UNREACHABLE)?;
        let running = kept().lock().unwrap().get(&self.server.origin).is_some_and(|entry| entry.started.is_some());
        if !running {
            // Started with no lock held: the program may take a moment, and other calls and the sweep go on meanwhile.
            let mut started = starter.start(self.server.kind.into(), port)?;
            let mut all = kept().lock().unwrap();
            let entry = all.entry(self.server.origin.clone()).or_insert_with(|| Kept { server: self.server.clone(), started: None, models: HashSet::new(), used: Instant::now(), busy: 0 });
            if entry.started.is_none() {
                entry.started = Some(started);
            } else {
                // Another call started it first: one is enough.
                drop(all);
                started.stop();
            }
        }
        let probe = match self.server.kind {
            Kind::Ollama => "/api/version",
            Kind::LmStudio => "/api/v1/models",
        };
        let deadline = Instant::now() + START_WAIT;
        while Instant::now() < deadline {
            if self.server.get(client, probe).is_ok() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(500));
        }
        Err(UNREACHABLE)
    }

    fn call(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        let client = Self::client(TIMEOUT_CALL)?;
        let _in_use = InUse::new(&self.server);
        let context = self.ready(&client)?;
        let user = prompt.user_text();
        // Ollama takes pictures as base64 beside the text of the message; LM Studio as an OpenAI-compatible content part.
        let messages = match self.server.kind {
            Kind::Ollama => match prompt.image_base64() {
                Some(data) => json!([{"role": "system", "content": prompt.system}, {"role": "user", "content": user, "images": [data]}]),
                None => json!([{"role": "system", "content": prompt.system}, {"role": "user", "content": user}]),
            },
            Kind::LmStudio => json!([{"role": "system", "content": prompt.system}, {"role": "user", "content": prompt.chat_content()}]),
        };
        let (text, tokens) = match self.server.kind {
            Kind::Ollama => {
                let thinks = *self.thinks.lock().unwrap();
                let mut body = json!({
                    "model": self.model, "messages": messages, "stream": false,
                    // No penalty: a model's own file may set one (Qwen 3.5 ships presence_penalty 1.5), and a penalty on
                    // repeated tokens pushes a JSON answer off its keys.
                    "options": {"num_ctx": context, "num_predict": prompt.max_tokens, "temperature": 0, "repeat_penalty": 1.0, "presence_penalty": 0.0, "frequency_penalty": 0.0},
                });
                if thinks {
                    body["think"] = json!(false);
                }
                if *self.ours.lock().unwrap() {
                    body["keep_alive"] = json!(KEEP_ALIVE);
                }
                if let Some(schema) = &prompt.schema {
                    body["format"] = bounded(schema.clone());
                }
                let answer = self.server.post(&client, "/api/chat", &body)?;
                let tokens = Tokens {
                    known: answer.get("prompt_eval_count").is_some(),
                    input: answer["prompt_eval_count"].as_u64().unwrap_or(0),
                    output: answer["eval_count"].as_u64().unwrap_or(0),
                    cached: answer["prompt_eval_cached_count"].as_u64().unwrap_or(0),
                };
                // Ollama cuts a prompt longer than its context, or shifts it out while it writes, and says nothing: a call whose
                // prompt and answer filled the context lost part of it. One that fit is kept, however large its bound was.
                if tokens.input + tokens.output >= u64::from(context) {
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
                let response = self.server.authorize(client.post(self.server.url("/v1/chat/completions")?).json(&body))?.send().map_err(sent)?;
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
        // A server that is off is started for its list too, and given back after `IDLE` like after a call.
        let probe = if self.server.kind == Kind::Ollama { "/api/version" } else { "/api/v1/models" };
        if matches!(self.server.get(&client, probe), Err(UNREACHABLE)) && self.starter.is_some() {
            self.start(&client)?;
        }
        let choice = |id: &str, name: &str, fit: OwnFit| ModelChoice { id: id.to_owned(), name: name.chars().take(200).collect(), efforts: Vec::new(), cost: None, own: Some(fit), router: None, sees: None };
        let models = match self.server.kind {
            Kind::Ollama => {
                let tags = self.server.get(&client, "/api/tags")?;
                let names: Vec<String> = tags["models"].as_array().into_iter().flatten().filter_map(|entry| entry["name"].as_str().map(str::to_owned)).collect();
                names.iter().filter_map(|name| self.fit_of(&client, name).ok().map(|(fit, _)| choice(name, name, fit))).collect::<Vec<_>>()
            }
            Kind::LmStudio => {
                let listed = self.server.get(&client, "/api/v1/models")?;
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

/// The names of the models that Ollama has loaded now (`/api/ps`).
fn ollama_running(running: &Value) -> Vec<&str> {
    running["models"].as_array().into_iter().flatten().filter_map(|entry| entry["name"].as_str().or_else(|| entry["model"].as_str())).collect()
}

fn capabilities(shown: &Value) -> Vec<String> {
    shown["capabilities"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect()
}

/// Ollama's `/api/show`: `capabilities` holds `completion` for a model that writes and `vision` for one that sees images,
/// and `model_info` holds `<architecture>.context_length`.
pub fn ollama_fit(shown: &Value) -> OwnFit {
    let capabilities = capabilities(shown);
    let writes = capabilities.iter().any(|name| name == "completion");
    let sees = capabilities.iter().any(|name| name == "vision");
    let context = shown["model_info"]
        .as_object()
        .and_then(|info| info.iter().find(|(name, _)| name.ends_with(".context_length")).and_then(|(_, value)| value.as_u64()))
        .unwrap_or(0);
    OwnFit::new(writes, sees, context.min(u64::from(u32::MAX)) as u32)
}

fn lmstudio_models(listed: &Value) -> Vec<Value> {
    listed["models"].as_array().cloned().unwrap_or_default()
}

/// An entry of LM Studio's `/api/v1/models`: `type` is `llm` for a model that writes, `capabilities.vision` for one that sees
/// images, `max_context_length` its longest context.
pub fn lmstudio_fit(entry: &Value) -> OwnFit {
    let writes = entry["type"].as_str() == Some("llm");
    let sees = entry.pointer("/capabilities/vision").and_then(Value::as_bool) == Some(true);
    let context = entry["max_context_length"].as_u64().unwrap_or(0);
    OwnFit::new(writes, sees, context.min(u64::from(u32::MAX)) as u32)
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
        assert_eq!(ollama_fit(&shown), OwnFit { context: 262_144, format: None, summary: None, slides: Some(NO_VISION) });
        let seeing = json!({"capabilities": ["completion", "vision"], "model_info": {"gemma3.context_length": 131_072}});
        assert_eq!(ollama_fit(&seeing).slides, None);
        let small = json!({"capabilities": ["completion"], "model_info": {"llama.context_length": 8192}});
        assert_eq!(ollama_fit(&small), OwnFit { context: 8192, format: None, summary: Some(SHORT_CONTEXT), slides: Some(NO_VISION) });
        let embedding = json!({"capabilities": ["embedding"], "model_info": {"bert.context_length": 2048}});
        assert_eq!(ollama_fit(&embedding), OwnFit { context: 2048, format: Some(NOT_TEXT), summary: Some(NOT_TEXT), slides: Some(NOT_TEXT) });
        let entry = json!({"type": "llm", "key": "mistralai/ministral-3-8b", "max_context_length": 262_144, "loaded_instances": [{"id": "a", "config": {"context_length": 4096}}]});
        assert_eq!(lmstudio_fit(&entry), OwnFit { context: 262_144, format: None, summary: None, slides: Some(NO_VISION) });
        assert_eq!(lmstudio_fit(&json!({"type": "llm", "max_context_length": 131_072, "capabilities": {"vision": true}})).slides, None);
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
    fn a_server_that_is_off_is_started_only_with_leave_and_says_when_it_is_not_installed() {
        // Port 9 of this machine answers nothing.
        let server = ProviderServer { anthropic_url: Some("http://127.0.0.1:9".into()), ..crate::providers::sample_server() };
        let prompt = Prompt::new("Answer ok", 8).trusted("test");
        let without = Own::new(Kind::Ollama, &server, "m", None, Role::Format, None).unwrap();
        assert_eq!(without.counted(&prompt).unwrap_err(), UNREACHABLE);
        let fake = crate::platform::fake::ModelServers { refuse: Some(crate::platform::SERVER_NOT_INSTALLED), ..Default::default() };
        let missing = Own::new(Kind::Ollama, &server, "m", None, Role::Format, Some(Arc::new(fake))).unwrap();
        assert_eq!(missing.counted(&prompt).unwrap_err(), crate::platform::SERVER_NOT_INSTALLED);
    }

    #[test]
    fn the_budget_follows_the_context_and_never_passes_what_a_small_model_reads_well() {
        let server = ProviderServer { anthropic_url: Some("http://127.0.0.1:11434".into()), ..crate::providers::sample_server() };
        let own = Own::new(Kind::Ollama, &server, "m", None, Role::Summary, None).unwrap();
        assert_eq!(own.server.origin, "http://127.0.0.1:11434");
        assert_eq!(own.budget(), MOST_CHARS);
        *own.context.lock().unwrap() = Some(SUMMARY_CONTEXT);
        assert_eq!(own.budget(), (SUMMARY_CONTEXT - RESERVED_TOKENS) as usize * CHARS_PER_TOKEN);
    }

    /// An Ollama on a port of this machine that answers what the app asks, and keeps each request it got (path and body).
    /// The requests a fake server got: each path and its body.
    type Seen = Arc<Mutex<Vec<(String, Value)>>>;

    fn fake_ollama(loaded: &'static [&'static str], prompt_tokens: u64) -> (String, Seen) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let seen: Seen = Arc::default();
        let log = seen.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let path = first.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                std::io::Read::read_exact(&mut reader, &mut body).unwrap();
                log.lock().unwrap().push((path.clone(), serde_json::from_slice(&body).unwrap_or(Value::Null)));
                let answer = match path.as_str() {
                    "/api/show" => json!({"capabilities": ["completion"], "model_info": {"llama.context_length": 131_072}}),
                    "/api/ps" => json!({"models": loaded.iter().map(|name| json!({"name": name})).collect::<Vec<_>>()}),
                    "/api/chat" => json!({"message": {"content": "ok"}, "done_reason": "stop", "prompt_eval_count": prompt_tokens, "eval_count": 2000}),
                    _ => json!({}),
                };
                let text = answer.to_string();
                let mut stream = stream;
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
            }
        });
        (origin, seen)
    }

    fn own_on(origin: &str, model: &str) -> Own {
        let server = ProviderServer { anthropic_url: Some(origin.to_owned()), ..crate::providers::sample_server() };
        Own::new(Kind::Ollama, &server, model, None, Role::Summary, None).unwrap()
    }

    // sweep(true) drains the process-wide registry, including another test's servers.
    // Keep each fake server alive through its own cleanup and assertions.
    static MODEL_SWEEP: Mutex<()> = Mutex::new(());

    #[test]
    fn a_model_that_was_loaded_before_keeps_its_own_setting_and_is_never_unloaded_but_one_the_app_loaded_is() {
        let _guard = MODEL_SWEEP.lock().unwrap();
        let prompt = Prompt::new("Answer ok", 8000).trusted("hello");
        let (theirs, seen) = fake_ollama(&["qwen3.5:9b"], 6000);
        own_on(&theirs, "qwen3.5:9b").counted(&prompt).unwrap();
        sweep(true);
        let calls = seen.lock().unwrap().clone();
        let chat = calls.iter().find(|(path, _)| path == "/api/chat").unwrap();
        assert!(chat.1.get("keep_alive").is_none(), "the person's own keep-alive stands");
        assert!(!calls.iter().any(|(path, _)| path == "/api/generate"), "nothing of theirs is unloaded");

        let (mine, seen) = fake_ollama(&[], 6000);
        own_on(&mine, "ministral-3:8b").counted(&prompt).unwrap();
        sweep(true);
        let calls = seen.lock().unwrap().clone();
        assert_eq!(calls.iter().find(|(path, _)| path == "/api/chat").unwrap().1["keep_alive"], json!(KEEP_ALIVE));
        assert!(calls.iter().any(|(path, body)| path == "/api/generate" && body["model"] == "ministral-3:8b" && body["keep_alive"] == 0), "what the app loaded, it unloads");
    }

    #[test]
    fn an_answer_that_fit_the_context_is_kept_however_large_its_bound_and_one_that_filled_it_is_too_long() {
        let _guard = MODEL_SWEEP.lock().unwrap();
        // 24,000 tokens in and a bound of 8,000 pass the context of 32,768 only on paper: 2,000 were written, nothing was cut.
        let prompt = Prompt::new("Answer ok", 8000).trusted("hello");
        let (fit, _) = fake_ollama(&[], 24_000);
        assert_eq!(own_on(&fit, "m").counted(&prompt).map(|(text, _)| text), Ok("ok".to_owned()));
        let (full, _) = fake_ollama(&[], u64::from(WANTED_CONTEXT) - 1000);
        assert_eq!(own_on(&full, "m").counted(&prompt).unwrap_err(), TOO_LONG);
        sweep(true);
    }

}
