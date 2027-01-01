//! Sign-in with a plan: ChatGPT (Codex) and GitHub Copilot, ported from the flows that LiteLLM documents (its
//! `litellm/llms/chatgpt` and `litellm/llms/github_copilot` authenticators, read 2026-11-29). No program is run and
//! LiteLLM is not bundled: only the flows are ported.
//!
//! - ChatGPT, OAuth device code: `POST {auth}/api/accounts/deviceauth/usercode` gives a code that the person types at
//!   `{auth}/codex/device`. `POST .../deviceauth/token` answers 403 or 404 while the person has not finished, then gives an
//!   authorization code with its PKCE verifier, which `POST {auth}/oauth/token` turns into tokens. The access token
//!   renews with the refresh token (`grant_type=refresh_token`). The account id is in the token's
//!   `https://api.openai.com/auth` claim.
//! - Copilot, GitHub's device flow (https://docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps):
//!   `POST {github}/login/device/code`, then `POST {github}/login/oauth/access_token` until the person finishes. It uses the
//!   client that LiteLLM uses by default (`COPILOT_CLIENT_ID`, its `DEFAULT_GITHUB_CLIENT_ID`, read 2026-12-15), so nobody
//!   registers an app, and the token goes to the Copilot API as it is. A token that comes with an end and a refresh token
//!   (https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/refreshing-user-access-tokens)
//!   is renewed before it ends, with the client id only (no secret after a device flow), and the new refresh token is saved
//!   at once.
//!
//! How much of a plan is left (`usage`) is read with the same token from the address that each service's own client asks, and
//! kept in memory only.
//!
//! The tokens are in the login Keychain (`SecretStore`, service `SERVICE`), and in memory while the app runs. They never go to
//! a log, an argument, an environment, a file or the webview. The webview sees the code the person types, and nothing else.
//! A plan's token is not an official API: the provider can change or block it.

use super::{usage::{self, Usage}, Code, FAILED, SIGNED_OUT, TIMEOUT, UNREACHABLE};
use crate::{
    meetings::settings::Plan,
    platform::{SecretName, SecretStore},
    providers::{upstream_client, upstream_target},
};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroize;

pub const SERVICE: &str = "com.rendis.lazyworker.meetings-plan";
/// The public client of the Codex sign-in, as LiteLLM's ChatGPT provider uses it (`litellm/llms/chatgpt/common_utils.py`).
pub const CHATGPT_CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
/// The public client of the Copilot sign-in, as LiteLLM's Copilot provider uses it by default
/// (`DEFAULT_GITHUB_CLIENT_ID` in `litellm/llms/github_copilot/common_utils.py`). Copilot serves its tokens as the
/// integration `chat::COPILOT_INTEGRATION`; another client needs another integration there.
pub const COPILOT_CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";

pub const DENIED: Code = "meetingsPlanDenied";
pub const EXPIRED: Code = "meetingsPlanExpired";
pub const SIGN_IN_FAILED: Code = "meetingsPlanFailed";

/// The page where the person types the code of `plan`'s sign-in: a fixed address of this module, never one that a request or
/// an answer names. It is what `chatgpt_code` and `copilot_code` return as the page of the flow.
pub fn sign_in_page(plan: Plan) -> String {
    let endpoints = Endpoints::default();
    match plan {
        Plan::Chatgpt => format!("{}/codex/device", endpoints.chatgpt_auth),
        Plan::Copilot => format!("{}/login/device", endpoints.github),
        // Claude Code signs in by itself: this is where its maker says how to install it.
        Plan::Claude => super::claude::SETUP_PAGE.into(),
    }
}

/// A device code lives 15 minutes (LiteLLM's `DEVICE_CODE_TIMEOUT_SECONDS`).
const FLOW_LIFE: Duration = Duration::from_secs(15 * 60);
/// The service says how often to ask (OpenAI and GitHub send `interval`); this is only the guard for an answer with 0 or none.
const POLL_FLOOR: Duration = Duration::from_secs(1);
/// The interval when the answer has none (GitHub's documented default).
const POLL_DEFAULT: u64 = 5;
const CALL: Duration = Duration::from_secs(30);
/// A token this close to its end is renewed before it is used (LiteLLM's `TOKEN_EXPIRY_SKEW_SECONDS`).
const SKEW: u64 = 60;
const MAX_BODY: usize = 256 * 1024;

