//! Claude Code, the official program of Anthropic, as the engine of the summaries: the person installs it and signs in to it
//! themselves, and a summary runs `claude -p` with their own plan (https://code.claude.com/docs/en/headless, read 2026-12-30).
//!
//! - The program is the one the person has, unchanged. The app never reads, asks for or keeps its session: it only asks the
//!   program whether there is one (`claude auth status`), and opens a terminal where Anthropic's own installer and
//!   `claude auth login` run.
//! - A call has no tools and none of the person's setup: `--tools ""` takes the built-in ones, `--disallowedTools "mcp__*"` and
//!   `--strict-mcp-config` those of any server, `--safe-mode` the CLAUDE.md, hooks and plugins, and `--restricted` their settings
//!   files, because an address or a proxy there would send the meeting another way. No session is kept (`--no-session-persistence`).
//! - The transcript goes in through the standard input and the instructions through a private file that goes with the call, so
//!   neither shows in the list of processes.
//! - The program gets a short environment (`UserSession::keeps`): an `ANTHROPIC_API_KEY` of the person would bill them by use
//!   in place of their plan. With a way out through another device it gets that proxy, and it does not go around it.
//! - The settings that an organization manages stay on, and what they say of the network wins over that proxy. So before a call
//!   that leaves through another device, an empty run says where the program goes (`Claude::obeys`), and nothing is sent when it
//!   goes another way.
//!
//! An error is a code of ours, never the text of the program.

use super::{effort::ModelChoice, usage::Usage, Prompt, Service, Tokens, Writer, BUSY, EXIT_OFFLINE, FAILED, FORBIDDEN, REMOTE_BUDGET, SIGNED_OUT, TIMEOUT, TOO_LONG, TRUNCATED, UNREACHABLE};
use crate::{
    meetings::settings::Effort,
    platform::{Code, Io, Jobs, Run, Terminal, UserSession},
    providers::EngineRoute,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

/// The models by the names that the program takes, which always mean the newest of each family.
pub const MODELS: [(&str, &str); 3] = [("haiku", "Haiku"), ("sonnet", "Sonnet"), ("opus", "Opus")];
pub const SUGGESTED: &str = "sonnet";
/// Where Anthropic says how to install the program.
pub const SETUP_PAGE: &str = "https://code.claude.com/docs/en/setup";
const INSTALL_UNIX: &str = "https://claude.ai/install.sh";
const INSTALL_WINDOWS: &str = "https://claude.ai/install.ps1";
/// Claude Code could not be opened in a terminal.
pub const NOT_OPENED: Code = "meetingsClaudeNotOpened";

/// The plan has no room left until its limit resets. Nothing was written, and the summary waits.
pub const LIMIT: Code = "meetingsClaudeLimit";
/// The settings of an organization send the program another way than the one that Meetings leaves through. Nothing was sent.
pub const MANAGED: Code = "meetingsClaudeManaged";

const COMMAND: &str = "claude";
/// The first version that takes the options of `SHUT` (https://code.claude.com/docs/en/cli-reference, read 2026-12-31).
const NEEDS: [u32; 3] = [2, 1, 248];
/// A model that does not exist, for the run that only shows where the program goes: whatever answers it, nothing is billed.
const NO_MODEL: &str = "lazy-worker-check";
/// A plan that reached its limit is tried again after this long. The program says when it resets only in words for a person.
const LIMIT_AGAIN: Duration = Duration::from_secs(30 * 60);
/// A long meeting takes minutes, as with any other service (`chat::TIMEOUT_CALL`).
const CALL: Duration = Duration::from_secs(600);
const STATUS: Duration = Duration::from_secs(20);
/// How long the program may take to leave once its answer ended.
const LEAVE: Duration = Duration::from_secs(1);
const MAX_ANSWER: u64 = 8 * 1024 * 1024;
/// A session that the service refused counts as over for this long, unless the person signs in again before.
const REFUSED_FOR: Duration = Duration::from_secs(10 * 60);
/// The same when the program does not say when the session ends, so a new sign-in looks like the old one.
const REFUSED_UNDATED: Duration = Duration::from_secs(60);
/// The options of every run. `--safe-mode` alone still takes the `env` of the person's settings, which can name another
/// service or another proxy; `--restricted` leaves them out. The session is asked with the same ones, so it is the one a call uses.
const SHUT: [&str; 2] = ["--safe-mode", "--restricted"];
/// How often a run looks whether the app is closing.
const LOOK: Duration = Duration::from_millis(100);
/// Instructions that an app that ended at once left behind go after this long.
const LEFT_BEHIND: Duration = Duration::from_secs(60 * 60);

/// What the app knows of Claude Code on this device, for the views. Nothing of the account but the name of its plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeState {
    /// The program was asked at least once. Until then the rest says nothing.
    pub known: bool,
    pub installed: bool,
    /// The program is older than `NEEDS`, so it cannot be used, nor asked for its session, until it is updated.
    pub outdated: bool,
    pub signed_in: bool,
    /// The plan by its name, when the program says one that we know.
    pub tier: Option<&'static str>,
    /// The session bills by use (a Console account), not a plan.
    pub pays: bool,
    /// The program does not say how much of the plan is left.
    pub usage: Option<Usage>,
}

/// What `claude auth status` prints. The rest of it (the address, the organization) is not read.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Status {
    logged_in: bool,
    auth_method: String,
    subscription_type: Option<String>,
    login_expires_at: Option<serde_json::Value>,
}

