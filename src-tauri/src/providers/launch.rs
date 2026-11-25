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
//! 3. That program connects to the socket. The app asks the kernel who connected (`LOCAL_PEERPID`
//!    and `getpeereid`), and answers only a process of this user that runs this same program.
//! 4. The app sends one line: the program, its arguments, and its variables, the token among them.
//!    Then it removes the socket, so nothing else can ask again.
//! 5. The program starts from an empty environment, keeps only `HOME`, `USER`, `LOGNAME`, `SHELL`,
//!    `TMPDIR`, `LANG`, `LC_*`, `TERM`, and `PATH`, adds the variables it received, and `exec`s the
//!    client. The process id stays the same, so the id the app learned in step 3 is the client's.
//! 6. The app checks that process every second, and ends the token when it exits. A token that no
//!    process took within two minutes ends too.

use super::settings::ProviderServer;
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

/// The word after the program name that starts the hand-off side.
pub const ARGUMENT: &str = "provider-launch";
/// The variable that carries the token to Codex. Its name goes in `env_key`, never the token.
pub const CODEX_TOKEN_VARIABLE: &str = "LAZY_WORKER_TOKEN";
const MAX_PLAN: usize = 64 * 1024;

/// The variables a child keeps from the login shell that started it.
const KEPT: [&str; 8] = ["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "TERM", "PATH"];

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

/// A TOML basic string, for a `-c key=value` argument of Codex.
fn toml(text: &str) -> String {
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
            let mut args = Vec::new();
            let mut option = |key: &str, value: &str| {
                args.push("-c".to_owned());
                args.push(format!("{key}={}", toml(value)));
            };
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
                args.push("-c".to_owned());
                args.push(format!("{key}={value}"));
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
            Plan { program: shell.to_owned(), args: vec!["-c".into(), command.clone()], env }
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
        Client::Other(command) => Plan { program: shell.to_owned(), args: vec!["-c".into(), command.clone()], env },
    }
}

/// What Claude Code runs with the Claude sign-in that a hub shares: the gateway of this launch as its
/// base, and the token of this launch where Claude Code takes a sign-in token. Claude Code then sends it
/// as `Authorization: Bearer` with its `oauth` beta, and the hub puts its own sign-in in. No model is
/// set, so the plan's own models answer.
pub fn claude_plan_plan(port: u16, token: &str) -> Plan {
    let env = vec![
        ("ANTHROPIC_BASE_URL".to_owned(), anthropic_base(port)),
        ("CLAUDE_CODE_OAUTH_TOKEN".to_owned(), token.to_owned()),
        ("ANTHROPIC_API_KEY".to_owned(), String::new()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".to_owned(), "1".to_owned()),
    ];
    Plan { program: "claude".into(), args: Vec::new(), env }
}

/// Quotes a word for a POSIX shell only when it needs it, so a copied line stays readable.
fn word(text: &str) -> String {
    let plain = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_./:@,+%=".contains(&byte));
    if plain { text.to_owned() } else { quote(text) }
}

/// The plan as one line for any terminal: its variables, then the program and its arguments. It runs
/// exactly what the hand-off would start, except that the shell keeps its other variables.
pub fn shell_line(plan: &Plan) -> String {
    let mut parts: Vec<String> = plan.env.iter().map(|(name, value)| format!("{name}={}", if value.is_empty() { String::new() } else { word(value) })).collect();
    parts.push(word(&plan.program));
    parts.extend(plan.args.iter().map(|arg| word(arg)));
    parts.join(" ")
}

/// The environment of the child: the kept variables of the starting program, then the plan's.
pub fn child_env(own: impl IntoIterator<Item = (OsString, OsString)>, plan: &[(String, String)]) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = own
        .into_iter()
        .filter(|(name, _)| {
            name.to_str()
                .is_some_and(|name| KEPT.contains(&name) || name.starts_with("LC_"))
        })
        .collect();
    for (name, value) in plan {
        env.retain(|(key, _)| key.to_str() != Some(name));
        env.push((name.into(), value.into()));
    }
    env
}

/// The command the starting program `exec`s.
pub fn command(plan: &Plan, own: impl IntoIterator<Item = (OsString, OsString)>) -> Command {
    let mut command = Command::new(&plan.program);
    command.args(&plan.args).env_clear().envs(child_env(own, &plan.env));
    command
}

/// Quotes text for a POSIX shell.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The line that the `.command` script runs. It names a socket and this program. Nothing secret.
pub fn script_line(program: &Path, socket: &Path) -> String {
    format!(
        "exec {} {ARGUMENT} {}",
        quote(&program.to_string_lossy()),
        quote(&socket.to_string_lossy())
    )
}

/// The app side of one hand-off.
pub struct Handoff {
    path: PathBuf,
    listener: UnixListener,
}

