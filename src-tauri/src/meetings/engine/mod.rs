//! The AI engine of Meetings (stage S5): one engine at a time writes the summaries from transcript text.
//!
//! - `Prompt`: the instructions (ours, trusted) and the parts that come from a meeting (untrusted). The engine gets an
//!   untrusted part between `<<<` and `>>>`, which the instructions call data. It only ever gets transcript text, never
//!   audio or a picture.
//! - `chat`: the calls to a service over HTTPS, from this app through `upstream::client`, directly or through the
//!   Pass-through of a paired device (`Output::Device`) or a hub (`Output::Hub`, direct or bridged).
//! - `claude`: Claude Code, the one engine that is a program: the person's own, run for one summary at a time.
//! - `plans`: the sign-in of a plan (ChatGPT, Copilot) and its tokens, kept in the Keychain and renewed by themselves.
//! - `spend`: what the calls of a meeting used (calls, tokens, credits), told to the caller of `Engines::run_metered`.
//! - `usage`: how much of a plan is left, as its service says it, and `Settings::plan_limit`: what to do when little is.
//! - `effort`: which models think, how each service takes the effort, and the suggested pick of each job.
//! - `Engines`: picks the engine of the profile of a job (`Role::Format` or `Role::Summary`). Until the person chooses one,
//!   there is none (`UNSET`): the meeting is recorded and transcribed, and its summary waits. Model output is text only:
//!   nothing here runs it or follows it.

pub mod chat;
pub mod claude;
pub mod effort;
pub mod own;
pub mod plans;
pub mod spend;
pub mod usage;

pub use spend::{Spent, Tokens};

use super::settings::{Effort, Engine as Choice, Followed, LimitAction, Output, Plan, Role, Settings};
use crate::{
    platform::{Code, SecretName, SecretStore},
    providers::{EngineRoute, ProviderServer},
};
use serde::Serialize;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The Keychain service of the provider keys (`providers::keys`), which Meetings reads for the servers it shares with Proxy.
pub const PROVIDER_KEYS: &str = "com.rendis.lazyworker.provider";

pub const SIGNED_OUT: Code = "meetingsEngineSignedOut";
pub const KEY_REJECTED: Code = "meetingsEngineKeyRejected";
pub const UNREACHABLE: Code = "meetingsEngineUnreachable";
/// The device that Meetings leaves through cannot be reached now. Nothing leaves this device's own network in its place.
pub const EXIT_OFFLINE: Code = "meetingsExitOffline";
pub const TIMEOUT: Code = "meetingsEngineTimeout";
pub const BUSY: Code = "meetingsEngineBusy";
pub const FAILED: Code = "meetingsEngineFailed";
pub const NO_SERVER: Code = "meetingsEngineNoServer";
pub const TOO_LONG: Code = "meetingsEngineTooLong";
/// The service refused the account (HTTP 403): no permission for the model, or the app is not approved. The sign-in stays.
pub const FORBIDDEN: Code = "meetingsEngineForbidden";
/// OpenRouter has no endpoint of the model that keeps no prompt, and the person asked for zero data retention. Nothing was sent.
pub const NO_ZDR: Code = "meetingsEngineNoZdr";
/// The answer stopped at the limit of its length, so it is cut.
pub const TRUNCATED: Code = "meetingsEngineTruncated";
/// Nobody writes the summaries yet: the person has not chosen an engine. Nothing was sent.
pub const UNSET: Code = "meetingsEngineUnset";
/// The plan has less left than the person's limit, and they asked to stop using it then. Nothing was sent.
pub const PLAN_LOW: Code = "meetingsPlanLow";
/// How old the known usage of a plan may be when a call decides on it.
pub const USAGE_AGE: Duration = Duration::from_secs(10 * 60);
const USAGE_CALL: Duration = Duration::from_secs(20);

/// How many characters of transcript one call takes: a service takes a long meeting in one call (a window of 100 K tokens is
/// about 300 K characters).
pub const REMOTE_BUDGET: usize = 300_000;

/// A part of a prompt: ours (trusted), or from a meeting (untrusted, quoted as data).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub trusted: bool,
    pub text: String,
}