/// What `claude -p --output-format json` prints.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Answer {
    is_error: bool,
    api_error_status: Option<u16>,
    result: Option<String>,
    stop_reason: Option<String>,
    terminal_reason: Option<String>,
    usage: Option<Counts>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Counts {
    input_tokens: u64,
    cache_creation_input_tokens: u64,
    cache_read_input_tokens: u64,
    output_tokens: u64,
}

#[derive(Default)]
struct Known {
    state: ClaudeState,
    at: Option<Instant>,
    /// When the session ends, as the program said it last: another one means that the person signed in again.
    ends: Option<String>,
    /// The service refused this session, though the program still holds it.
    refused: Option<(Instant, Option<String>)>,
    /// When the plan had no room left, and for which model: some limits are of one model alone.
    limited: Option<(Instant, String)>,
}

pub struct Claude {
    jobs: Arc<dyn Jobs>,
    session: Arc<dyn UserSession>,
    known: Mutex<Known>,
    /// One question to the program at a time.
    asking: Mutex<()>,
    /// One call at a time: the summaries that waited for a session come together, and the plan would refuse some.
    writing: Mutex<()>,
    /// The app closes: no program stays behind it.
    closing: AtomicBool,
}

impl Claude {
    pub fn new(jobs: Arc<dyn Jobs>, session: Arc<dyn UserSession>) -> Arc<Self> {
        Arc::new(Self { jobs, session, known: Mutex::default(), asking: Mutex::default(), writing: Mutex::default(), closing: AtomicBool::new(false) })
    }

    /// What was known last. It asks nothing.
    pub fn state(&self) -> ClaudeState {
        self.known.lock().unwrap().state
    }

    /// Whether a call cannot work until the person signs in, or installs or updates the program.
    pub fn signed_out(&self) -> bool {
        let state = self.state();
        state.known && !state.signed_in
    }

    /// Whether the plan had no room left for this model a moment ago.
    pub fn limited(&self, model: &str) -> bool {
        self.known.lock().unwrap().limited.as_ref().is_some_and(|(at, of)| of == model && at.elapsed() < LIMIT_AGAIN)
    }

    /// Asks the program again when what is known is older than `max_age`. A program that does not answer is no sign-out: what
    /// was known stays.
    pub fn check(&self, max_age: Duration) -> ClaudeState {
        let _one_at_a_time = self.asking.lock().unwrap();
        {
            let known = self.known.lock().unwrap();
            if known.at.is_some_and(|at| at.elapsed() < max_age) {
                return known.state;
            }
        }
        let program = self.session.find_command(COMMAND);
        let mut outdated = false;
        let status = match &program {
            Some(program) => {
                let asked = self.run(program, &SHUT.into_iter().chain(["auth", "status"]).map(OsString::from).collect::<Vec<_>>(), None, None, STATUS);
                match asked.map(|bytes| serde_json::from_slice::<Status>(&bytes)) {
                    Ok(Ok(status)) => status,
                    // An old version does not know one of the options, and prints no JSON.
                    Ok(Err(_)) if self.is_old(program) => {
                        outdated = true;
                        Status::default()
                    }
                    _ => return self.state(),
                }
            }
            None => Status::default(),
        };
        let mut known = self.known.lock().unwrap();
        let before = known.state;
        known.ends = status.login_expires_at.as_ref().map(ToString::to_string);
        // The settings and the environment that name another service are not used here, so they are no session either.
        let pays = status.auth_method == "api_key";
        let mut signed_in = status.logged_in && (pays || status.auth_method == "claude.ai");
        if known.refused.as_ref().is_some_and(|(at, ends)| *ends == known.ends && at.elapsed() < if ends.is_some() { REFUSED_FOR } else { REFUSED_UNDATED }) {
            signed_in = false;
        } else {
            known.refused = None;
        }
        known.at = Some(Instant::now());
        known.state = ClaudeState {
            known: true,
            installed: program.is_some(),
            outdated,
            signed_in,
            tier: status.subscription_type.as_deref().and_then(tier).filter(|_| signed_in && !pays),
            pays: signed_in && pays,
            usage: None,
        };
        if before.known && before.signed_in != signed_in {
            crate::journal::event("engine", &[("name", "claude".into()), ("session", if signed_in { "on" } else { "off" }.into())]);
        }
        known.state
    }

    /// Whether the program says a version older than the one that a call needs.
    fn is_old(&self, program: &Path) -> bool {
        let Ok(said) = self.run(program, &["--version".into()], None, None, STATUS) else { return false };
        let said = String::from_utf8_lossy(&said);
        let numbers: Vec<u32> = said.split_whitespace().next().unwrap_or_default().split('.').map_while(|part| part.parse().ok()).collect();
        numbers.len() == NEEDS.len() && numbers.as_slice() < NEEDS.as_slice()
    }

    /// Whether the program leaves through the proxy that it is given, to its own service and nowhere else. The settings of an
    /// organization can name another proxy or another address, and they win over what the app says. An empty run, with the
    /// options of a real one, meets a proxy that opens nothing: with no connection there, or one to another place, or an
    /// answer from anywhere, the meeting would not leave the way that the person chose.
    fn obeys(&self, program: &Path) -> Result<(), Code> {
        let lookout = Lookout::open()?;
        let mut args = options(NO_MODEL);
        args.extend(["--system-prompt", "Check"].map(OsString::from));
        let printed = self.run(program, &args, Some("Check".into()), Some(&lookout.address), STATUS);
        let asked = lookout.close();
        let answer: Answer = serde_json::from_slice(&printed?).map_err(|_| self.unreadable())?;
        let ours = |place: &String| place.strip_suffix(":443").is_some_and(|host| host == "claude.ai" || host.ends_with(".anthropic.com") || host.ends_with(".claude.com"));
        if answer.is_error && answer.api_error_status.is_none() && asked.iter().all(ours) && asked.iter().any(|place| place == "api.anthropic.com:443") {
            return Ok(());
        }
        // With no session it asks nobody.
        if asked.is_empty() && !self.check(Duration::ZERO).signed_in {
            return Err(SIGNED_OUT);
        }
        Err(MANAGED)
    }