impl Handoff {
    pub fn create(directory: &Path, launch: &str) -> Result<Self, &'static str> {
        crate::remote::ensure_private_dir(directory).map_err(|_| "providerLaunchFailed")?;
        let path = directory.join(format!("{launch}.sock"));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(|_| "providerLaunchFailed")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|_| "providerLaunchFailed")?;
        listener.set_nonblocking(true).map_err(|_| "providerLaunchFailed")?;
        Ok(Self { path, listener })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Waits for the starting program, gives it the plan once, and answers its process id.
    pub fn serve(self, plan: &Plan, timeout: Duration) -> Result<i32, &'static str> {
        let deadline = Instant::now() + timeout;
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(pid) = trusted_peer(&stream) {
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

fn send(mut stream: UnixStream, plan: &Plan) -> Result<(), &'static str> {
    stream.set_nonblocking(false).map_err(|_| "providerLaunchFailed")?;
    stream.set_write_timeout(Some(Duration::from_secs(5))).map_err(|_| "providerLaunchFailed")?;
    let mut line = serde_json::to_vec(plan).map_err(|_| "providerLaunchFailed")?;
    line.push(b'\n');
    stream.write_all(&line).map_err(|_| "providerLaunchFailed")
}

/// The process id of the peer, when it is this user and this program.
fn trusted_peer(stream: &UnixStream) -> Option<i32> {
    if crate::remote::peer_uid(stream)? != crate::remote::our_uid() {
        return None;
    }
    let pid = peer_pid(stream)?;
    let own = std::env::current_exe().ok()?.canonicalize().ok()?;
    let peer = executable(pid)?.canonicalize().ok()?;
    (peer == own).then_some(pid)
}

#[cfg(target_os = "macos")]
fn peer_pid(stream: &UnixStream) -> Option<i32> {
    use std::os::fd::AsRawFd;
    let mut pid: libc::pid_t = 0;
    let mut length = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // SAFETY: the descriptor is open, and both pointers are valid for the size given.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut libc::pid_t).cast(),
            &mut length,
        )
    };
    (result == 0 && pid > 0).then_some(pid)
}

#[cfg(target_os = "macos")]
fn executable(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is valid for writes of its length.
    let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if length <= 0 {
        return None;
    }
    buffer.truncate(length as usize);
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(OsString::from_vec(buffer)))
}

#[cfg(not(target_os = "macos"))]
fn peer_pid(_stream: &UnixStream) -> Option<i32> {
    None
}

#[cfg(not(target_os = "macos"))]
fn executable(_pid: i32) -> Option<PathBuf> {
    None
}

/// The starting program's side: takes the plan from the socket.
pub fn receive(socket: &Path) -> Result<Plan, &'static str> {
    let stream = UnixStream::connect(socket).map_err(|_| "providerLaunchFailed")?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).map_err(|_| "providerLaunchFailed")?;
    let mut line = Vec::new();
    let mut reader = BufReader::new(stream).take(MAX_PLAN as u64);
    reader.read_until(b'\n', &mut line).map_err(|_| "providerLaunchFailed")?;
    serde_json::from_slice(&line).map_err(|_| "providerLaunchFailed")
}

use std::io::Read as _;

