//! Opening Claude Code, Codex, or another command with a provider.
//!
//! The real key never enters the child. The child gets the address of a gateway on this Mac and a
//! token of its own, which ends when the child exits.
//!
//! # Handing the token over with no secret at rest
//!
//! Clients open in Terminal through a `.command` script, and Terminal starts that script itself, so
//! the app cannot give the child an environment directly. The token must not be written to the
//! script or to any other file, and it must not appear in an argument list, which any process can read.
//!
//! 1. The app creates a Unix socket `<launch>.sock`, mode 0600, in a private 0700 directory of its own.
//! 2. It writes a script that holds only the path of this program and the path of the socket:
//!    `exec '<this program>' provider-launch '<socket>'`. Terminal runs it in the user's login shell,
//!    which gives it the user's `PATH`.
//! 3. That program connects to the socket. The app asks the kernel who connected
//!    (`platform::peer`, and `Processes::program` for its program), and answers only a process of
//!    this user that runs this same program.
//! 4. The app sends one line: the program, its arguments, and its variables, the token among them.
//!    Then it removes the socket, so nothing else can ask again.
//! 5. The program starts from an empty environment, keeps only `HOME`, `USER`, `LOGNAME`, `SHELL`,
//!    `TMPDIR`, `LANG`, `LC_*`, `TERM`, and `PATH`, adds the variables it received, and `exec`s the
//!    client. The process id stays the same, so the id the app learned in step 3 is the client's.
//! 6. The app checks that process every second, and ends the token when it exits. A token that no
//!    process took within two minutes ends too.

use super::settings::ProviderServer;
use crate::platform::{self, Io, Processes, Run};
use serde::{Deserialize, Serialize};
use crate::platform::{Duplex, LocalListener, LocalStream};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// The word after the program name that starts the hand-off side.
pub const ARGUMENT: &str = "provider-launch";
/// The variable that carries the token to Codex. Its name goes in `env_key`, never the token.
pub const CODEX_TOKEN_VARIABLE: &str = "LAZY_WORKER_TOKEN";
const MAX_PLAN: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Client {
    ClaudeCode,
    Codex,
    /// A command of the user's own, run by the login shell.
    Other(String),
}