    /// The code of a run that printed no JSON: an old version waits for its update, as a session that ended.
    fn unreadable(&self) -> Code {
        if self.check(Duration::ZERO).outdated { SIGNED_OUT } else { FAILED }
    }

    /// Opens the terminal of the person on what is missing: Anthropic's installer and then the sign-in, the update of an old
    /// version, or the sign-in alone.
    pub fn connect(&self, terminal: &dyn Terminal) -> Result<(), Code> {
        // The shell of the person can move the folder of the program, and the app, which reads no shell, would look in another.
        // Empty, both use the usual one.
        let env = || vec![("CLAUDE_CONFIG_DIR".to_owned(), String::new())];
        let open = |program: PathBuf, args: &[&str]| Run { program, args: args.iter().map(OsString::from).collect(), env: env(), cwd: None, io: Io::Inherit };
        let sign_in = |program: PathBuf| open(program, &["auth", "login"]);
        let line = match self.session.find_command(COMMAND) {
            Some(program) if self.state().outdated => self.session.render_line(&open(program, &["update"]))?,
            Some(program) => self.session.render_line(&sign_in(program))?,
            None => {
                // The installer puts it there on every system.
                let program = self.session.home().ok_or(NOT_OPENED)?.join(".local").join("bin").join(COMMAND);
                self.session.install_line(INSTALL_UNIX, INSTALL_WINDOWS, &sign_in(program))?
            }
        };
        terminal.open_line("claude-code", &line)
    }

    /// The app closes: a run that works ends now, and its instructions go with it. Its summary keeps waiting.
    pub fn close(&self) {
        self.closing.store(true, Ordering::SeqCst);
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(2) && self.writing.try_lock().is_err() {
            thread::sleep(LOOK / 4);
        }
    }

    #[cfg(test)]
    pub fn pretend(&self, state: ClaudeState) {
        self.known.lock().unwrap().state = state;
    }

    /// The service refused the session: the person has to sign in again.
    fn refuse(&self) {
        let mut known = self.known.lock().unwrap();
        known.refused = Some((Instant::now(), known.ends.clone()));
        known.state.known = true;
        known.state.installed = true;
        known.state.signed_in = false;
    }

    /// The folder of the calls: private to this user, and with no name of the person in it, because the program says it to the model.
    fn folder() -> Result<PathBuf, Code> {
        let folder = crate::platform::short_private_dir("lazy-worker-summaries");
        crate::platform::ensure_private_dir(&folder)?;
        Ok(folder)
    }

    /// What the program prints for `args`, with `input` as its standard input.
    fn run(&self, program: &Path, args: &[OsString], input: Option<String>, proxy: Option<&str>, limit: Duration) -> Result<Vec<u8>, Code> {
        let mut env = self.session.shell_command("", false).env;
        // An app that the desktop started has a short `PATH`, and a program that npm installed needs the `node` beside it.
        let folders = program.parent().map(Path::to_owned).into_iter().chain(self.session.command_path());
        if let Ok(path) = std::env::join_paths(folders) {
            env.retain(|(name, _)| !name.eq_ignore_ascii_case("PATH"));
            env.push(("PATH".into(), path.to_string_lossy().into_owned()));
        }
        for name in ["CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "DISABLE_AUTOUPDATER"] {
            env.push((name.into(), "1".into()));
        }
        let retries = if args.iter().any(|arg| arg == NO_MODEL) { "0" } else { "2" };
        env.push(("CLAUDE_CODE_MAX_RETRIES".into(), retries.into()));
        if let Some(proxy) = proxy {
            for name in ["HTTPS_PROXY", "HTTP_PROXY"] {
                env.push((name.into(), format!("http://{proxy}")));
            }
        }
        let run = Run { program: program.to_owned(), args: args.to_vec(), env, cwd: Some(Self::folder()?), io: Io::Piped };
        let mut job = self.jobs.start(&run).map_err(crate::journal::because(FAILED))?;
        let (stdin, stdout) = (job.input(), job.output());
        // The program may answer before it read everything, so what it reads and what it prints move at the same time.
        let writer = thread::spawn(move || {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                let _ = stdin.write_all(input.as_bytes());
            }
        });
        let (send, answered) = mpsc::channel();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let read = stdout.map(|stdout| stdout.take(MAX_ANSWER).read_to_end(&mut bytes));
            let _ = send.send(matches!(read, Some(Ok(_))).then_some(bytes));
        });
        let since = Instant::now();
        let answer = loop {
            match answered.recv_timeout(LOOK) {
                Err(mpsc::RecvTimeoutError::Timeout) if since.elapsed() < limit && !self.closing.load(Ordering::SeqCst) => {}
                answer => break answer,
            }
        };
        let closing = answer.is_err() && self.closing.load(Ordering::SeqCst);
        job.end(if closing { Duration::ZERO } else { LEAVE });
        let _ = writer.join();
        match answer {
            // The code of a summary that waits: the next launch writes it.
            Err(_) if closing => Err(EXIT_OFFLINE),
            Ok(Some(bytes)) => Ok(bytes),
            Ok(None) => Err(FAILED),
            Err(_) => Err(TIMEOUT),
        }
    }
}