#[derive(Clone, Debug)]
pub struct Endpoints {
    pub chatgpt_auth: String,
    pub chatgpt_api: String,
    pub github: String,
    pub github_api: String,
    pub copilot_client_id: String,
    pub poll_floor: Duration,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            chatgpt_auth: "https://auth.openai.com".into(),
            chatgpt_api: super::chat::CHATGPT_API.into(),
            github: "https://github.com".into(),
            github_api: "https://api.github.com".into(),
            copilot_client_id: COPILOT_CLIENT_ID.into(),
            poll_floor: POLL_FLOOR,
        }
    }
}

/// What the Keychain holds for a plan.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    access: String,
    refresh: Option<String>,
    /// Seconds since the Unix epoch; 0 for a token that does not end (GitHub's).
    expires_at: u64,
    account_id: Option<String>,
}

/// `Stored` as it is read: it has no `Drop`, so its fields can move into a `Stored`.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Raw {
    access: String,
    refresh: Option<String>,
    expires_at: u64,
    account_id: Option<String>,
}

impl From<Raw> for Stored {
    fn from(raw: Raw) -> Self {
        Self { access: raw.access, refresh: raw.refresh, expires_at: raw.expires_at, account_id: raw.account_id }
    }
}

impl Drop for Stored {
    fn drop(&mut self) {
        self.access.zeroize();
        if let Some(refresh) = &mut self.refresh {
            refresh.zeroize();
        }
    }
}

/// A token to put in one request.
pub struct Token(Stored);

impl Token {
    pub fn bearer(&self) -> &str {
        &self.0.access
    }