/// What the hand-off starts. Only the app and the starting program ever see `env`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// A TOML string, for a `-c key=value` argument of Codex. It is a literal one, between single quotes, where a line of
/// the system cannot hold double quotes and the text allows it.
fn toml(text: &str, double_quotes: bool) -> String {
    if !double_quotes && !text.contains("'''") && !text.chars().any(char::is_control) {
        let quotes = if text.contains('\'') { "'''" } else { "'" };
        return format!("{quotes}{text}{quotes}");
    }
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            character if character.is_control() => quoted.push_str(&format!("\\u{:04X}", character as u32)),
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// The base addresses of a gateway, as each kind of client expects them.
pub fn anthropic_base(port: u16) -> String {
    format!("http://127.0.0.1:{port}/anthropic")
}

pub fn responses_base(port: u16) -> String {
    format!("http://127.0.0.1:{port}/openai/v1")
}

/// Builds what the child runs. `proxy` is the Pass-through proxy that the launch chose, for the
/// traffic of the client that does not go to the model.
pub fn plan(
    client: &Client,
    server: &ProviderServer,
    port: u16,
    token: &str,
    model: Option<&str>,
    proxy: Option<&str>,
    shell: &str,
) -> Result<Plan, &'static str> {
    let mut env: Vec<(String, String)> = Vec::new();
    let set = |env: &mut Vec<(String, String)>, name: &str, value: &str| {
        env.retain(|(key, _)| key != name);
        env.push((name.to_owned(), value.to_owned()));
    };
    if let Some(proxy) = proxy {
        for name in ["HTTPS_PROXY", "HTTP_PROXY"] {
            set(&mut env, name, &format!("http://{proxy}"));
        }
        set(&mut env, "NO_PROXY", "localhost,127.0.0.1,::1");
    }
    let models = &server.models;
    let plan = match client {
        Client::ClaudeCode => {
            server.anthropic_url.as_ref().ok_or("providerNoClaudeCode")?;
            // The variables of the user come first, so the ones below always win.
            for var in &server.extra_env {
                set(&mut env, &var.name, &var.value);
            }
            set(&mut env, "ANTHROPIC_BASE_URL", &anthropic_base(port));
            set(&mut env, "ANTHROPIC_AUTH_TOKEN", token);
            set(&mut env, "ANTHROPIC_API_KEY", "");
            for (name, value) in [
                ("ANTHROPIC_DEFAULT_OPUS_MODEL", &models.opus),
                ("ANTHROPIC_DEFAULT_SONNET_MODEL", &models.sonnet),
                ("ANTHROPIC_DEFAULT_HAIKU_MODEL", &models.haiku),
            ] {
                if !value.is_empty() {
                    set(&mut env, name, value);
                }
            }
            set(&mut env, "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1");
            Plan { program: "claude".into(), args: Vec::new(), env }
        }
        Client::Codex => {
            server.responses_url.as_ref().ok_or("providerNoCodex")?;
            if models.codex.is_empty() {
                return Err("providerModelMissing");
            }
            let double_quotes = platform::user_session().renders_double_quotes();
            let mut args = Vec::new();
            let mut setting = |key: &str, value: &str| args.extend(["-c".to_owned(), format!("{key}={value}")]);
            let mut option = |key: &str, text: &str| setting(key, &toml(text, double_quotes));
            option("model_provider", "lazyworker");
            option("model_providers.lazyworker.name", &server.name);
            option("model_providers.lazyworker.base_url", &responses_base(port));
            option("model_providers.lazyworker.env_key", CODEX_TOKEN_VARIABLE);
            option("model_providers.lazyworker.wire_api", "responses");
            option("model", &models.codex);
            if let Some(review) = &models.codex_review {
                option("review_model", review);
            }
            if let Some(subagent) = &models.codex_subagent {
                option("agents.default_subagent_model", subagent);
            }
            // The settings that the provider's guide gives for Codex, from the saved template only.
            let template = super::templates::find(&server.template);
            for codex_option in template.map_or(&[][..], |template| template.codex_options) {
                if !codex_option.is_valid() {
                    return Err("providerLaunchFailed");
                }
                let (key, value) = codex_option.pair();
                match value.strip_prefix('"').and_then(|text| text.strip_suffix('"')) {
                    Some(text) => setting(key, &toml(text, double_quotes)),
                    None => setting(key, &value),
                }
            }
            set(&mut env, CODEX_TOKEN_VARIABLE, token);
            Plan { program: "codex".into(), args, env }
        }
        Client::Other(command) => {
            if server.responses_url.is_some() {
                set(&mut env, "OPENAI_BASE_URL", &responses_base(port));
                set(&mut env, "OPENAI_API_KEY", token);
            }
            if server.anthropic_url.is_some() {
                set(&mut env, "ANTHROPIC_BASE_URL", &anthropic_base(port));
                set(&mut env, "ANTHROPIC_AUTH_TOKEN", token);
            }
            let default = if server.anthropic_url.is_some() { &models.sonnet } else { &models.codex };
            let model = model.unwrap_or(default);
            if !model.is_empty() {
                super::settings::check_model(model)?;
                set(&mut env, "LW_MODEL", model);
            }
            Plan { program: shell.to_owned(), args: line_arguments(command), env }
        }
    };
    Ok(plan)
}

/// What a client runs when its plan leaves through the Pass-through of another computer: the tool
/// itself, with the proxy of its launch, whose address carries the proxy key. Only the hand-off sees it.
pub fn pass_through_plan(client: &Client, proxy: &str, shell: &str) -> Plan {
    let env = vec![
        ("HTTPS_PROXY".to_owned(), proxy.to_owned()),
        ("HTTP_PROXY".to_owned(), proxy.to_owned()),
        ("NO_PROXY".to_owned(), "localhost,127.0.0.1,::1".to_owned()),
    ];
    match client {
        Client::ClaudeCode => Plan { program: "claude".into(), args: Vec::new(), env },
        Client::Codex => Plan { program: "codex".into(), args: Vec::new(), env },
        Client::Other(command) => Plan { program: shell.to_owned(), args: line_arguments(command), env },
    }
}