/// Started as `<program> provider-launch <socket>` by the `.command` script. It never returns when
/// the client starts, because `exec` replaces it.
pub fn run_if_requested() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    if args.get(1).is_none_or(|word| word != ARGUMENT) || args.len() != 3 {
        return None;
    }
    let socket = PathBuf::from(&args[2]);
    let plan = match receive(&socket) {
        Ok(plan) => plan,
        Err(_) => {
            eprintln!("Lazy Worker could not start this session. Open it again from Lazy Worker.");
            return Some(1);
        }
    };
    use std::os::unix::process::CommandExt;
    let error = command(&plan, std::env::vars_os()).exec();
    let _ = error;
    eprintln!("Lazy Worker could not start {}. Check that it is installed.", plan.program);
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

    #[test]
    fn a_copied_line_runs_what_the_hand_off_starts_and_quotes_only_what_needs_it() {
        let plan = Plan {
            program: "/bin/zsh".into(),
            args: vec!["-c".into(), "aider --model 'x'".into()],
            env: vec![("OPENAI_API_KEY".into(), "lw_ab".into()), ("EMPTY".into(), String::new()), ("A".into(), "x y".into())],
        };
        assert_eq!(shell_line(&plan), r#"OPENAI_API_KEY=lw_ab EMPTY= A='x y' /bin/zsh -c 'aider --model '\''x'\'''"#);
        let plan = claude_plan_plan(4242, "lw_t");
        assert_eq!(env(&plan, "CLAUDE_CODE_OAUTH_TOKEN"), Some("lw_t"));
        assert_eq!(env(&plan, "ANTHROPIC_BASE_URL"), Some("http://127.0.0.1:4242/anthropic"));
        assert_eq!(env(&plan, "ANTHROPIC_API_KEY"), Some(""));
        // The plan's own models answer, and no other credential is set.
        assert!(plan.env.iter().all(|(name, _)| !name.contains("MODEL") && name != "ANTHROPIC_AUTH_TOKEN"));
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

    #[test]
    fn codex_gets_its_provider_through_arguments_and_the_token_through_env_key() {
        let mut server = sample();
        server.name = "Kimi \"work\"".into();
        server.models.codex_review = Some("kimi-k3-review".into());
        let plan = plan(&Client::Codex, &server, 8901, TOKEN, None, Some("studio.local:8899"), "/bin/zsh").unwrap();
        assert_eq!(plan.program, "codex");
        no_token_in_arguments(&plan);
        assert_eq!(
            plan.args,
            [
                "-c", r#"model_provider="lazyworker""#,
                "-c", r#"model_providers.lazyworker.name="Kimi \"work\"""#,
                "-c", r#"model_providers.lazyworker.base_url="http://127.0.0.1:8901/openai/v1""#,
                "-c", r#"model_providers.lazyworker.env_key="LAZY_WORKER_TOKEN""#,
                "-c", r#"model_providers.lazyworker.wire_api="responses""#,
                "-c", r#"model="kimi-k3""#,
                "-c", r#"review_model="kimi-k3-review""#,
                "-c", "model_context_window=1048576",
            ]
        );
        assert_eq!(env(&plan, CODEX_TOKEN_VARIABLE), Some(TOKEN));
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
            ("glm", r#"model_reasoning_effort="max""#),
            ("deepseek", r#"model_reasoning_effort="high""#),
            ("minimax", "model_context_window=524288"),
        ] {
            server.template = template.into();
            let plan = plan(&Client::Codex, &server, 8901, TOKEN, None, None, "/bin/zsh").unwrap();
            no_token_in_arguments(&plan);
            assert_eq!(plan.args[plan.args.len() - 2..], ["-c".to_owned(), pair.to_owned()], "{template}");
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
        assert_eq!((plan.program.as_str(), plan.args.as_slice()), ("/bin/zsh", ["-c".to_owned(), "opencode".to_owned()].as_slice()));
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
        let names: Vec<_> = env.iter().map(|(name, _)| name.to_str().unwrap()).collect();
        assert_eq!(names, ["HOME", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG", "LC_ALL", "TERM", "PATH", "ANTHROPIC_BASE_URL"]);
        assert_eq!(env.last().unwrap().1, "http://127.0.0.1:1/anthropic");

        // The real process sees the same: nothing of the app's own environment comes through.
        let probe = Plan { program: "/usr/bin/env".into(), args: Vec::new(), env: vec![("LW_MODEL".into(), "m".into())] };
        let output = command(&probe, own).output().unwrap();
        let printed = String::from_utf8(output.stdout).unwrap();
        let mut lines: Vec<_> = printed.lines().map(|line| line.split('=').next().unwrap()).collect();
        lines.sort_unstable();
        assert_eq!(lines, ["HOME", "LANG", "LC_ALL", "LOGNAME", "LW_MODEL", "PATH", "SHELL", "TERM", "TMPDIR", "USER"]);
    }

    #[test]
    fn the_script_names_a_socket_and_the_plan_goes_once_to_this_program_only() {
        let directory = std::env::temp_dir().join(format!("lw-launch-test-{}", std::process::id()));
        let handoff = Handoff::create(&directory, "abc123").unwrap();
        let socket = handoff.path().to_owned();
        let mode = std::fs::metadata(&socket).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(std::fs::metadata(&directory).unwrap().permissions().mode() & 0o777, 0o700);

        let line = script_line(Path::new("/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker"), &socket);
        assert!(line.starts_with("exec '/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker' provider-launch '"));
        assert!(!line.contains(TOKEN));

        let plan = Plan { program: "claude".into(), args: Vec::new(), env: vec![("ANTHROPIC_AUTH_TOKEN".into(), TOKEN.into())] };
        let sent = plan.clone();
        let server = std::thread::spawn(move || handoff.serve(&sent, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(100));
        // This test process runs this same program, so it may take the plan.
        assert_eq!(receive(&socket).unwrap(), plan);
        assert_eq!(server.join().unwrap(), Ok(std::process::id() as i32));
        assert!(!socket.exists(), "the socket is gone after one hand-off");
        assert!(receive(&socket).is_err());

        let late = Handoff::create(&directory, "late").unwrap();
        let path = late.path().to_owned();
        assert_eq!(late.serve(&plan, Duration::from_millis(100)), Err("providerLaunchTimeout"));
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn toml_strings_are_escaped() {
        assert_eq!(toml(r#"a"b\c"#), r#""a\"b\\c""#);
        assert_eq!(toml("x\ny"), "\"x\\u000Ay\"");
    }
}