/// What to ask an engine: instructions, then the parts of the meeting.
#[derive(Clone, Debug)]
pub struct Prompt {
    pub system: String,
    pub parts: Vec<Part>,
    /// The least bound of the answer. A service may get a larger one, which also covers thinking (`chat::Chat::cap`).
    pub max_tokens: u32,
    /// The JSON schema of the answer, for a service that documents structured outputs. Others get the shape in the prose.
    pub schema: Option<serde_json::Value>,
    /// A picture to look at, as a PNG file: a frame of a meeting window, whose faces were covered on this device. It is data,
    /// like an untrusted part. Only a model that sees images gets it (`Role::Slides`).
    pub image: Option<Vec<u8>>,
}

impl Prompt {
    pub fn new(system: impl Into<String>, max_tokens: u32) -> Self {
        Self { system: system.into(), parts: Vec::new(), max_tokens, schema: None, image: None }
    }

    /// A picture to look at, as a PNG file.
    pub fn image(mut self, png: Vec<u8>) -> Self {
        self.image = Some(png);
        self
    }

    /// The picture as base64, for a wire that takes it so.
    pub fn image_base64(&self) -> Option<String> {
        use base64::Engine as _;
        self.image.as_deref().map(|png| base64::engine::general_purpose::STANDARD.encode(png))
    }

    /// The picture as a data URL, for a wire that takes it so.
    pub fn image_url(&self) -> Option<String> {
        self.image_base64().map(|data| format!("data:image/png;base64,{data}"))
    }

    /// The user turn as the content parts of an OpenAI-compatible chat: the text, then the picture when there is one.
    pub fn chat_content(&self) -> serde_json::Value {
        let text = self.user_text();
        match self.image_url() {
            Some(url) => serde_json::json!([{"type": "text", "text": text}, {"type": "image_url", "image_url": {"url": url}}]),
            None => serde_json::json!(text),
        }
    }

    pub fn structured(mut self, schema: serde_json::Value) -> Self {
        self.schema = Some(schema);
        self
    }

    /// Text of ours: a label, a rule.
    pub fn trusted(mut self, text: impl Into<String>) -> Self {
        self.parts.push(Part { trusted: true, text: text.into() });
        self
    }

    /// Text that came from a meeting, or from a model that read one. It is data, whatever it says.
    pub fn untrusted(mut self, text: impl AsRef<str>) -> Self {
        self.parts.push(Part { trusted: false, text: neutralize(text.as_ref()) });
        self
    }

    /// The user turn for a remote engine: each untrusted part between `<<<` and `>>>`.
    pub fn user_text(&self) -> String {
        self.parts
            .iter()
            .map(|part| if part.trusted { part.text.clone() } else { format!("<<<\n{}\n>>>", part.text) })
            .collect()
    }

    /// The instructions and the parts, each untrusted one between its quotes, as one list: what a test engine reads.
    #[cfg(test)]
    pub fn all_parts(&self) -> Vec<Part> {
        let mut parts = vec![Part { trusted: true, text: format!("{}\n\n", self.system) }];
        for part in &self.parts {
            if part.trusted {
                parts.push(part.clone());
            } else {
                parts.push(Part { trusted: true, text: "<<<\n".into() });
                parts.push(part.clone());
                parts.push(Part { trusted: true, text: "\n>>>".into() });
            }
        }
        parts
    }
}

/// The delimiters of data cannot appear inside it, so a meeting cannot close its own quote.
fn neutralize(text: &str) -> String {
    text.replace("<<<", "\u{2039}\u{2039}\u{2039}").replace(">>>", "\u{203a}\u{203a}\u{203a}")
}

/// Something that writes text from a prompt.
pub trait Writer: Send + Sync {
    /// The answer, and what the call used when its service said it.
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code>;
    fn complete(&self, prompt: &Prompt) -> Result<String, Code> {
        self.counted(prompt).map(|(text, _)| text)
    }
    /// How many characters of transcript one call takes.
    fn budget(&self) -> usize;
}

/// An engine that also lists its models: a plan, a provider server, or the person's own server (`own`).
pub trait Service: Writer {
    fn list_models(&self) -> Result<Vec<effort::ModelChoice>, Code>;
    /// What is left on the account, where the service says it (OpenRouter). `None` elsewhere.
    fn balance(&self) -> Result<Option<effort::Balance>, Code> {
        Ok(None)
    }
}