/// The options of a call to `model`.
fn options(model: &str) -> Vec<OsString> {
    let call = ["-p", "--output-format", "json", "--no-session-persistence", "--strict-mcp-config", "--tools", "", "--disallowedTools", "mcp__*", "--model", model];
    SHUT.into_iter().chain(call).map(OsString::from).collect()
}

/// A proxy on this device that opens no connection, and keeps where each one wanted to go.
struct Lookout {
    address: String,
    closed: Arc<AtomicBool>,
    asked: thread::JoinHandle<Vec<String>>,
}

impl Lookout {
    fn open() -> Result<Self, Code> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(crate::journal::because_io(FAILED))?;
        listener.set_nonblocking(true).map_err(crate::journal::because_io(FAILED))?;
        let address = listener.local_addr().map_err(crate::journal::because_io(FAILED))?.to_string();
        let closed = Arc::new(AtomicBool::new(false));
        let over = closed.clone();
        let asked = thread::spawn(move || {
            let mut asked = Vec::new();
            loop {
                // Read before the look, so what came until the close is still taken.
                let last = over.load(Ordering::SeqCst);
                match listener.accept() {
                    Ok((client, _)) => {
                        let _ = client.set_nonblocking(false);
                        let _ = client.set_read_timeout(Some(Duration::from_secs(1)));
                        let mut line = String::new();
                        let _ = BufReader::new(client.take(1024)).read_line(&mut line);
                        // "CONNECT api.anthropic.com:443 HTTP/1.1". Anything else is no place that we know.
                        asked.push(line.strip_prefix("CONNECT ").and_then(|rest| rest.split_whitespace().next()).unwrap_or_default().to_owned());
                    }
                    Err(_) if last => return asked,
                    Err(_) => thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Ok(Self { address, closed, asked })
    }

    fn close(self) -> Vec<String> {
        self.closed.store(true, Ordering::SeqCst);
        self.asked.join().unwrap_or_default()
    }
}

/// The name of a plan, from the word of the program. Only a name that we know is shown.
fn tier(word: &str) -> Option<&'static str> {
    ["Free", "Pro", "Max", "Team", "Enterprise"].into_iter().find(|name| word.eq_ignore_ascii_case(name))
}

/// The models to choose from. The program has no list: these are the names it documents.
pub fn models() -> Vec<ModelChoice> {
    MODELS
        .iter()
        .map(|(id, name)| ModelChoice { id: (*id).into(), name: (*name).into(), efforts: vec![Effort::Low, Effort::Medium, Effort::High], cost: None, own: None, router: None, sees: None })
        .collect()
}

pub fn known_model(model: &str) -> bool {
    MODELS.iter().any(|(id, _)| *id == model)
}

/// The instructions of one call in a private file, which goes when the call ends.
struct Instructions(PathBuf);

impl Instructions {
    fn write(text: &str) -> Result<Self, Code> {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let name = format!("instructions-{}-{}.txt", std::process::id(), COUNTER.fetch_add(1, Ordering::Relaxed));
        let folder = Claude::folder()?;
        for left in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let old = left.metadata().and_then(|meta| meta.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > LEFT_BEHIND));
            if old && left.file_name().to_string_lossy().starts_with("instructions-") {
                let _ = fs::remove_file(left.path());
            }
        }
        let file = Self(folder.join(name));
        // One of a run that ended at once may have this very name.
        let _ = fs::remove_file(&file.0);
        let mut open = crate::platform::open_private(&file.0, true).map_err(crate::journal::because_io(FAILED))?;
        open.write_all(text.as_bytes()).map_err(crate::journal::because_io(FAILED))?;
        Ok(file)
    }
}