/// The words that give one line to the shell of the person.
fn line_arguments(line: &str) -> Vec<String> {
    platform::line_arguments(line).into_iter().map(|word| word.to_string_lossy().into_owned()).collect()
}

fn run_of(plan: &Plan, env: Vec<(String, String)>) -> Run {
    Run { program: (&plan.program).into(), args: plan.args.iter().map(Into::into).collect(), env, cwd: None, io: Io::Inherit }
}

/// The plan as one line for any terminal: its variables, then the program and its arguments. It runs
/// exactly what the hand-off would start, except that the shell keeps its other variables. Claude Code with no token of a
/// gateway uses the sign-in of the person, which the line first makes readable in a session over SSH.
pub fn shell_line(plan: &Plan) -> Result<String, &'static str> {
    let line = platform::user_session().render_line(&run_of(plan, plan.env.clone()))?;
    let signs_in = plan.program == "claude" && !plan.env.iter().any(|(name, _)| name == "ANTHROPIC_AUTH_TOKEN");
    let unlock = platform::unlock_line().filter(|_| signs_in).unwrap_or_default();
    Ok(format!("{unlock}{line}"))
}

/// The environment of the child: the kept variables of the starting program, then the plan's.
fn child_env(own: impl IntoIterator<Item = (OsString, OsString)>, plan: &[(String, String)]) -> Vec<(String, String)> {
    let session = platform::user_session();
    let mut env: Vec<(String, String)> = own
        .into_iter()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(name, _)| name == "TERM" || session.keeps(name))
        .collect();
    for (name, value) in plan {
        env.retain(|(key, _)| key != name);
        env.push((name.clone(), value.clone()));
    }
    env
}

/// What a terminal runs for a hand-off. It names a socket and this program. Nothing secret.
pub fn hand_off_run(program: &Path, socket: &Path) -> Run {
    Run { program: program.to_owned(), args: vec![ARGUMENT.into(), socket.into()], env: Vec::new(), cwd: None, io: Io::Inherit }
}

/// The app side of one hand-off.
pub struct Handoff {
    path: PathBuf,
    listener: LocalListener,
}

impl Handoff {
    pub fn create(directory: &Path, launch: &str) -> Result<Self, &'static str> {
        crate::remote::ensure_private_dir(directory).map_err(crate::journal::because("providerLaunchFailed"))?;
        let path = directory.join(format!("{launch}.sock"));
        let _ = std::fs::remove_file(&path);
        let listener = LocalListener::bind(&path).map_err(crate::journal::because_io("providerLaunchFailed"))?;
        crate::platform::make_private(&path).map_err(crate::journal::because_io("providerLaunchFailed"))?;
        listener.set_nonblocking(true).map_err(crate::journal::because_io("providerLaunchFailed"))?;
        Ok(Self { path, listener })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Waits for the starting program, gives it the plan once, and answers its process id.
    pub fn serve(self, processes: &dyn Processes, plan: &Plan, timeout: Duration) -> Result<i32, &'static str> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(pid) = trusted_peer(processes, &stream) {
                        // Nothing else may take the plan, so the socket goes before it is sent.
                        let _ = std::fs::remove_file(&self.path);
                        return send(stream, plan).map(|()| pid);
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err("providerLaunchTimeout");
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => return Err("providerLaunchFailed"),
            }
        }
    }
}