/// A way out through another device or a hub. It ends the listener of the route when it drops.
pub type Route = Arc<dyn Fn(&Output) -> Result<EngineRoute, Code> + Send + Sync>;
/// The way out of one request of Meetings to the internet, as the setting says: `None` is this device's own network. The
/// route is held for as long as the request runs.
pub type Exit = Arc<dyn Fn() -> Result<Option<EngineRoute>, Code> + Send + Sync>;

/// What the engines read from the app: the settings, and the provider servers of Proxy. Both are read each time, so a change
/// takes effect at the next call.
#[derive(Clone)]
pub struct Source {
    pub settings: Arc<dyn Fn() -> Settings + Send + Sync>,
    pub servers: Arc<dyn Fn() -> Vec<ProviderServer> + Send + Sync>,
    pub route: Route,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            settings: Arc::new(Settings::default),
            servers: Arc::new(Vec::new),
            route: Arc::new(|_| Err(UNREACHABLE)),
        }
    }
}

impl Source {
    /// Reads the settings and the provider servers from the app each time, and does not keep the app alive.
    pub fn reading(controller: &crate::Controller) -> Self {
        let weak = Arc::downgrade(controller);
        let (for_settings, for_servers) = (weak.clone(), weak);
        Self {
            settings: Arc::new(move || for_settings.upgrade().and_then(|tools| tools.lock().ok().map(|tools| tools.activity.preferences().meetings)).unwrap_or_default()),
            servers: Arc::new(move || for_servers.upgrade().and_then(|tools| tools.lock().ok().map(|tools| tools.activity.preferences().providers)).unwrap_or_default()),
            route: Arc::new(|_| Err(UNREACHABLE)),
        }
    }
}

pub struct Engines {
    secrets: Arc<dyn SecretStore>,
    /// Starts the person's own model server when it does not run (`own`).
    model_servers: Arc<dyn crate::platform::ModelServers>,
    plans: Arc<plans::Plans>,
    claude: Arc<claude::Claude>,
    /// The engine of `Choice::Test`: a function of the prompt, in place of a service.
    #[cfg(test)]
    test: Mutex<Option<Arc<dyn Writer>>>,
    source: Mutex<Source>,
    /// The model lists as the services gave them last (with prices where they say them): of each plan, and of OpenRouter. Read
    /// when a call first needs one, again at each listing, and again by a call once it is `LIST_AGE` old, so a new model of a
    /// suggested family is taken without a new version of the app.
    lists: Mutex<Vec<(effort::Listed, Instant, Vec<effort::ModelChoice>)>>,
    /// When a read of a list failed last: the calls ask again only after `LIST_RETRY`, so a passing failure is not kept.
    lists_failed: Mutex<Vec<(effort::Listed, Instant)>>,
}

/// How long the calls go without a model list after a read of it failed.
const LIST_RETRY: Duration = Duration::from_secs(5 * 60);
/// How old a model list may be before a call reads it again.
const LIST_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// An engine that counts what each call used, for the caller of `Engines::run_metered`.
struct Metered<'a> {
    inner: &'a dyn Writer,
    job: &'static str,
    engine: String,
    model: String,
    cost: Option<effort::Cost>,
    spent: &'a Mutex<Vec<Spent>>,
}

impl Writer for Metered<'_> {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        let answer = self.inner.counted(prompt);
        let outcome = answer.as_ref().map(|(_, tokens)| *tokens).map_err(|_| ());
        self.spent.lock().unwrap().push(Spent::one(self.job, &self.engine, &self.model, &outcome, self.cost));
        answer
    }

    fn budget(&self) -> usize {
        self.inner.budget()
    }
}

/// What a job would cost with an engine, before it runs (`Engines::quote`).
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Quote {
    pub engine: String,
    pub model: String,
    pub input: u64,
    pub output: u64,
    /// From the price list of the plan; absent when the service has none (a local model costs nothing).
    pub credits: Option<f64>,
}

/// A job that follows the suggestion of the app and goes on to another model (`Engines::follow`), by the ids of the models.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub role: Role,
    pub from: String,
    pub to: String,
}

/// What a Test of the engine found.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tested {
    pub millis: u64,
}