impl Drop for Instructions {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Claude Code with one model, ready to write.
pub struct Call {
    pub claude: Arc<Claude>,
    pub model: String,
    pub effort: Option<Effort>,
    /// Keeps the way out through another device open while the program runs.
    pub route: Option<EngineRoute>,
}

impl Call {
    fn code(&self, answer: &Answer) -> Code {
        match (answer.api_error_status, answer.terminal_reason.as_deref()) {
            (_, Some("prompt_too_long")) | (Some(413), _) => TOO_LONG,
            (Some(401), _) => {
                self.claude.refuse();
                SIGNED_OUT
            }
            (Some(403), _) => FORBIDDEN,
            (Some(408 | 504), _) => TIMEOUT,
            // The plan has no room left. A passing throttle of the service, or of what is before it, says so in its words.
            (Some(429), _) if !answer.result.as_deref().is_some_and(|said| ["temporarily limiting", "Request rejected"].iter().any(|word| said.contains(word))) => {
                self.claude.known.lock().unwrap().limited = Some((Instant::now(), self.model.clone()));
                LIMIT
            }
            (Some(429 | 500..), _) => BUSY,
            (Some(_), _) => FAILED,
            // The request never reached the service: there is no session, or no network.
            (None, _) => {
                if self.claude.check(Duration::ZERO).signed_in { UNREACHABLE } else { SIGNED_OUT }
            }
        }
    }
}

impl Writer for Call {
    fn counted(&self, prompt: &Prompt) -> Result<(String, Tokens), Code> {
        if prompt.image.is_some() {
            return Err(FAILED);
        }
        let Some(program) = self.claude.session.find_command(COMMAND) else {
            self.claude.check(Duration::ZERO);
            return Err(SIGNED_OUT);
        };
        let _one_at_a_time = self.claude.writing.lock().unwrap();
        if self.claude.closing.load(Ordering::SeqCst) {
            return Err(EXIT_OFFLINE);
        }
        if self.route.is_some() {
            self.claude.obeys(&program)?;
        }
        let instructions = Instructions::write(&prompt.system)?;
        let mut args = options(&self.model);
        if let Some(effort) = self.effort {
            args.extend(["--effort", effort.as_str()].map(OsString::from));
        }
        args.push("--system-prompt-file".into());
        args.push(instructions.0.as_os_str().to_owned());
        // The device that Meetings leaves through went away: the summary waits for it, as with any other service.
        let away = || self.route.as_ref().is_some_and(EngineRoute::failed);
        let printed = self
            .claude
            .run(&program, &args, Some(prompt.user_text()), self.route.as_ref().map(EngineRoute::proxy), CALL)
            .map_err(|code| if away() { EXIT_OFFLINE } else { code })?;
        let answer: Answer = serde_json::from_slice(&printed).map_err(|_| self.claude.unreadable())?;
        if answer.is_error {
            return Err(if away() { EXIT_OFFLINE } else { self.code(&answer) });
        }
        if answer.stop_reason.as_deref() == Some("max_tokens") {
            return Err(TRUNCATED);
        }
        self.claude.known.lock().unwrap().limited = None;
        let text = answer.result.filter(|text| !text.trim().is_empty()).ok_or(FAILED)?;
        let tokens = answer.usage.map_or_else(Tokens::default, |used| {
            Tokens::of(used.input_tokens + used.cache_creation_input_tokens + used.cache_read_input_tokens, used.output_tokens, used.cache_read_input_tokens)
        });
        Ok((text, tokens))
    }

    fn budget(&self) -> usize {
        REMOTE_BUDGET
    }
}

impl Service for Call {
    fn list_models(&self) -> Result<Vec<ModelChoice>, Code> {
        Ok(models())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::platform::{self, fake, Job, ProcessId};
    use serde_json::json;
    use std::sync::Condvar;

    /// A `claude` that answers `auth status` and a call with what the test says, and keeps how it was run.
    #[derive(Default)]
    pub struct Program {
        pub status: Mutex<String>,
        pub answer: Mutex<String>,
        pub version: Mutex<String>,
        /// Each run with what it read, and the instructions of the file that it named.
        pub runs: Arc<Mutex<Vec<(Run, String, String)>>>,
        pub hangs: bool,
        /// Where the settings of an organization send it: nowhere near the proxy (""), or to another place. Its own service else.
        pub strays: Mutex<Option<&'static str>>,
        /// A call answers once the test says so here.
        pub turns: Option<Turns>,
    }

    /// How many calls may answer.
    pub type Turns = Arc<(Mutex<u32>, Condvar)>;

    impl Program {
        /// How many calls to a model were run.
        pub fn calls(&self) -> usize {
            self.runs.lock().unwrap().iter().filter(|(run, ..)| run.args.iter().any(|arg| arg == "--system-prompt-file")).count()
        }
    }

    pub fn allow(turns: &Turns, count: u32) {
        *turns.0.lock().unwrap() += count;
        turns.1.notify_all();
    }

    /// An answer that comes when its turn does.
    struct Turn(Option<Turns>, std::io::Cursor<Vec<u8>>);

    impl Read for Turn {
        fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
            if let Some(turns) = self.0.take() {
                *turns.1.wait_while(turns.0.lock().unwrap(), |left| *left == 0).unwrap() -= 1;
            }
            self.1.read(bytes)
        }
    }

    struct Running {
        input: Option<Box<dyn Write + Send>>,
        output: Option<Box<dyn Read + Send>>,
    }

    /// Hands what was written to the log when it drops, as a program that reads to the end.
    struct Reads(Arc<Mutex<Vec<(Run, String, String)>>>, usize);

    impl Write for Reads {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap()[self.1].1.push_str(&String::from_utf8_lossy(bytes));
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// An output that never ends.
    struct Silence(Arc<(Mutex<()>, Condvar)>);

    impl Read for Silence {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            drop(self.0 .1.wait(self.0 .0.lock().unwrap()));
            Ok(0)
        }
    }

    impl Job for Running {
        fn id(&self) -> ProcessId {
            ProcessId(1)
        }
        fn input(&mut self) -> Option<Box<dyn Write + Send>> {
            self.input.take()
        }
        fn output(&mut self) -> Option<Box<dyn Read + Send>> {
            self.output.take()
        }
        fn try_wait(&mut self) -> Result<Option<Option<i32>>, Code> {
            Ok(Some(Some(0)))
        }
        fn end(&mut self, _: Duration) {}
    }