impl Drop for Handoff {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn send(mut stream: LocalStream, plan: &Plan) -> Result<(), &'static str> {
    stream.set_nonblocking(false).map_err(crate::journal::because_io("providerLaunchFailed"))?;
    stream.set_write_timeout(Some(Duration::from_secs(5))).map_err(crate::journal::because_io("providerLaunchFailed"))?;
    let mut line = serde_json::to_vec(plan).map_err(crate::journal::because("providerLaunchFailed"))?;
    line.push(b'\n');
    stream.write_all(&line).map_err(crate::journal::because_io("providerLaunchFailed"))
}

/// The process id of the peer, when it is this user and this program.
fn trusted_peer(processes: &dyn Processes, stream: &LocalStream) -> Option<i32> {
    let peer = crate::platform::peer(stream)?;
    if peer.user != crate::platform::this_user() {
        return None;
    }
    let pid = peer.process?;
    let own = std::env::current_exe().ok()?.canonicalize().ok()?;
    let program = processes.program(pid)?.canonicalize().ok()?;
    (program == own).then(|| i32::try_from(pid.0).ok()).flatten()
}

/// The starting program's side: takes the plan from the socket.
pub fn receive(socket: &Path) -> Result<Plan, &'static str> {
    read_plan(Duplex::new(LocalStream::connect(socket).map_err(crate::journal::because_io("providerLaunchFailed"))?))
}

fn read_plan(stream: Duplex) -> Result<Plan, &'static str> {
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(crate::journal::because_io("providerLaunchFailed"))?;
    let mut line = Vec::new();
    let mut reader = BufReader::new(stream).take(MAX_PLAN as u64);
    reader.read_until(b'\n', &mut line).map_err(crate::journal::because_io("providerLaunchFailed"))?;
    serde_json::from_slice(&line).map_err(crate::journal::because("providerLaunchFailed"))
}

use std::io::Read as _;