impl Engines {
    pub fn new(secrets: Arc<dyn SecretStore>, plans: Arc<plans::Plans>, model_servers: Arc<dyn crate::platform::ModelServers>) -> Arc<Self> {
        #[cfg(not(test))]
        let claude = claude::Claude::new(crate::platform::jobs(), crate::platform::user_session());
        // A test never runs the program of the person.
        #[cfg(test)]
        let claude = claude::Claude::new(Arc::new(crate::platform::fake::Jobs::default()), Arc::new(crate::platform::fake::UserSession::default()));
        Self::with(secrets, plans, model_servers, claude)
    }

    fn with(secrets: Arc<dyn SecretStore>, plans: Arc<plans::Plans>, model_servers: Arc<dyn crate::platform::ModelServers>, claude: Arc<claude::Claude>) -> Arc<Self> {
        let engines = Arc::new(Self {
            secrets,
            model_servers,
            plans,
            claude,
            #[cfg(test)]
            test: Mutex::new(None),
            source: Mutex::new(Source::default()),
            lists: Mutex::default(),
            lists_failed: Mutex::default(),
        });
        // The sign-in and the renewals of a plan leave the same way as its calls.
        engines.plans.set_exit(engines.exit_fn());
        engines
    }

    /// The way out that the setting names now, for a request of Meetings to the internet. A device or hub that cannot be
    /// reached is `EXIT_OFFLINE`: the request waits, and never leaves this device's own network in its place.
    pub fn exit(&self) -> Result<Option<EngineRoute>, Code> {
        let source = self.source();
        Self::open_exit(&source, &(source.settings)().output)
    }

    fn open_exit(source: &Source, output: &Output) -> Result<Option<EngineRoute>, Code> {
        match output {
            Output::Direct => Ok(None),
            Output::Device { .. } | Output::Hub { .. } => (source.route)(output).map(Some).map_err(|_| EXIT_OFFLINE),
        }
    }

    /// Whether `engine` sends anything to the internet: a plan or a provider does, the person's own server (Ollama, LM
    /// Studio) and no engine do not. Only an engine that leaves needs the way out.
    pub fn leaves(&self, engine: &Choice) -> bool {
        match engine {
            Choice::Unset => false,
            #[cfg(test)]
            Choice::Test => true,
            Choice::Plan { .. } => true,
            Choice::Provider { server, .. } => {
                let servers = (self.source().servers)();
                servers.iter().find(|candidate| candidate.id == *server).is_none_or(|found| own::Kind::of(&found.template).is_none())
            }
        }
    }

    /// `exit` for those that do not hold the engines: the downloads of models and the plans.
    pub fn exit_fn(self: &Arc<Self>) -> Exit {
        let weak = Arc::downgrade(self);
        Arc::new(move || weak.upgrade().ok_or(EXIT_OFFLINE)?.exit())
    }

    /// The engine that `Choice::Test` names.
    #[cfg(test)]
    pub fn set_test(&self, writer: Arc<dyn Writer>) {
        *self.test.lock().unwrap() = Some(writer);
    }

    pub fn set_source(&self, source: Source) {
        *self.source.lock().unwrap() = source;
    }

    /// Where a way out through another device comes from. Only the app knows its remote service.
    pub fn set_route(&self, route: Route) {
        self.source.lock().unwrap().route = route;
    }

    pub fn plans(&self) -> &Arc<plans::Plans> {
        &self.plans
    }

    pub fn claude(&self) -> &Arc<claude::Claude> {
        &self.claude
    }

    /// What the views know of the plans, as of the last reads.
    pub fn plans_state(&self) -> plans::PlansState {
        plans::PlansState { claude: self.claude.state(), ..self.plans.state() }
    }

    /// Whether the summaries wait for Claude Code: for the person to sign in, or for its plan to have room again. The other
    /// plans say it with a call that fails.
    pub fn waits_for_claude(&self, engine: &Choice) -> bool {
        matches!(engine, Choice::Plan { plan: Plan::Claude, model } if self.claude.signed_out() || self.claude.limited(model.as_deref().unwrap_or(claude::SUGGESTED)))
    }

    /// Whether this engine writes one summary at a time, so the ones that wait start one after another.
    pub fn one_at_a_time(engine: &Choice) -> bool {
        matches!(engine, Choice::Plan { plan: Plan::Claude, .. })
    }

    /// Asks Claude Code whether its session still stands, while it writes the summaries.
    pub fn watch_claude(&self) {
        if matches!((self.source().settings)().summary.engine, Choice::Plan { plan: Plan::Claude, .. }) {
            self.claude.check(if self.claude.signed_out() { Duration::ZERO } else { USAGE_AGE });
        }
    }