    impl Jobs for Program {
        fn start(&self, run: &Run) -> Result<Box<dyn Job>, Code> {
            let instructions = run.args.iter().position(|arg| arg == "--system-prompt-file").map(|at| fs::read_to_string(&run.args[at + 1]).unwrap()).unwrap_or_default();
            let mut runs = self.runs.lock().unwrap();
            runs.push((run.clone(), String::new(), instructions));
            let has = |word: &str| run.args.iter().any(|arg| arg == word);
            let text = if has(NO_MODEL) {
                let place = self.strays.lock().unwrap().unwrap_or("api.anthropic.com:443");
                if !place.is_empty() {
                    let proxy = &run.env.iter().find(|(name, _)| name == "HTTPS_PROXY").unwrap().1;
                    let mut stream = std::net::TcpStream::connect(proxy.strip_prefix("http://").unwrap()).unwrap();
                    stream.write_all(format!("CONNECT {place} HTTP/1.1\r\n\r\n").as_bytes()).unwrap();
                }
                failed(None, "api_error")
            } else {
                if has("auth") { &self.status } else if has("--version") { &self.version } else { &self.answer }.lock().unwrap().clone()
            };
            let turns = self.turns.clone().filter(|_| has("--system-prompt-file"));
            let output: Box<dyn Read + Send> = if self.hangs { Box::new(Silence(Arc::default())) } else { Box::new(Turn(turns, std::io::Cursor::new(text.into_bytes()))) };
            Ok(Box::new(Running { input: Some(Box::new(Reads(self.runs.clone(), runs.len() - 1))), output: Some(output) }))
        }
        fn become_client(&self, _: &Run) -> Code {
            FAILED
        }
    }

    const SIGNED_IN: &str = r#"{"loggedIn":true,"authMethod":"claude.ai","email":"ana@example.com","orgName":"Example","subscriptionType":"max","loginExpiresAt":"2027-01-10"}"#;