    pub fn account_id(&self) -> Option<&str> {
        self.0.account_id.as_deref()
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanState {
    pub signed_in: bool,
    /// How much of the plan is left, as of the last read. `None` while it was never read or the service does not say it.
    pub usage: Option<Usage>,
}

/// The sign-in that waits for the person, as the picker shows it.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowView {
    pub plan: Plan,
    /// The code the person types at `url`.
    pub user_code: String,
    pub url: String,
    /// Why it ended, as a message key. The view stays until the person cancels or starts again.
    pub failed: Option<Code>,
    pub seconds_left: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlansState {
    pub chatgpt: PlanState,
    pub copilot: PlanState,
    /// Filled by `Engines::plans_state`: this module holds no session of Claude Code.
    pub claude: super::claude::ClaudeState,
    pub flow: Option<FlowView>,
}

struct Flow {
    id: u64,
    plan: Plan,
    user_code: String,
    url: String,
    started: Instant,
    failed: Option<Code>,
}

#[derive(Default)]
struct Inner {
    /// What each plan holds, once read from the Keychain. `None` inside is a plan with no sign-in.
    stored: HashMap<&'static str, Option<Stored>>,
    flow: Option<Flow>,
    next: u64,
    copilot_base: Option<String>,
    /// How much of each plan is left, and when it was read.
    usage: HashMap<&'static str, (Usage, Instant)>,
}

pub struct Plans {
    secrets: Arc<dyn SecretStore>,
    endpoints: Endpoints,
    inner: Mutex<Inner>,
    /// One renewal at a time: a refresh token works once, so two calls that use the same one would lose the sign-in.
    renewing: Mutex<()>,
    /// Set when the person comes back to the window: the waiting thread asks the service at once.
    nudge: AtomicBool,
    /// One read of the usage at a time, so two callers that find it old ask the service once.
    measuring: Mutex<()>,
    /// Where the sign-in and the renewals leave: the way the setting of Meetings names (`Engines::exit`).
    exit: Mutex<super::Exit>,
}

fn account(plan: Plan) -> &'static str {
    match plan {
        Plan::Chatgpt => "chatgpt",
        Plan::Copilot => "copilot",
        Plan::Claude => "claude",
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

impl Plans {
    pub fn new(secrets: Arc<dyn SecretStore>) -> Arc<Self> {
        Self::with(secrets, Endpoints::default())
    }

    pub fn with(secrets: Arc<dyn SecretStore>, endpoints: Endpoints) -> Arc<Self> {
        Arc::new(Self {
            secrets,
            endpoints,
            inner: Mutex::new(Inner::default()),
            renewing: Mutex::new(()),
            nudge: AtomicBool::new(false),
            measuring: Mutex::new(()),
            exit: Mutex::new(Arc::new(|| Ok(None))),
        })
    }

    pub fn set_exit(&self, exit: super::Exit) {
        *self.exit.lock().unwrap() = exit;
    }

    /// The way out for one request, held while it runs.
    fn way_out(&self) -> Result<Option<crate::providers::EngineRoute>, Code> {
        let exit = self.exit.lock().unwrap().clone();
        exit()
    }

    pub fn chatgpt_api(&self) -> String {
        self.endpoints.chatgpt_api.clone()
    }

    fn name(plan: Plan) -> SecretName<'static> {
        SecretName { service: SERVICE, account: account(plan) }
    }

    /// The saved sign-in, from memory or the Keychain.
    fn load(&self, plan: Plan) -> Option<Stored> {
        if plan == Plan::Claude {
            return None;
        }
        let mut inner = self.inner.lock().unwrap();
        if !inner.stored.contains_key(account(plan)) {
            // A store that did not answer is no sign-out: the next call asks again.
            let stored = self.secrets.get(Self::name(plan)).ok()?.and_then(|bytes| serde_json::from_slice::<Raw>(&bytes).ok()).map(Stored::from).filter(|stored| !stored.access.is_empty());
            inner.stored.insert(account(plan), stored);
        }
        inner.stored.get(account(plan)).cloned().flatten()
    }

    /// Keeps the sign-in in memory first, then in the Keychain. When the Keychain refuses, the session still works with the
    /// new tokens, because the old refresh token is already used.
    fn save(&self, plan: Plan, stored: Stored) -> Result<(), Code> {
        let bytes = serde_json::to_vec(&stored).map(zeroize::Zeroizing::new).map_err(|_| FAILED);
        self.inner.lock().unwrap().stored.insert(account(plan), Some(stored));
        self.secrets.set(Self::name(plan), &bytes?)?;
        Ok(())
    }

    fn forget(&self, plan: Plan) {
        let _ = self.secrets.delete(Self::name(plan));
        let mut inner = self.inner.lock().unwrap();
        inner.stored.insert(account(plan), None);
        inner.usage.remove(account(plan));
        if plan == Plan::Copilot {
            inner.copilot_base = None;
        }
    }

    pub fn sign_out(&self, plan: Plan) {
        self.forget(plan);
    }

    pub fn state(&self) -> PlansState {
        let state = |plan| {
            let signed_in = self.load(plan).is_some();
            PlanState { signed_in, usage: self.usage(plan).filter(|_| signed_in) }
        };
        let flow = self.inner.lock().unwrap().flow.as_ref().map(|flow| FlowView {
            plan: flow.plan,
            user_code: flow.user_code.clone(),
            url: flow.url.clone(),
            failed: flow.failed,
            seconds_left: FLOW_LIFE.saturating_sub(flow.started.elapsed()).as_secs(),
        });
        PlansState { chatgpt: state(Plan::Chatgpt), copilot: state(Plan::Copilot), claude: Default::default(), flow }
    }

    /// A token for one request. A token that ends within a minute is renewed first. Without a sign-in, `SIGNED_OUT`.
    pub fn token(&self, plan: Plan) -> Result<Token, Code> {
        let stored = self.load(plan).ok_or(SIGNED_OUT)?;
        if stored.expires_at != 0 && now() + SKEW >= stored.expires_at {
            self.refresh(plan, Some(&stored.access))?;
            return self.load(plan).map(Token).ok_or(SIGNED_OUT);
        }
        Ok(Token(stored))
    }

    /// Renews the token of a plan, after the service refused `rejected` (or when it ends). The renewals go one at a time, and
    /// one that finds the token already changed does nothing, so a refresh token is used once. A refusal of the refresh
    /// token ends the sign-in: the person signs in again. A failure of the network keeps it.
    pub fn refresh(&self, plan: Plan, rejected: Option<&str>) -> Result<(), Code> {
        let _one_at_a_time = self.renewing.lock().unwrap();
        let stored = self.load(plan).ok_or(SIGNED_OUT)?;
        if rejected.is_some_and(|used| used != stored.access) {
            return Ok(());
        }
        let Some(refresh) = stored.refresh.clone() else {
            // A token with no refresh token cannot be renewed: the service refused it, so it was revoked.
            self.forget(plan);
            return Err(SIGNED_OUT);
        };
        let route = self.way_out()?;
        let client = upstream_client(route.as_ref().map(crate::providers::EngineRoute::proxy), CALL).map_err(|_| FAILED)?;
        let renewed = match plan {
            Plan::Chatgpt => self.renew_chatgpt(&client, &refresh, &stored),
            Plan::Copilot => self.renew_copilot(&client, &refresh, &stored),
            Plan::Claude => Err(SIGNED_OUT),
        }
        .map_err(|code| if route.as_ref().is_some_and(crate::providers::EngineRoute::failed) { super::EXIT_OFFLINE } else { code })?;
        // A Keychain that refuses leaves the tokens in memory for this session.
        let _ = self.save(plan, renewed);
        Ok(())
    }

    fn renew_chatgpt(&self, client: &reqwest::blocking::Client, refresh: &str, stored: &Stored) -> Result<Stored, Code> {
        let url = upstream_target(&self.endpoints.chatgpt_auth, "/oauth/token", None).map_err(|_| FAILED)?;
        let body = json!({"client_id": CHATGPT_CLIENT_ID, "grant_type": "refresh_token", "refresh_token": refresh, "scope": "openid profile email"});
        let response = client.post(url).json(&body).send().map_err(|error| if error.is_timeout() { TIMEOUT } else { UNREACHABLE })?;
        match response.status().as_u16() {
            200..=299 => {}
            // `invalid_grant` and its kin: the refresh token is gone. Any other status leaves the sign-in as it is.
            400 | 401 => {
                self.forget(Plan::Chatgpt);
                return Err(SIGNED_OUT);
            }
            _ => return Err(FAILED),
        }
        let tokens = read_json(response)?;
        chatgpt_tokens(&tokens, Some(stored)).ok_or(FAILED)
    }

    /// GitHub's refresh of a user token of a GitHub App: the client id, and no secret after a device flow. It answers 200 with
    /// an `error` field when the refresh token is not good (`bad_refresh_token`).
    fn renew_copilot(&self, client: &reqwest::blocking::Client, refresh: &str, stored: &Stored) -> Result<Stored, Code> {
        let url = upstream_target(&self.endpoints.github, "/login/oauth/access_token", None).map_err(|_| FAILED)?;
        let body = json!({"client_id": self.endpoints.copilot_client_id, "grant_type": "refresh_token", "refresh_token": refresh});
        let response = client.post(url).header("accept", "application/json").json(&body).send().map_err(|error| if error.is_timeout() { TIMEOUT } else { UNREACHABLE })?;
        if !response.status().is_success() {
            return Err(FAILED);
        }
        let body = read_json(response)?;
        match body.get("error").and_then(Value::as_str) {
            Some("bad_refresh_token") => {
                self.forget(Plan::Copilot);
                return Err(SIGNED_OUT);
            }
            Some(_) => return Err(FAILED),
            None => {}
        }
        github_tokens(&body, Some(stored)).ok_or(FAILED)
    }

    /// Starts the sign-in of a plan. The call returns the code that the person types; a thread waits for them to finish. A
    /// new start replaces the one that waits.
    pub fn start(self: &Arc<Self>, plan: Plan) -> Result<FlowView, Code> {
        if plan == Plan::Claude {
            return Err("badRequest");
        }
        self.nudge.store(false, Ordering::Relaxed);
        let route = self.way_out()?;
        let client = upstream_client(route.as_ref().map(crate::providers::EngineRoute::proxy), CALL).map_err(|_| FAILED)?;
        let (code, wait) = match plan {
            Plan::Chatgpt => self.chatgpt_code(&client),
            Plan::Copilot => self.copilot_code(&client),
            Plan::Claude => Err("badRequest"),
        }
        .map_err(|code| if route.as_ref().is_some_and(crate::providers::EngineRoute::failed) { super::EXIT_OFFLINE } else { code })?;
        let id = {
            let mut inner = self.inner.lock().unwrap();
            inner.next += 1;
            let id = inner.next;
            inner.flow = Some(Flow { id, plan, user_code: code.user_code.clone(), url: code.url.clone(), started: Instant::now(), failed: None });
            id
        };
        let this = self.clone();
        thread::Builder::new()
            .name("meetings-plan-sign-in".into())
            .spawn(move || {
                // The way out stays open while the person signs in.
                let _route = route;
                let result = this.wait_for(id, plan, &client, &code, wait);
                this.finish(id, result);
            })
            .map_err(|_| FAILED)?;
        Ok(self.state().flow.expect("the flow was set above"))
    }

    /// The window has focus again: the person may have just finished, so the waiting thread asks now.
    pub fn poll_now(&self) {
        self.nudge.store(true, Ordering::Relaxed);
    }

    /// The person gave up: the waiting sign-in ends and its thread stops at its next look.
    pub fn cancel(&self) {
        self.inner.lock().unwrap().flow = None;
    }

    fn current(&self, id: u64) -> bool {
        self.inner.lock().unwrap().flow.as_ref().is_some_and(|flow| flow.id == id)
    }

    fn finish(&self, id: u64, result: Result<(), Code>) {
        let mut inner = self.inner.lock().unwrap();
        if inner.flow.as_ref().is_some_and(|flow| flow.id == id) {
            match result {
                Ok(()) => inner.flow = None,
                Err(code) => {
                    if let Some(flow) = inner.flow.as_mut() {
                        flow.failed = Some(code);
                    }
                }
            }
        }
    }

    fn wait_for(&self, id: u64, plan: Plan, client: &reqwest::blocking::Client, code: &DeviceCode, mut every: Duration) -> Result<(), Code> {
        let started = Instant::now();
        loop {
            // The person may cancel while this waits, so look often.
            let until = Instant::now() + every.max(self.endpoints.poll_floor);
            while Instant::now() < until {
                if !self.current(id) {
                    return Ok(());
                }
                if self.nudge.swap(false, Ordering::Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(100).min(self.endpoints.poll_floor.max(Duration::from_millis(1))));
            }
            if started.elapsed() >= FLOW_LIFE {
                return Err(EXPIRED);
            }
            let step = match plan {
                Plan::Chatgpt => self.chatgpt_poll(client, code)?,
                Plan::Copilot => self.copilot_poll(client, code)?,
                Plan::Claude => return Err(SIGN_IN_FAILED),
            };
            match step {
                Poll::Pending => {}
                Poll::SlowDown => every += Duration::from_secs(5),
                Poll::Done(stored) => {
                    if self.current(id) {
                        self.save(plan, stored)?;
                    }
                    return Ok(());
                }
            }
        }
    }

    fn chatgpt_code(&self, client: &reqwest::blocking::Client) -> Result<(DeviceCode, Duration), Code> {
        let url = upstream_target(&self.endpoints.chatgpt_auth, "/api/accounts/deviceauth/usercode", None).map_err(|_| FAILED)?;
        let response = client.post(url).json(&json!({"client_id": CHATGPT_CLIENT_ID})).send().map_err(|_| UNREACHABLE)?;
        if !response.status().is_success() {
            return Err(SIGN_IN_FAILED);
        }
        let body = read_json(response)?;
        let device = text(&body, "device_auth_id").ok_or(SIGN_IN_FAILED)?;
        let user_code = text(&body, "user_code").or_else(|| text(&body, "usercode")).ok_or(SIGN_IN_FAILED)?;
        let interval = body.get("interval").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(POLL_DEFAULT);
        let url = format!("{}/codex/device", self.endpoints.chatgpt_auth);
        Ok((DeviceCode { device, user_code: clean_code(&user_code)?, url }, Duration::from_secs(interval)))
    }

    fn chatgpt_poll(&self, client: &reqwest::blocking::Client, code: &DeviceCode) -> Result<Poll, Code> {
        let url = upstream_target(&self.endpoints.chatgpt_auth, "/api/accounts/deviceauth/token", None).map_err(|_| FAILED)?;
        // A look that fails on a bad connection is only a look: the next one comes, until the code ends.
        let Ok(response) = client.post(url).json(&json!({"device_auth_id": code.device, "user_code": code.user_code})).send() else { return Ok(Poll::Pending) };
        match response.status().as_u16() {
            // The person has not finished, or the service is busy.
            403 | 404 | 429 | 500..=599 => return Ok(Poll::Pending),
            200..=299 => {}
            _ => return Err(SIGN_IN_FAILED),
        }
        let body = read_json(response)?;
        let (Some(authorization), Some(verifier)) = (text(&body, "authorization_code"), text(&body, "code_verifier")) else { return Ok(Poll::Pending) };
        let url = upstream_target(&self.endpoints.chatgpt_auth, "/oauth/token", None).map_err(|_| FAILED)?;
        let redirect = format!("{}/deviceauth/callback", self.endpoints.chatgpt_auth);
        let form = [("grant_type", "authorization_code"), ("code", authorization.as_str()), ("redirect_uri", redirect.as_str()), ("client_id", CHATGPT_CLIENT_ID), ("code_verifier", verifier.as_str())];
        // The body of a form: the values are encoded by the same code that encodes a query.
        let mut encoder = reqwest::Url::parse("https://form.invalid/").map_err(|_| FAILED)?;
        encoder.query_pairs_mut().extend_pairs(form);
        let body = encoder.query().unwrap_or_default().to_owned();
        let response = client.post(url).header("content-type", "application/x-www-form-urlencoded").body(body).send().map_err(|_| UNREACHABLE)?;
        if !response.status().is_success() {
            return Err(SIGN_IN_FAILED);
        }
        let tokens = read_json(response)?;
        chatgpt_tokens(&tokens, None).map(Poll::Done).ok_or(SIGN_IN_FAILED)
    }

    fn copilot_code(&self, client: &reqwest::blocking::Client) -> Result<(DeviceCode, Duration), Code> {
        let url = upstream_target(&self.endpoints.github, "/login/device/code", None).map_err(|_| FAILED)?;
        let response = client.post(url).header("accept", "application/json").json(&json!({"client_id": self.endpoints.copilot_client_id, "scope": "read:user"})).send().map_err(|_| UNREACHABLE)?;
        if !response.status().is_success() {
            return Err(SIGN_IN_FAILED);
        }
        let body = read_json(response)?;
        let device = text(&body, "device_code").ok_or(SIGN_IN_FAILED)?;
        let user_code = text(&body, "user_code").ok_or(SIGN_IN_FAILED)?;
        let url = text(&body, "verification_uri").ok_or(SIGN_IN_FAILED)?;
        // The page is on GitHub, whatever the answer says: the person types a code into it.
        if url != format!("{}/login/device", self.endpoints.github) {
            return Err(SIGN_IN_FAILED);
        }
        let interval = body.get("interval").and_then(Value::as_u64).unwrap_or(POLL_DEFAULT);
        Ok((DeviceCode { device, user_code: clean_code(&user_code)?, url }, Duration::from_secs(interval)))
    }

    fn copilot_poll(&self, client: &reqwest::blocking::Client, code: &DeviceCode) -> Result<Poll, Code> {
        let url = upstream_target(&self.endpoints.github, "/login/oauth/access_token", None).map_err(|_| FAILED)?;
        let body = json!({"client_id": self.endpoints.copilot_client_id, "device_code": code.device, "grant_type": "urn:ietf:params:oauth:grant-type:device_code"});
        let Ok(response) = client.post(url).header("accept", "application/json").json(&body).send() else { return Ok(Poll::Pending) };
        if response.status().as_u16() == 429 || response.status().is_server_error() {
            return Ok(Poll::Pending);
        }
        let body = read_json(response)?;
        if let Some(stored) = github_tokens(&body, None) {
            return Ok(Poll::Done(stored));
        }
        match body.get("error").and_then(Value::as_str) {
            Some("authorization_pending") => Ok(Poll::Pending),
            Some("slow_down") => Ok(Poll::SlowDown),
            Some("expired_token") => Err(EXPIRED),
            Some("access_denied") => Err(DENIED),
            _ => Err(SIGN_IN_FAILED),
        }
    }

    /// The Copilot API address of the account: `endpoints.api` of `GET /copilot_internal/user`, as LiteLLM reads it. A
    /// business or enterprise plan has its own. An answer that is not an HTTPS address of `githubcopilot.com` is ignored.
    pub fn copilot_base(&self, client: &reqwest::blocking::Client) -> Result<String, Code> {
        if let Some(base) = self.inner.lock().unwrap().copilot_base.clone() {
            return Ok(base);
        }
        let token = self.token(Plan::Copilot)?;
        let user = self.copilot_user(client, &token);
        Ok(self.keep_copilot(user.as_ref()))
    }

    /// What GitHub says about the Copilot of the account: its API address and how much of the plan is left.
    fn copilot_user(&self, client: &reqwest::blocking::Client, token: &Token) -> Option<Value> {
        let url = upstream_target(&self.endpoints.github_api, "/copilot_internal/user", None).ok()?;
        let mut authorization = reqwest::header::HeaderValue::from_str(&format!("token {}", token.bearer())).ok()?;
        authorization.set_sensitive(true);
        let response = client.get(url).header("authorization", authorization).header("accept", "application/json").header("user-agent", "GithubCopilot/1.155.0").send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        read_json(response).ok()
    }

    /// Keeps the API address and the usage of an answer of `copilot_user`, and returns the address.
    fn keep_copilot(&self, user: Option<&Value>) -> String {
        const DEFAULT: &str = "https://api.githubcopilot.com";
        let found = user.and_then(|body| {
            let base = body.pointer("/endpoints/api")?.as_str()?.trim_end_matches('/').to_owned();
            let url = reqwest::Url::parse(&base).ok()?;
            let host = url.host_str()?;
            (url.scheme() == "https" && (host == "githubcopilot.com" || host.ends_with(".githubcopilot.com")) && url.path() == "/").then_some(base)
        });
        let base = found.unwrap_or_else(|| DEFAULT.to_owned());
        let mut inner = self.inner.lock().unwrap();
        inner.copilot_base = Some(base.clone());
        if let Some(usage) = user.and_then(usage::copilot) {
            inner.usage.insert(account(Plan::Copilot), (usage, Instant::now()));
        }
        base
    }

    /// How much of a plan is left, as of the last read.
    pub fn usage(&self, plan: Plan) -> Option<Usage> {
        self.inner.lock().unwrap().usage.get(account(plan)).map(|(usage, _)| *usage)
    }

    /// How much of a plan is left, asked again when the last read is older than `max_age`. It goes out through `client`, as
    /// the calls of the engine do. A read that fails keeps what was known: the usage is information, never an error.
    pub fn read_usage(&self, plan: Plan, client: &reqwest::blocking::Client, max_age: Duration) -> Option<Usage> {
        let _one_at_a_time = self.measuring.lock().unwrap();
        let known = self.inner.lock().unwrap().usage.get(account(plan)).copied();
        if known.is_some_and(|(_, at)| at.elapsed() < max_age) {
            return known.map(|(usage, _)| usage);
        }
        let token = self.token(plan).ok()?;
        match plan {
            Plan::Copilot => {
                if let Some(user) = self.copilot_user(client, &token) {
                    self.keep_copilot(Some(&user));
                }
            }
            Plan::Chatgpt => {
                if let Some(usage) = self.chatgpt_usage(client, &token) {
                    self.inner.lock().unwrap().usage.insert(account(plan), (usage, Instant::now()));
                }
            }
            Plan::Claude => {}
        }
        self.usage(plan)
    }

    /// `GET /wham/usage` of the ChatGPT backend, beside the `/codex` address of the calls, with the headers of a call.
    fn chatgpt_usage(&self, client: &reqwest::blocking::Client, token: &Token) -> Option<Usage> {
        let base = self.endpoints.chatgpt_api.trim_end_matches('/');
        let url = upstream_target(base.strip_suffix("/codex").unwrap_or(base), "/wham/usage", None).ok()?;
        let mut authorization = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token.bearer())).ok()?;
        authorization.set_sensitive(true);
        let mut request = client.get(url).header("authorization", authorization).header("accept", "application/json").header("originator", super::chat::CHATGPT_ORIGINATOR).header("user-agent", super::chat::CHATGPT_AGENT);
        if let Some(account) = token.account_id() {
            request = request.header("chatgpt-account-id", account);
        }
        let response = request.send().ok()?;
        if !response.status().is_success() {
            return None;
        }
        usage::chatgpt(&read_json(response).ok()?)
    }
}