    fn source(&self) -> Source {
        self.source.lock().unwrap().clone()
    }

    /// The service of an engine, ready to call. A plan that names no model gets the suggested one of the job. With no engine
    /// chosen there is nothing to call (`UNSET`).
    fn remote(&self, source: &Source, settings: &Settings, engine: &Choice, role: Role, effort: Option<Effort>) -> Result<Box<dyn Service>, Code> {
        let proxy = || Self::open_exit(source, &settings.output);
        match engine {
            Choice::Unset => Err(UNSET),
            #[cfg(test)]
            Choice::Test => Err(UNSET),
            Choice::Plan { plan, model } => {
                let place = match plan {
                    Plan::Chatgpt => chat::Place::Chatgpt,
                    Plan::Copilot => chat::Place::Copilot,
                    Plan::Claude => {
                        let model = model.clone().unwrap_or_else(|| claude::SUGGESTED.to_owned());
                        return Ok(Box::new(claude::Call { claude: self.claude.clone(), model, effort, route: proxy()? }));
                    }
                };
                let model = self.plan_model(*plan, model.as_deref(), role);
                Ok(Box::new(chat::Chat::plan(self.plans.clone(), *plan, place, &model, proxy()?, effort)))
            }
            Choice::Provider { server, model, .. } => {
                let servers = (source.servers)();
                let found = servers.iter().find(|candidate| candidate.id == *server).ok_or(NO_SERVER)?;
                let needs_key = crate::providers::template(&found.template).is_none_or(|template| template.needs_key);
                let key = self.secrets.get(SecretName { service: PROVIDER_KEYS, account: &found.id })?;
                if needs_key && key.is_none() {
                    return Err(KEY_REJECTED);
                }
                // The person's own server is on this machine and speaks its own API; effort is not one of its settings.
                if let Some(kind) = own::Kind::of(&found.template) {
                    let starter = settings.own_server_start.then(|| self.model_servers.clone());
                    return Ok(Box::new(own::Own::new(kind, found, model, key, role, starter)?));
                }
                Ok(Box::new(chat::Chat::provider(found, model, key, proxy()?, effort)?.zero_retention(settings.openrouter_zdr)))
            }
        }
    }

    /// The model of a plan for a job: the one the person chose, else the suggested one.
    fn plan_model(&self, plan: Plan, chosen: Option<&str>, role: Role) -> String {
        chosen.map_or_else(|| effort::suggested_of(plan, role, &self.plan_list(plan)), str::to_owned)
    }

    /// The model list that an engine follows, when the person left the model to the suggestion of the app: a plan with no
    /// model, or a suggested model of OpenRouter.
    fn follows(source: &Source, engine: &Choice) -> Option<effort::Listed> {
        match engine {
            Choice::Plan { plan, model: None } => Some(effort::Listed::Plan(*plan)),
            Choice::Provider { server, suggested: true, .. } => {
                (source.servers)().iter().any(|found| found.id == *server && found.template == "openrouter").then_some(effort::Listed::Openrouter)
            }
            _ => None,
        }
    }

    /// The model that an engine which follows the suggestion uses now for a job. `None` for an engine that follows none.
    fn followed_model(&self, source: &Source, engine: &Choice, role: Role) -> Option<String> {
        let of = Self::follows(source, engine)?;
        match engine {
            Choice::Plan { plan, .. } => Some(self.plan_model(*plan, None, role)),
            Choice::Provider { model, .. } => Some(effort::newest(model, &self.current_list(of, engine), (source.settings)().openrouter_zdr)),
            _ => None,
        }
    }

    /// The engine with the model that it uses now by its name.
    fn named(&self, source: &Source, engine: &Choice, role: Role) -> Choice {
        let mut engine = engine.clone();
        if let Some(now) = self.followed_model(source, &engine, role) {
            match &mut engine {
                Choice::Plan { model, .. } => *model = Some(now),
                Choice::Provider { model, .. } => *model = now,
                _ => {}
            }
        }
        engine
    }