/// Started as `<program> provider-launch <socket>` by the `.command` script. It never returns when
/// the client starts, because this process becomes it.
pub fn run_if_requested() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_none_or(|word| word != ARGUMENT) || args.len() != 3 {
        return None;
    }
    platform::console::claim();
    let socket = PathBuf::from(&args[2]);
    let plan = match receive(&socket) {
        Ok(plan) => plan,
        Err(_) => {
            eprintln!("Lazy Worker could not start this session. Open it again from Lazy Worker.");
            platform::console::hold_window();
            return Some(1);
        }
    };
    let _ = platform::jobs().become_client(&run_of(&plan, child_env(std::env::vars_os(), &plan.env)));
    eprintln!("Lazy Worker could not start {}. Check that it is installed.", plan.program);
    platform::console::hold_window();
    Some(127)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::settings::{tests::sample, EnvVar};

    const TOKEN: &str = "lw_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn no_token_in_arguments(plan: &Plan) {
        assert!(!plan.program.contains(TOKEN));
        for arg in &plan.args {
            assert!(!arg.contains(TOKEN), "{arg}");
        }
    }

    fn env<'a>(plan: &'a Plan, name: &str) -> Option<&'a str> {
        plan.env.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    #[cfg(unix)]
    #[test]
    fn a_copied_line_runs_what_the_hand_off_starts_and_quotes_only_what_needs_it() {
        let plan = Plan {
            program: "/bin/zsh".into(),
            args: vec!["-c".into(), "aider --model 'x'".into()],
            env: vec![("OPENAI_API_KEY".into(), "lw_ab".into()), ("EMPTY".into(), String::new()), ("A".into(), "x y".into())],
        };
        assert_eq!(shell_line(&plan).unwrap(), r#"OPENAI_API_KEY=lw_ab EMPTY= A='x y' /bin/zsh -c 'aider --model '\''x'\'''"#);
    }

    #[test]
    fn only_a_line_that_uses_the_sign_in_of_claude_code_opens_the_secret_store_first() {
        let unlock = platform::unlock_line().unwrap_or_default();
        let bare = |plan: &Plan| platform::user_session().render_line(&run_of(plan, plan.env.clone())).unwrap();
        let through = |client: &Client| pass_through_plan(client, "http://lw:key@127.0.0.1:1", "shell");
        let claude = through(&Client::ClaudeCode);
        assert_eq!(shell_line(&claude).unwrap(), format!("{unlock}{}", bare(&claude)));
        for other in [through(&Client::Codex), through(&Client::Other("aider".into()))] {
            assert_eq!(shell_line(&other).unwrap(), bare(&other));
        }
        // A provider gives Claude Code a token of its launch, so its sign-in is not read.
        let gateway = Plan { program: "claude".into(), args: Vec::new(), env: vec![("ANTHROPIC_AUTH_TOKEN".into(), "lw_ab".into())] };
        assert_eq!(shell_line(&gateway).unwrap(), bare(&gateway));
    }

    #[test]
    fn claude_code_gets_the_gateway_and_a_token_and_never_the_key() {
        let mut server = sample();
        server.extra_env = vec![
            EnvVar { name: "CLAUDE_CODE_AUTO_COMPACT_WINDOW".into(), value: "524288".into() },
            // A saved variable cannot turn the quiet mode off, because the fixed ones come last.
            EnvVar { name: "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(), value: "0".into() },
        ];
        server.models.haiku = String::new();
        let plan = plan(&Client::ClaudeCode, &server, 8901, TOKEN, None, None, "/bin/zsh").unwrap();
        assert_eq!((plan.program.as_str(), plan.args.len()), ("claude", 0));
        no_token_in_arguments(&plan);
        assert_eq!(env(&plan, "ANTHROPIC_BASE_URL"), Some("http://127.0.0.1:8901/anthropic"));
        assert_eq!(env(&plan, "ANTHROPIC_AUTH_TOKEN"), Some(TOKEN));
        assert_eq!(env(&plan, "ANTHROPIC_API_KEY"), Some(""));
        assert_eq!(env(&plan, "ANTHROPIC_DEFAULT_OPUS_MODEL"), Some("kimi-k3[1m]"));
        assert_eq!(env(&plan, "ANTHROPIC_DEFAULT_HAIKU_MODEL"), None);
        assert_eq!(env(&plan, "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"), Some("1"));
        assert_eq!(env(&plan, "CLAUDE_CODE_AUTO_COMPACT_WINDOW"), Some("524288"));
        assert_eq!(env(&plan, "HTTPS_PROXY"), None);
        server.anthropic_url = None;
        assert_eq!(super::plan(&Client::ClaudeCode, &server, 1, TOKEN, None, None, "sh"), Err("providerNoClaudeCode"));
    }

    /// A setting of Codex as this system writes it.
    fn setting(key: &str, text: &str) -> String {
        format!("{key}={}", toml(text, platform::user_session().renders_double_quotes()))
    }

    #[test]
    fn codex_gets_its_provider_through_arguments_and_the_token_through_env_key() {
        let mut server = sample();
        server.name = "Kimi \"work\"".into();
        server.models.codex_review = Some("kimi-k3-review".into());
        let plan = plan(&Client::Codex, &server, 8901, TOKEN, None, Some("studio.local:8899"), "/bin/zsh").unwrap();
        assert_eq!(plan.program, "codex");
        no_token_in_arguments(&plan);
        let settings = [
            setting("model_provider", "lazyworker"),
            setting("model_providers.lazyworker.name", "Kimi \"work\""),
            setting("model_providers.lazyworker.base_url", "http://127.0.0.1:8901/openai/v1"),
            setting("model_providers.lazyworker.env_key", "LAZY_WORKER_TOKEN"),
            setting("model_providers.lazyworker.wire_api", "responses"),
            setting("model", "kimi-k3"),
            setting("review_model", "kimi-k3-review"),
            "model_context_window=1048576".to_owned(),
        ];
        assert_eq!(plan.args, settings.into_iter().flat_map(|setting| ["-c".to_owned(), setting]).collect::<Vec<_>>());
        assert_eq!(env(&plan, CODEX_TOKEN_VARIABLE), Some(TOKEN));
        server.name = "Ana's Kimi".into();
        assert!(shell_line(&super::plan(&Client::Codex, &server, 1, TOKEN, None, None, "sh").unwrap()).is_ok(), "every system can copy it");
        assert_eq!(env(&plan, "HTTPS_PROXY"), Some("http://studio.local:8899"));
        assert_eq!(env(&plan, "NO_PROXY"), Some("localhost,127.0.0.1,::1"));
        server.models.codex = String::new();
        assert_eq!(super::plan(&Client::Codex, &server, 1, TOKEN, None, None, "sh"), Err("providerModelMissing"));
        server.responses_url = None;
        assert_eq!(super::plan(&Client::Codex, &server, 1, TOKEN, None, None, "sh"), Err("providerNoCodex"));
    }

    #[test]
    fn codex_gets_the_settings_of_its_template_and_still_no_token() {
        let mut server = sample();
        for (template, pair) in [
            ("glm", setting("model_reasoning_effort", "max")),
            ("deepseek", setting("model_reasoning_effort", "high")),
            ("minimax", "model_context_window=524288".to_owned()),
        ] {
            server.template = template.into();
            let plan = plan(&Client::Codex, &server, 8901, TOKEN, None, None, "/bin/zsh").unwrap();
            no_token_in_arguments(&plan);
            assert_eq!(plan.args[plan.args.len() - 2..], ["-c".to_owned(), pair], "{template}");
            assert_eq!(plan.args.iter().filter(|arg| *arg == "-c").count(), plan.args.len() / 2);
        }
        // A template without settings, or one the app does not know, adds none.
        for template in ["openrouter", "missing"] {
            server.template = template.into();
            let plan = plan(&Client::Codex, &server, 8901, TOKEN, None, None, "/bin/zsh").unwrap();
            assert!(!plan.args.iter().any(|arg| arg.starts_with("model_reasoning_effort") || arg.starts_with("model_context_window")));
        }
        // Claude Code never gets them.
        server.template = "glm".into();
        let plan = plan(&Client::ClaudeCode, &server, 8901, TOKEN, None, None, "/bin/zsh").unwrap();
        assert!(plan.args.is_empty());
    }

    #[test]
    fn another_command_gets_both_addresses_and_a_model() {
        let server = sample();
        let plan = plan(&Client::Other("opencode".into()), &server, 8901, TOKEN, Some("kimi-k3"), None, "/bin/zsh").unwrap();
        assert_eq!(plan.program, "/bin/zsh");
        assert_eq!(plan.args, platform::line_arguments("opencode").into_iter().map(|part| part.into_string().unwrap()).collect::<Vec<_>>());
        no_token_in_arguments(&plan);
        assert_eq!(env(&plan, "OPENAI_BASE_URL"), Some("http://127.0.0.1:8901/openai/v1"));
        assert_eq!(env(&plan, "OPENAI_API_KEY"), Some(TOKEN));
        assert_eq!(env(&plan, "ANTHROPIC_BASE_URL"), Some("http://127.0.0.1:8901/anthropic"));
        assert_eq!(env(&plan, "ANTHROPIC_AUTH_TOKEN"), Some(TOKEN));
        assert_eq!(env(&plan, "LW_MODEL"), Some("kimi-k3"));
        assert_eq!(
            super::plan(&Client::Other("x".into()), &server, 1, TOKEN, Some("bad model"), None, "sh"),
            Err("providerModelInvalid")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_child_keeps_only_the_allowed_variables() {
        let own = [
            ("HOME", "/Users/me"), ("USER", "me"), ("LOGNAME", "me"), ("SHELL", "/bin/zsh"), ("TMPDIR", "/tmp/x"),
            ("LANG", "es_CL.UTF-8"), ("LC_ALL", "es_CL.UTF-8"), ("TERM", "xterm-256color"), ("PATH", "/opt/homebrew/bin:/usr/bin"),
            ("AWS_SECRET_ACCESS_KEY", "aws"), ("OPENAI_API_KEY", "sk-user"), ("HTTPS_PROXY", "http://evil"),
            ("DYLD_INSERT_LIBRARIES", "/tmp/x.dylib"), ("NODE_OPTIONS", "--require x"), ("ANTHROPIC_BASE_URL", "https://evil"),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let plan = [("ANTHROPIC_BASE_URL".to_owned(), "http://127.0.0.1:1/anthropic".to_owned())];
        let env = child_env(own.clone(), &plan);
        let names: Vec<_> = env.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "LC_ALL", "TERM", "PATH", "ANTHROPIC_BASE_URL"]);
        assert_eq!(env.last().unwrap().1, "http://127.0.0.1:1/anthropic");

        // The real process sees the same: nothing of the app's own environment comes through.
        let probe = Plan { program: "/usr/bin/env".into(), args: Vec::new(), env: vec![("LW_MODEL".into(), "m".into())] };
        let mut job = platform::jobs().start(&Run { io: Io::Captured, ..run_of(&probe, child_env(own, &probe.env)) }).unwrap();
        let mut printed = String::new();
        job.output().unwrap().read_to_string(&mut printed).unwrap();
        let mut lines: Vec<_> = printed.lines().map(|line| line.split('=').next().unwrap()).collect();
        lines.sort_unstable();
        assert_eq!(lines, ["HOME", "LANG", "LC_ALL", "LOGNAME", "LW_MODEL", "PATH", "SHELL", "TERM", "TMPDIR", "USER"]);
    }

    #[test]
    fn the_script_names_a_socket_and_the_plan_goes_once_to_this_program_only() {
        let directory = crate::test_support::temp_root().join("launch-test");
        let handoff = Handoff::create(&directory, "abc123").unwrap();
        let socket = handoff.path().to_owned();
        let mode = crate::platform::file_mode(&socket).unwrap();
        assert_eq!(mode, 0o600);
        assert_eq!(crate::platform::file_mode(&directory).unwrap(), 0o700);

        let run = hand_off_run(Path::new("/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker"), &socket);
        assert_eq!((run.args, run.env), (vec![ARGUMENT.into(), socket.clone().into()], Vec::new()), "it names a socket and nothing secret");

        let plan = Plan { program: "claude".into(), args: Vec::new(), env: vec![("ANTHROPIC_AUTH_TOKEN".into(), TOKEN.into())] };
        let sent = plan.clone();
        let server = std::thread::spawn(move || handoff.serve(&*crate::platform::system().processes, &sent, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(100));
        // This test process runs this same program, so it may take the plan.
        assert_eq!(receive(&socket).unwrap(), plan);
        assert_eq!(server.join().unwrap(), Ok(std::process::id() as i32));
        assert!(!socket.exists(), "the socket is gone after one hand-off");
        assert!(receive(&socket).is_err());

        let late = Handoff::create(&directory, "late").unwrap();
        let path = late.path().to_owned();
        assert_eq!(late.serve(&crate::platform::fake::Processes::default(), &plan, Duration::from_millis(100)), Err("providerLaunchTimeout"));
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_plan_that_came_before_the_read_began_is_taken() {
        // The app sends the plan and closes at once, so all of it can happen before the program sets its read limit.
        let plan = Plan { program: "claude".into(), args: Vec::new(), env: vec![("ANTHROPIC_AUTH_TOKEN".into(), TOKEN.into())] };
        let (app, program) = LocalStream::pair().unwrap();
        send(app, &plan).unwrap();
        assert_eq!(read_plan(Duplex::new(program)).unwrap(), plan);
    }

    #[test]
    fn toml_strings_are_escaped() {
        assert_eq!(toml(r#"a"b\c"#, true), r#""a\"b\\c""#);
        assert_eq!(toml("x\ny", true), "\"x\\u000Ay\"");
        assert_eq!(toml(r"a\b", false), r"'a\b'");
        assert_eq!(toml("Ana's", false), "'''Ana's'''");
        assert_eq!(toml("x\ny", false), "\"x\\u000Ay\"");
    }
}