enum Poll {
    Pending,
    SlowDown,
    Done(Stored),
}

struct DeviceCode {
    /// The id that the service asks for while it waits. Never shown.
    device: String,
    user_code: String,
    url: String,
}

fn text(body: &Value, key: &str) -> Option<String> {
    body.get(key).and_then(Value::as_str).filter(|text| !text.is_empty() && text.len() <= 4096).map(str::to_owned)
}

/// The code the person types: short, letters, digits and a dash. The page asks for it, and nothing else is shown.
fn clean_code(code: &str) -> Result<String, Code> {
    if !code.is_empty() && code.len() <= 32 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        Ok(code.to_owned())
    } else {
        Err(SIGN_IN_FAILED)
    }
}

fn read_json(response: reqwest::blocking::Response) -> Result<Value, Code> {
    use std::io::Read;
    let mut body = Vec::new();
    response.take(MAX_BODY as u64 + 1).read_to_end(&mut body).map_err(|_| TIMEOUT)?;
    if body.len() > MAX_BODY {
        return Err(FAILED);
    }
    serde_json::from_slice(&body).map_err(|_| FAILED)
}

/// The claims of a JWT, unverified: the service just gave it to this app over TLS, and only its claims are read.
fn claims(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// The tokens of a GitHub answer. A GitHub App's user token ends after `expires_in` seconds and has a refresh token. An app
/// without expiry gives neither, and its token does not end (`expires_at` 0). A renewal with no new refresh token keeps the
/// old one.
fn github_tokens(body: &Value, before: Option<&Stored>) -> Option<Stored> {
    let access = text(body, "access_token")?;
    let expires_at = body.get("expires_in").and_then(Value::as_u64).map_or(0, |seconds| now() + seconds);
    let refresh = text(body, "refresh_token").or_else(|| before.and_then(|stored| stored.refresh.clone()));
    Some(Stored { access, refresh, expires_at, account_id: None })
}

fn account_id(token: &str) -> Option<String> {
    claims(token)?.pointer("/https:~1~1api.openai.com~1auth/chatgpt_account_id")?.as_str().filter(|id| !id.is_empty()).map(str::to_owned)
}

/// The tokens of a ChatGPT answer. The end of the access token is its `exp` claim, or `expires_in`. A renewal that gives
/// no new refresh token keeps the old one, and no new account id keeps the old one.
fn chatgpt_tokens(body: &Value, before: Option<&Stored>) -> Option<Stored> {
    let access = text(body, "access_token")?;
    let expires_at = claims(&access).and_then(|claims| claims.get("exp").and_then(Value::as_u64)).or_else(|| body.get("expires_in").and_then(Value::as_u64).map(|seconds| now() + seconds)).unwrap_or(0);
    let account = text(body, "id_token").and_then(|id| account_id(&id)).or_else(|| account_id(&access)).or_else(|| before.and_then(|stored| stored.account_id.clone()));
    let refresh = text(body, "refresh_token").or_else(|| before.and_then(|stored| stored.refresh.clone()));
    Some(Stored { access, refresh, expires_at, account_id: account })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(claims: Value) -> String {
        let part = |value: &Value| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(value).unwrap());
        format!("{}.{}.sig", part(&json!({"alg": "none"})), part(&claims))
    }

    #[test]
    fn the_sign_in_pages_are_fixed_https_addresses_that_the_flows_name() {
        assert_eq!(sign_in_page(Plan::Chatgpt), "https://auth.openai.com/codex/device");
        assert_eq!(sign_in_page(Plan::Copilot), "https://github.com/login/device");
        assert!(crate::platform::web_page::openable(&sign_in_page(Plan::Chatgpt)));
        assert!(crate::platform::web_page::openable(&sign_in_page(Plan::Copilot)));
    }

    #[test]
    fn the_account_and_the_end_of_a_token_come_from_its_claims() {
        let access = jwt(json!({"exp": 4_000_000_000u64, "https://api.openai.com/auth": {"chatgpt_account_id": "acc-1"}}));
        let stored = chatgpt_tokens(&json!({"access_token": access, "refresh_token": "r1"}), None).unwrap();
        assert_eq!((stored.expires_at, stored.account_id.as_deref(), stored.refresh.as_deref()), (4_000_000_000, Some("acc-1"), Some("r1")));
        // A renewal with no refresh token and no account keeps the old ones.
        let again = chatgpt_tokens(&json!({"access_token": "opaque", "expires_in": 3600}), Some(&stored)).unwrap();
        assert_eq!((again.account_id.as_deref(), again.refresh.as_deref()), (Some("acc-1"), Some("r1")));
        assert!(again.expires_at > now());
        assert!(chatgpt_tokens(&json!({}), None).is_none());
        assert!(claims("nodots").is_none());
    }

    #[test]
    fn the_code_the_person_types_is_short_and_plain() {
        assert_eq!(clean_code("ABCD-1234").as_deref(), Ok("ABCD-1234"));
        assert!(clean_code("").is_err() && clean_code("AB CD").is_err() && clean_code("<script>").is_err());
    }
}