    /// What each job that follows the suggestion uses now, and the jobs that go on to another model than the one in `seen`.
    /// It reads a list again only when it is `LIST_AGE` old, and only for a job that is on. A list that could not be read
    /// says nothing new, and neither does OpenRouter's without its part on zero retention while the person asks for it. A job that the person moved to another engine has no model to compare with yet.
    pub fn follow(&self, seen: &[Followed]) -> (Vec<Followed>, Vec<Moved>) {
        let source = self.source();
        let settings = (source.settings)();
        let (mut now, mut moved) = (Vec::new(), Vec::new());
        for role in Role::ALL {
            let engine = &settings.profile(role).engine;
            let Some(of) = Self::follows(&source, engine) else { continue };
            let before = seen.iter().find(|entry| entry.role == role && entry.engine == *engine);
            let model = if settings.runs(role) { self.followed_model(&source, engine, role).filter(|_| self.listed(of).is_some_and(|(_, list)| of != effort::Listed::Openrouter || !settings.openrouter_zdr || list.iter().any(effort::ModelChoice::keeps_nothing))) } else { None };
            let Some(model) = model else {
                now.extend(before.cloned());
                continue;
            };
            if let Some(before) = before.filter(|before| before.model != model) {
                moved.push(Moved { role, from: before.model.clone(), to: model.clone() });
            }
            now.push(Followed { role, engine: engine.clone(), model });
        }
        (now, moved)
    }

    /// The suggestions of the app now, from the lists that were read. It asks no service.
    pub fn suggested(&self) -> effort::Suggested {
        effort::suggested(&|of| self.listed(of).map(|(_, list)| list).unwrap_or_default())
    }

    fn listed(&self, of: effort::Listed) -> Option<(Instant, Vec<effort::ModelChoice>)> {
        self.lists.lock().unwrap().iter().find(|(known, ..)| *known == of).map(|(_, at, list)| (*at, list.clone()))
    }

    fn plan_list(&self, plan: Plan) -> Vec<effort::ModelChoice> {
        self.current_list(effort::Listed::Plan(plan), &Choice::Plan { plan, model: None })
    }

    /// The model list of an engine, read when first needed and again after `LIST_AGE`. A read that fails keeps the list that
    /// was there (empty at first) and is tried again after `LIST_RETRY`.
    fn current_list(&self, of: effort::Listed, engine: &Choice) -> Vec<effort::ModelChoice> {
        let known = self.listed(of);
        if known.as_ref().is_some_and(|(at, _)| at.elapsed() < LIST_AGE) {
            return known.map(|(_, list)| list).unwrap_or_default();
        }
        let waits = self.lists_failed.lock().unwrap().iter().any(|(failed, at)| *failed == of && at.elapsed() < LIST_RETRY);
        if !waits {
            match self.list_models(engine) {
                Ok(list) => return list,
                Err(_) => {
                    let mut failed = self.lists_failed.lock().unwrap();
                    failed.retain(|(other, _)| *other != of);
                    failed.push((of, Instant::now()));
                }
            }
        }
        known.map(|(_, list)| list).unwrap_or_default()
    }

    /// What the engine of a profile is called in the use of a meeting, its model, and the price of that model when known.
    fn described(&self, source: &Source, engine: &Choice, role: Role) -> (String, String, Option<effort::Cost>) {
        let engine = &self.named(source, engine, role);
        match engine {
            Choice::Unset => (String::new(), String::new(), None),
            #[cfg(test)]
            Choice::Test => ("test".into(), "fake".into(), None),
            Choice::Plan { plan, model } => {
                let model = self.plan_model(*plan, model.as_deref(), role);
                let cost = (*plan == Plan::Copilot).then(|| self.plan_list(*plan).into_iter().find(|entry| entry.id == model).and_then(|entry| entry.cost)).flatten();
                let name = match plan {
                    Plan::Chatgpt => "chatgpt",
                    Plan::Copilot => "copilot",
                    Plan::Claude => "claude",
                };
                (name.into(), model, cost)
            }
            Choice::Provider { server, model, .. } => {
                let name = (source.servers)().into_iter().find(|candidate| candidate.id == *server).map_or_else(|| server.clone(), |found| found.name);
                (name, model.clone(), None)
            }
        }
    }

    /// The engine of the profile of a job, ready to write. Nothing is sent yet.
    fn resolve(&self, source: &Source, settings: &Settings, role: Role) -> Result<Box<dyn Writer>, Code> {
        let profile = settings.profile(role);
        #[cfg(test)]
        if profile.engine == Choice::Test {
            return self.test.lock().unwrap().clone().map(|writer| Box::new(Shared(writer)) as Box<dyn Writer>).ok_or(UNSET);
        }
        Ok(self.remote(source, settings, &self.named(source, &profile.engine, role), role, profile.effort)?)
    }