    /// Claude Code with a session, or not installed at all.
    pub fn claude(test: &str, installed: bool, program: Program) -> (Arc<Claude>, Arc<Program>) {
        let folder = crate::test_support::temp_root().join(format!("claude-{test}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        if installed {
            fs::write(folder.join(COMMAND), "").unwrap();
        }
        if program.status.lock().unwrap().is_empty() {
            *program.status.lock().unwrap() = SIGNED_IN.into();
        }
        let program = Arc::new(program);
        (Claude::new(program.clone(), Arc::new(fake::UserSession { path: vec![folder], ..Default::default() })), program)
    }

    fn call(claude: &Arc<Claude>) -> Call {
        Call { claude: claude.clone(), model: "sonnet".into(), effort: Some(Effort::Medium), route: None }
    }

    fn failed(status: Option<u16>, reason: &str) -> String {
        json!({"subtype": "success", "is_error": true, "api_error_status": status, "terminal_reason": reason, "result": "API Error"}).to_string()
    }

    #[test]
    fn a_call_gives_the_meeting_by_its_input_and_the_program_none_of_the_persons_setup() {
        let (claude, program) = claude("call", true, Program::default());
        *program.answer.lock().unwrap() = json!({"is_error": false, "result": "Año nuevo", "stop_reason": "end_turn", "usage": {"input_tokens": 5, "cache_creation_input_tokens": 20, "cache_read_input_tokens": 7, "output_tokens": 3}}).to_string();
        let prompt = Prompt::new("Write the summary", 100).trusted("TRANSCRIPT:\n").untrusted("Ana: the kiln is ready");
        assert_eq!(call(&claude).counted(&prompt).unwrap(), ("Año nuevo".to_owned(), Tokens::of(32, 3, 7)));
        let runs = program.runs.lock().unwrap();
        let (run, read, instructions) = &runs[0];
        assert_eq!((read.as_str(), instructions.as_str()), (prompt.user_text().as_str(), "Write the summary"));
        let args: Vec<&str> = run.args.iter().map(|arg| arg.to_str().unwrap()).collect();
        assert!(args.iter().all(|arg| !arg.contains("kiln") && !arg.contains("Write the summary")), "every process of the device can read them");
        for option in ["-p", "--no-session-persistence", "--safe-mode", "--restricted", "--strict-mcp-config"] {
            assert!(args.contains(&option), "{option}");
        }
        for pair in [["--tools", ""], ["--disallowedTools", "mcp__*"], ["--model", "sonnet"], ["--effort", "medium"]] {
            assert!(args.windows(2).any(|two| two == pair), "{pair:?}");
        }
        assert!(!Path::new(args.last().unwrap()).exists(), "the instructions go with the call");
        assert!(run.env.iter().all(|(name, _)| !name.starts_with("ANTHROPIC") && !name.ends_with("_PROXY")));
        assert_eq!(run.io, Io::Piped);
    }

    #[test]
    fn a_way_out_through_another_device_is_the_proxy_of_the_program() {
        let (claude, program) = claude("proxy", true, Program::default());
        let place = claude.session.find_command(COMMAND).unwrap();
        claude.run(&place, &["auth".into()], None, Some("lw:key@127.0.0.1:4100"), STATUS).unwrap();
        let env = program.runs.lock().unwrap()[0].0.env.clone();
        for name in ["HTTPS_PROXY", "HTTP_PROXY"] {
            assert!(env.contains(&(name.into(), "http://lw:key@127.0.0.1:4100".into())), "{name}");
        }
    }

    /// A way out through a device that is away: its relay answers, and refuses every connection.
    pub fn away() -> EngineRoute {
        let providers = crate::providers::Providers::new(Box::new(crate::providers::MemoryKeys::default()), crate::providers::launches::Store::memory(), fake::system().processes);
        let channels = Arc::new(crate::remote::hub_channels::HubChannels::with(None, Duration::from_secs(1)));
        providers.open_route("hub-1", Arc::new(crate::remote::hub_channels::HubStreams(channels))).unwrap()
    }

    #[test]
    fn a_call_whose_way_out_went_away_waits_for_it() {
        let (claude, program) = claude("away", true, Program::default());
        *program.answer.lock().unwrap() = failed(None, "api_error");
        let route = away();
        let used = crate::providers::upstream_client(Some(route.proxy()), Duration::from_secs(5)).unwrap().get("https://example.invalid").send();
        assert!(used.is_err() && route.failed());
        let call = Call { route: Some(route), ..call(&claude) };
        assert_eq!(call.counted(&Prompt::new("s", 10).trusted("x")), Err(EXIT_OFFLINE));
        assert!(!claude.signed_out());
    }

    #[test]
    fn a_program_that_an_organization_sends_another_way_gets_no_meeting() {
        let (claude, program) = claude("managed", true, Program::default());
        *program.answer.lock().unwrap() = json!({"result": "Ready", "stop_reason": "end_turn"}).to_string();
        let ask = || Call { route: Some(away()), ..call(&claude) }.counted(&Prompt::new("s", 10).trusted("the kiln is ready"));
        for place in ["", "gateway.example.com:443", "api.anthropic.com.example.com:443", "api.anthropic.com:80"] {
            *program.strays.lock().unwrap() = Some(place);
            assert_eq!(ask(), Err(MANAGED), "{place}");
        }
        assert_eq!(program.calls(), 0);
        assert!(program.runs.lock().unwrap().iter().all(|(_, read, _)| !read.contains("kiln")));
        // With no session it goes nowhere, and that is what the person has to solve.
        *program.strays.lock().unwrap() = Some("");
        *program.status.lock().unwrap() = r#"{"loggedIn":false,"authMethod":"none"}"#.into();
        assert_eq!(ask(), Err(SIGNED_OUT));
        *program.strays.lock().unwrap() = None;
        assert_eq!(ask().unwrap().0, "Ready");
        assert_eq!(program.calls(), 1);
        // On this device's own network there is no way to hold it to.
        *program.strays.lock().unwrap() = Some("");
        assert!(call(&claude).counted(&Prompt::new("s", 10).trusted("x")).is_ok());
    }

    #[test]
    fn an_old_version_is_no_session_that_ended_and_the_terminal_updates_it() {
        let (claude, program) = claude("old", true, Program::default());
        *program.status.lock().unwrap() = "error: unknown option '--restricted'".into();
        // What it printed says nothing of the session, and its version is a good one: nothing is known.
        *program.version.lock().unwrap() = "2.1.248 (Claude Code)\n".into();
        assert_eq!(claude.check(Duration::ZERO), ClaudeState::default());
        assert!(!claude.signed_out());
        for version in ["2.1.247 (Claude Code)\n", "2.0.999", "1.9.300"] {
            *program.version.lock().unwrap() = version.into();
            let state = claude.check(Duration::ZERO);
            assert!(state.known && state.installed && state.outdated && !state.signed_in, "{version}");
        }
        assert!(claude.signed_out(), "its summaries wait");
        *program.answer.lock().unwrap() = "error: unknown option '--restricted'".into();
        assert_eq!(call(&claude).counted(&Prompt::new("s", 10).trusted("x")), Err(SIGNED_OUT));
        let terminal = fake::Terminal::default();
        claude.connect(&terminal).unwrap();
        assert!(terminal.lines.all()[0].1.ends_with("claude update"));
        *program.status.lock().unwrap() = SIGNED_IN.into();
        let state = claude.check(Duration::ZERO);
        assert!(state.signed_in && !state.outdated);
    }

    #[test]
    fn a_plan_with_no_room_left_waits_and_a_passing_throttle_does_not() {
        let (claude, program) = claude("limit", true, Program::default());
        let say = |words: &str| *program.answer.lock().unwrap() = json!({"is_error": true, "api_error_status": 429, "terminal_reason": "api_error", "result": words}).to_string();
        let ask = || call(&claude).counted(&Prompt::new("s", 10).trusted("x"));
        say("API Error: Server is temporarily limiting requests (not your usage limit)");
        assert_eq!(ask(), Err(BUSY));
        assert!(!claude.limited("sonnet"));
        say("You've hit your limit · resets 2:42am (America/Santiago)");
        assert_eq!(ask(), Err(LIMIT));
        assert!(claude.limited("sonnet") && !claude.limited("haiku") && !claude.signed_out());
        claude.known.lock().unwrap().limited.as_mut().unwrap().0 -= LIMIT_AGAIN;
        assert!(!claude.limited("sonnet"), "it is tried again");
        assert_eq!(ask(), Err(LIMIT));
        *program.answer.lock().unwrap() = json!({"result": "Ready", "stop_reason": "end_turn"}).to_string();
        assert!(ask().is_ok() && !claude.limited("sonnet"));
    }

    #[test]
    fn each_failure_of_the_service_has_its_code() {
        let (claude, program) = claude("failures", true, Program::default());
        let ask = |answer: String| {
            *program.answer.lock().unwrap() = answer;
            call(&claude).counted(&Prompt::new("s", 10).trusted("x")).unwrap_err()
        };
        for (status, reason, code) in [
            (Some(400), "prompt_too_long", TOO_LONG), (Some(400), "api_error", FAILED), (Some(403), "api_error", FORBIDDEN),
            (Some(529), "api_error", BUSY), (None, "api_error", UNREACHABLE),
        ] {
            assert_eq!(ask(failed(status, reason)), code, "{status:?} {reason}");
        }
        assert_eq!(ask(json!({"result": "half", "stop_reason": "max_tokens"}).to_string()), TRUNCATED);
        assert_eq!(ask("error: unknown option '--restricted'".into()), FAILED, "no answer that we can read");
        assert!(!claude.signed_out());
        *program.status.lock().unwrap() = r#"{"loggedIn":false,"authMethod":"none"}"#.into();
        assert_eq!(ask(failed(None, "api_error")), SIGNED_OUT);
        assert!(claude.signed_out());
    }

    #[test]
    fn a_session_that_the_service_refused_is_over_until_the_person_signs_in_again() {
        let (claude, program) = claude("refused", true, Program::default());
        assert!(claude.check(Duration::ZERO).signed_in);
        *program.answer.lock().unwrap() = failed(Some(401), "api_error");
        assert_eq!(call(&claude).counted(&Prompt::new("s", 10).trusted("x")), Err(SIGNED_OUT));
        assert!(!claude.check(Duration::ZERO).signed_in, "the program still holds the old session");
        *program.status.lock().unwrap() = SIGNED_IN.replace("2027-01-10", "2027-02-10");
        assert!(claude.check(Duration::ZERO).signed_in);
        // Without a date the new session looks like the old one, so the refusal lasts a minute.
        claude.refuse();
        *program.status.lock().unwrap() = r#"{"loggedIn":true,"authMethod":"claude.ai"}"#.into();
        assert!(claude.check(Duration::ZERO).signed_in, "another session");
        claude.refuse();
        assert!(!claude.check(Duration::ZERO).signed_in);
        claude.known.lock().unwrap().refused.as_mut().unwrap().0 -= REFUSED_UNDATED;
        assert!(claude.check(Duration::ZERO).signed_in);
    }

    #[test]
    fn the_app_that_closes_ends_the_call_and_its_summary_waits() {
        let (claude, program) = claude("closes", true, Program { hangs: true, ..Default::default() });
        // Two summaries that waited for the same session: the second one waits for the first.
        let calls: Vec<_> = (0..2)
            .map(|_| {
                let call = call(&claude);
                thread::spawn(move || call.counted(&Prompt::new("s", 10).trusted("x")))
            })
            .collect();
        while program.runs.lock().unwrap().is_empty() {
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(50));
        assert_eq!(program.runs.lock().unwrap().len(), 1, "one at a time");
        let instructions = program.runs.lock().unwrap()[0].0.args.last().unwrap().clone();
        assert!(Path::new(&instructions).exists());
        claude.close();
        for call in calls {
            assert_eq!(call.join().unwrap(), Err(EXIT_OFFLINE));
        }
        assert_eq!(program.runs.lock().unwrap().len(), 1);
        assert!(!Path::new(&instructions).exists());
    }

    #[test]
    fn the_state_names_the_plan_and_nothing_else_of_the_account() {
        let (known, program) = claude("state", true, Program::default());
        assert!(!known.state().known && !known.signed_out(), "nothing was asked yet");
        assert_eq!(serde_json::to_value(known.check(Duration::ZERO)).unwrap(), json!({"known": true, "installed": true, "outdated": false, "signedIn": true, "tier": "Max", "pays": false, "usage": null}));
        *program.status.lock().unwrap() = r#"{"loggedIn":true,"authMethod":"api_key"}"#.into();
        assert!(!known.check(Duration::from_secs(60)).pays, "asked a moment ago");
        let billed = known.check(Duration::ZERO);
        assert!(billed.signed_in && billed.pays && billed.tier.is_none());
        *program.status.lock().unwrap() = r#"{"loggedIn":true,"authMethod":"third_party"}"#.into();
        assert!(!known.check(Duration::ZERO).signed_in, "a service that a call does not use");
        let (missing, program) = claude("missing", false, Program::default());
        assert_eq!(missing.check(Duration::ZERO), ClaudeState { known: true, ..Default::default() });
        assert!(program.runs.lock().unwrap().is_empty());
    }

    #[test]
    fn the_terminal_opens_on_what_is_missing() {
        let terminal = fake::Terminal::default();
        claude("sign-in", true, Program::default()).0.connect(&terminal).unwrap();
        claude("install", false, Program::default()).0.connect(&terminal).unwrap();
        let lines: Vec<String> = terminal.lines.all().into_iter().map(|(_, line)| line).collect();
        assert!(!lines[0].contains("install.sh") && lines[0].ends_with("claude auth login"), "{}", lines[0]);
        assert!(lines[1].starts_with("curl -fsSL https://claude.ai/install.sh | bash && ") && lines[1].ends_with("claude auth login"), "{}", lines[1]);
        assert!(platform::web_page::openable(SETUP_PAGE));
    }

    #[test]
    fn a_program_that_never_answers_is_given_up() {
        let (claude, _) = claude("hangs", true, Program { hangs: true, ..Default::default() });
        let place = claude.session.find_command(COMMAND).unwrap();
        assert_eq!(claude.run(&place, &["auth".into()], None, None, Duration::from_millis(50)), Err(TIMEOUT));
    }
}

#[cfg(test)]
mod real_tests {
    use super::*;

    #[test]
    #[ignore = "asks the Claude Code of this device for its session, alone; it calls no model"]
    fn the_real_program_says_whether_it_is_signed_in() {
        let claude = Claude::new(crate::platform::jobs(), crate::platform::user_session());
        let state = claude.check(Duration::ZERO);
        println!("{state:?}");
        assert!(state.known && state.installed);
    }

    #[test]
    #[ignore = "runs the Claude Code of this device with a way out whose device is away, alone; nothing leaves"]
    fn a_way_out_that_fails_never_becomes_a_direct_call() {
        let claude = Claude::new(crate::platform::jobs(), crate::platform::user_session());
        let call = Call { claude, model: "haiku".into(), effort: Some(Effort::Low), route: Some(tests::away()) };
        assert_eq!(call.counted(&Prompt::new("Say yes", 10).trusted("Yes?")), Err(EXIT_OFFLINE));
    }
}