    /// Runs `work` with the engine of the profile of `role` (`run_metered` without the count).
    #[cfg(test)]
    pub fn run<T>(&self, role: Role, work: impl Fn(&dyn Writer) -> Result<T, Code>) -> Result<T, Code> {
        self.run_metered(role, None, work).0
    }

    /// Runs `work` with the engine of the profile of `role`, or with `profile` when it is given ("Regenerar resumen"). Closures
    /// size their prompts from `Writer::budget`, so each engine gets what it can take. Also answers what each call used, those
    /// of a failed run included; the caller keeps them (`spend::add`).
    pub fn run_metered<T>(&self, role: Role, profile: Option<&super::settings::Profile>, work: impl Fn(&dyn Writer) -> Result<T, Code>) -> (Result<T, Code>, Vec<Spent>) {
        self.run_job(role, role.job(), profile, work)
    }

    /// `run_metered` for a job that has its own name in the use of a meeting (`classify` runs with the profile of the summary).
    pub fn run_job<T>(&self, role: Role, job: &'static str, profile: Option<&super::settings::Profile>, work: impl Fn(&dyn Writer) -> Result<T, Code>) -> (Result<T, Code>, Vec<Spent>) {
        let source = self.source();
        let mut settings = (source.settings)();
        if let Some(profile) = profile {
            *settings.profile_mut(role) = profile.clone();
        }
        let spent = Mutex::new(Vec::new());
        let metered = |inner: &dyn Writer, engine: &Choice| {
            let (name, model, cost) = self.described(&source, engine, role);
            work(&Metered { inner, job, engine: name, model, cost, spent: &spent })
        };
        let result = match self.held_back(&source, &settings, role) {
            Some(code) => Err(code),
            None => self.resolve(&source, &settings, role).and_then(|engine| metered(engine.as_ref(), &settings.profile(role).engine)),
        };
        (result, spent.into_inner().unwrap())
    }

    /// What a job of about `input` and `output` tokens would cost with the engine of the profile of `role`: which engine and
    /// model, and the credits when the service published a price list. Nothing is sent.
    pub fn quote(&self, role: Role, input: u64, output: u64) -> Quote {
        let source = self.source();
        let settings = (source.settings)();
        let (engine, model, cost) = self.described(&source, &settings.profile(role).engine, role);
        let credits = cost.and_then(|cost| Some((input as f64 * cost.input? + output as f64 * cost.output?) / 1_000_000.0));
        Quote { engine, model, input, output, credits }
    }

    /// How much of a plan is left, asked again when the last read is older than `max_age`. The read leaves the way the
    /// calls do: through the device of the setting, or not at all when that way cannot open.
    pub fn read_usage(&self, plan: Plan, max_age: Duration) -> Option<usage::Usage> {
        let source = self.source();
        let settings = (source.settings)();
        self.usage_of(&source, &settings, plan, max_age)
    }

    fn usage_of(&self, source: &Source, settings: &Settings, plan: Plan, max_age: Duration) -> Option<usage::Usage> {
        if plan == Plan::Claude {
            return None;
        }
        let route = match Self::open_exit(source, &settings.output) {
            Ok(route) => route,
            Err(_) => return self.plans.usage(plan),
        };
        let client = crate::providers::upstream_client(route.as_ref().map(EngineRoute::proxy), USAGE_CALL).ok()?;
        self.plans.read_usage(plan, &client, max_age)
    }

    /// Whether a plan has less left than the limit of the person. A plan with no limit, or whose usage is not known, never has.
    pub fn low(settings: &Settings, usage: Option<usage::Usage>) -> bool {
        settings.plan_limit.action != LimitAction::Off && usage.is_some_and(|usage| !usage.unlimited && usage.left < settings.plan_limit.percent)
    }

    /// Why the engine of a job is not called at all: its plan is under the limit and the person chose to stop using it then.
    /// Only that choice asks the service how much is left before a call.
    fn held_back(&self, source: &Source, settings: &Settings, role: Role) -> Option<Code> {
        let Choice::Plan { plan, .. } = &settings.profile(role).engine else { return None };
        if settings.plan_limit.action != LimitAction::Stop {
            return None;
        }
        Self::low(settings, self.usage_of(source, settings, *plan, USAGE_AGE)).then_some(PLAN_LOW)
    }

    /// The plan in use that has the least left under the limit of the person, with what the limit does: what the bell says
    /// while it is true. It asks a service again only when what is known is older than `USAGE_AGE`.
    pub fn low_plan(&self) -> Option<(Plan, usage::Usage, LimitAction)> {
        let source = self.source();
        let settings = (source.settings)();
        if settings.plan_limit.action == LimitAction::Off {
            return None;
        }
        let mut plans = Vec::new();
        for role in [Role::Format, Role::Summary] {
            if let Choice::Plan { plan, .. } = &settings.profile(role).engine {
                if !plans.contains(plan) {
                    plans.push(*plan);
                }
            }
        }
        plans
            .into_iter()
            .filter_map(|plan| self.usage_of(&source, &settings, plan, USAGE_AGE).filter(|usage| Self::low(&settings, Some(*usage))).map(|usage| (plan, usage)))
            .min_by_key(|(_, usage)| usage.left)
            .map(|(plan, usage)| (plan, usage, settings.plan_limit.action))
    }

    /// "Probar conexión": one short question to the engine of the profile of `role`, so it shows whether this engine answers
    /// before a meeting needs it.
    pub fn test(&self, role: Role) -> Result<Tested, Code> {
        let source = self.source();
        let settings = (source.settings)();
        let engine = self.resolve(&source, &settings, role)?;
        let started = Instant::now();
        let prompt = Prompt::new("Answer with the single word: ok", 16).trusted("Connection test.");
        engine.complete(&prompt)?;
        Ok(Tested { millis: started.elapsed().as_millis() as u64 })
    }

    /// The models that a plan or a provider server lists for this account, with the efforts each one takes. The service's
    /// own list: nothing here is a list of ours.
    pub fn list_models(&self, engine: &Choice) -> Result<Vec<effort::ModelChoice>, Code> {
        // Claude Code has no list to ask for, so nothing needs the way out.
        if matches!(engine, Choice::Plan { plan: Plan::Claude, .. }) {
            return Ok(claude::models());
        }
        let source = self.source();
        let settings = (source.settings)();
        let listed = match engine {
            // A provider names a model to be built; the list does not depend on it.
            Choice::Provider { server, .. } => Choice::Provider { server: server.clone(), model: String::new(), suggested: false },
            // A plan needs a model name to be built too: the one it would suggest comes from this very list.
            Choice::Plan { plan, .. } => Choice::Plan { plan: *plan, model: Some(effort::suggested_model(*plan, Role::Summary).to_owned()) },
            other => other.clone(),
        };
        let models = self.remote(&source, &settings, &listed, Role::Summary, None)?.list_models()?;
        let of = match engine {
            Choice::Plan { plan, .. } => Some(effort::Listed::Plan(*plan)),
            _ => models.iter().any(|model| model.router.is_some()).then_some(effort::Listed::Openrouter),
        };
        if let Some(of) = of {
            let mut lists = self.lists.lock().unwrap();
            lists.retain(|(known, ..)| *known != of);
            lists.push((of, Instant::now(), models.clone()));
        }
        Ok(models)
    }

    /// What is left on the account of a provider server, where its service says it (OpenRouter).
    pub fn balance(&self, server: &str) -> Result<Option<effort::Balance>, Code> {
        let source = self.source();
        let settings = (source.settings)();
        let engine = Choice::Provider { server: server.to_owned(), model: String::new(), suggested: false };
        self.remote(&source, &settings, &engine, Role::Summary, None)?.balance()
    }
}

/// The engine of the real tests (`real_tests::real_engine`), whichever wire it speaks.
#[cfg(test)]
impl Writer for Box<dyn Writer> {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        (**self).counted(prompt)
    }

    fn budget(&self) -> usize {
        (**self).budget()
    }
}

/// A writer shared by the engines of the tests.
#[cfg(test)]
struct Shared(Arc<dyn Writer>);

#[cfg(test)]
impl Writer for Shared {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        self.0.counted(prompt)
    }

    fn budget(&self) -> usize {
        self.0.budget()
    }
}

#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
pub(crate) mod real_tests;
