//! A provider server as the preferences keep it. It never holds a key: the key is in the Keychain.
//!
//! Every field is checked here, at the trust boundary, before it is saved or used.

use serde::{Deserialize, Serialize};

pub const MAX_SERVERS: usize = 32;
const MAX_NAME: usize = 60;
const MAX_URL: usize = 512;
const MAX_MODEL: usize = 128;
const MAX_HEADERS: usize = 8;
const MAX_HEADER_VALUE: usize = 1024;
const MAX_ENV: usize = 16;
const MAX_ENV_VALUE: usize = 512;
/// The first port a new provider server is offered.
pub const FIRST_PORT: u16 = 8900;

/// How the gateway hands the key to the Anthropic side of the provider. The Responses side always uses Bearer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyHeader {
    #[default]
    Bearer,
    XApiKey,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Models {
    pub opus: String,
    pub sonnet: String,
    pub haiku: String,
    pub codex: String,
    /// `None` uses the Codex model.
    pub codex_review: Option<String>,
    /// `None` uses the Codex model.
    pub codex_subagent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Header {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderServer {
    /// Empty in a new server. The app gives it an id when it saves it.
    #[serde(default)]
    pub id: String,
    pub template: String,
    pub name: String,
    pub icon: String,
    /// The base that Claude Code would use as `ANTHROPIC_BASE_URL`.
    #[serde(default)]
    pub anthropic_url: Option<String>,
    /// The base that Codex would use as `base_url`. It appends `/responses` and `/models`.
    #[serde(default)]
    pub responses_url: Option<String>,
    #[serde(default)]
    pub models: Models,
    pub port: u16,
    #[serde(default)]
    pub quick_start: bool,
    #[serde(default)]
    pub key_header: KeyHeader,
    /// Sent to the provider with every request. Not secret, but only the person here reads them.
    #[serde(default)]
    pub extra_headers: Vec<Header>,
    /// Given to Claude Code only. Never a key.
    #[serde(default)]
    pub extra_env: Vec<EnvVar>,
}

pub fn is_slug(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// An `https` address, or an `http` one to this machine only. No user name, password, query, or fragment.
/// Answers the address without a final slash.
pub fn check_url(text: &str) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty() || text.len() > MAX_URL || text.chars().any(char::is_control) {
        return Err("providerUrlInvalid");
    }
    let url = reqwest::Url::parse(text).map_err(|_| "providerUrlInvalid")?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.cannot_be_a_base()
    {
        return Err("providerUrlInvalid");
    }
    url.host_str().filter(|host| !host.is_empty()).ok_or("providerUrlInvalid")?;
    match url.scheme() {
        "https" => {}
        // Plain HTTP carries the key in clear text, so it stays on this machine: Ollama, LM Studio.
        "http" if is_loopback_url(&url) => {}
        "http" => return Err("providerUrlNotLocal"),
        _ => return Err("providerUrlInvalid"),
    }
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// True for an address that the gateway may reach over plain HTTP: `localhost` or a loopback address.
pub fn is_loopback_url(url: &reqwest::Url) -> bool {
    url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .trim_start_matches('[')
                .trim_end_matches(']')
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    })
}

/// Letters, digits, and the few signs that model ids use. The Codex arguments quote it as TOML.
pub fn check_model(text: &str) -> Result<(), &'static str> {
    let valid = text.len() <= MAX_MODEL
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-:/@[]~+".contains(&byte));
    valid.then_some(()).ok_or("providerModelInvalid")
}

/// Headers that the gateway sets itself, or that change how HTTP frames the request.
const RESERVED_HEADERS: [&str; 15] = [
    "authorization",
    "x-api-key",
    "host",
    "content-length",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "upgrade",
    "cookie",
    "origin",
    "expect",
];

pub fn check_header(header: &Header) -> Result<(), &'static str> {
    let name_valid = !header.name.is_empty()
        && header.name.len() <= 64
        && header
            .name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        && !RESERVED_HEADERS
            .iter()
            .any(|reserved| header.name.eq_ignore_ascii_case(reserved));
    let value_valid = header.value.len() <= MAX_HEADER_VALUE
        && header.value.bytes().all(|byte| (0x20..0x7f).contains(&byte));
    (name_valid && value_valid)
        .then_some(())
        .ok_or("providerHeaderInvalid")
}

/// The variables a user may add for Claude Code. They tune Claude Code. None of them may move it to
/// another address, give it a key, or change how the system loads programs.
pub fn check_env(var: &EnvVar) -> Result<(), &'static str> {
    let name = var.name.as_str();
    let shape = !name.is_empty()
        && name.len() <= 64
        && name.as_bytes()[0].is_ascii_uppercase()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
    let allowed = ["CLAUDE_CODE_", "ANTHROPIC_DEFAULT_", "DISABLE_", "MAX_", "BASH_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || ["ANTHROPIC_MODEL", "ANTHROPIC_SMALL_FAST_MODEL", "API_TIMEOUT_MS"].contains(&name);
    // `CLAUDE_CODE_MAX_OUTPUT_TOKENS` is a size. `CLAUDE_CODE_OAUTH_TOKEN` is a credential.
    let secret = name.split('_').any(|word| {
        ["KEY", "APIKEY", "TOKEN", "SECRET", "PASSWORD", "AUTH", "OAUTH", "CREDENTIALS"].contains(&word)
    });
    let value = var.value.len() <= MAX_ENV_VALUE && !var.value.contains('\0');
    (shape && allowed && !secret && value)
        .then_some(())
        .ok_or("providerEnvInvalid")
}

pub fn check_port(port: u16) -> Result<(), &'static str> {
    (port >= 1024).then_some(()).ok_or("providerPortInvalid")
}

impl ProviderServer {
    /// Checks every field and answers the server as it is saved. `others` are the other saved servers,
    /// and `taken` the ports that other servers of the app use.
    pub fn validated(mut self, others: &[ProviderServer], taken: &[u16]) -> Result<Self, &'static str> {
        if !self.id.is_empty() && !is_slug(&self.id) {
            return Err("providerInvalid");
        }
        if super::templates::find(&self.template).is_none() {
            return Err("providerTemplateUnknown");
        }
        self.name = self.name.trim().to_owned();
        if self.name.is_empty() || self.name.chars().count() > MAX_NAME || self.name.chars().any(char::is_control) {
            return Err("providerNameInvalid");
        }
        if !is_slug(&self.icon) {
            return Err("providerIconInvalid");
        }
        let url = |value: Option<String>| -> Result<Option<String>, &'static str> {
            match value.as_deref().map(str::trim) {
                None | Some("") => Ok(None),
                Some(text) => check_url(text).map(Some),
            }
        };
        self.anthropic_url = url(self.anthropic_url.take())?;
        self.responses_url = url(self.responses_url.take())?;
        if self.anthropic_url.is_none() && self.responses_url.is_none() {
            return Err("providerUrlMissing");
        }
        let models = &mut self.models;
        for model in [&mut models.opus, &mut models.sonnet, &mut models.haiku, &mut models.codex] {
            *model = model.trim().to_owned();
            check_model(model)?;
        }
        for model in [&mut models.codex_review, &mut models.codex_subagent] {
            *model = model.take().map(|text| text.trim().to_owned()).filter(|text| !text.is_empty());
            if let Some(model) = model {
                check_model(model)?;
            }
        }
        check_port(self.port)?;
        let duplicate = taken.contains(&self.port)
            || others
                .iter()
                .any(|other| other.id != self.id && other.port == self.port);
        if duplicate {
            return Err("providerPortTaken");
        }
        if self.extra_headers.len() > MAX_HEADERS {
            return Err("providerHeaderInvalid");
        }
        for (at, header) in self.extra_headers.iter().enumerate() {
            check_header(header)?;
            if self.extra_headers[..at]
                .iter()
                .any(|other| other.name.eq_ignore_ascii_case(&header.name))
            {
                return Err("providerHeaderInvalid");
            }
        }
        if self.extra_env.len() > MAX_ENV {
            return Err("providerEnvInvalid");
        }
        for (at, var) in self.extra_env.iter().enumerate() {
            check_env(var)?;
            if self.extra_env[..at].iter().any(|other| other.name == var.name) {
                return Err("providerEnvInvalid");
            }
        }
        Ok(self)
    }
}

/// Keeps the saved servers that are still valid, so a hand-edited file cannot reach the gateway.
/// The port of the Pass-through proxy is not checked here: that request refuses a port in use.
pub fn sanitize(servers: &mut Vec<ProviderServer>) {
    let mut kept: Vec<ProviderServer> = Vec::new();
    for server in std::mem::take(servers) {
        let unique = !server.id.is_empty() && kept.iter().all(|other| other.id != server.id);
        if !unique || kept.len() >= MAX_SERVERS {
            continue;
        }
        if let Ok(server) = server.validated(&kept, &[]) {
            kept.push(server);
        }
    }
    *servers = kept;
}

/// The fields of a server that another device may read: what it is and whether it runs, never where
/// it sends requests, its headers, its variables, or its key.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PublicServer {
    pub id: String,
    pub name: String,
    pub template: String,
    pub icon: String,
    pub port: u16,
    pub on: bool,
    pub has_key: bool,
}

/// A server of this device as any paired device reads it: what it is, whether it runs and has a key,
/// which clients it serves, and whether the providers grant of that device covers it. Only a covered
/// server gives its model names. Never an address, a header, a variable, or a key.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SharedServer {
    pub id: String,
    pub name: String,
    pub template: String,
    pub icon: String,
    pub on: bool,
    pub has_key: bool,
    /// It answers Claude Code (the Anthropic side).
    pub anthropic: bool,
    /// It answers Codex (the Responses side).
    pub responses: bool,
    /// The grant of the asking device covers it. A device that answers without this field listed only those.
    #[serde(default = "covered")]
    pub shared: bool,
    /// `None` for a server that the grant does not cover.
    pub models: Option<Models>,
}

fn covered() -> bool {
    true
}

/// Stands for every address of a server of another device. Only whether it is there matters here:
/// a launch talks to the gateway of this Mac, which relays to the device.
const ELSEWHERE: &str = "https://device.invalid";

impl SharedServer {
    /// The server as a launch on this Mac uses it, checked like a saved one, because another device
    /// sent it. It holds no address, header, or variable of that device.
    pub fn stand_in(&self) -> Result<ProviderServer, &'static str> {
        let models = self.models.clone().filter(|_| self.shared).ok_or("providerNotShared")?;
        let server = ProviderServer {
            id: self.id.clone(),
            template: self.template.clone(),
            name: self.name.clone(),
            icon: self.icon.clone(),
            anthropic_url: self.anthropic.then(|| ELSEWHERE.to_owned()),
            responses_url: self.responses.then(|| ELSEWHERE.to_owned()),
            models,
            port: FIRST_PORT,
            quick_start: false,
            key_header: KeyHeader::Bearer,
            extra_headers: Vec::new(),
            extra_env: Vec::new(),
        };
        if !is_slug(&self.id) {
            return Err("providerInvalid");
        }
        server.validated(&[], &[])
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample() -> ProviderServer {
        ProviderServer {
            id: "p-kimi".into(),
            template: "kimi".into(),
            name: "Kimi".into(),
            icon: "kimi".into(),
            anthropic_url: Some("https://api.moonshot.ai/anthropic".into()),
            responses_url: Some("https://api.moonshot.ai/v1".into()),
            models: Models {
                opus: "kimi-k3[1m]".into(),
                sonnet: "kimi-k3[1m]".into(),
                haiku: "kimi-k3[1m]".into(),
                codex: "kimi-k3".into(),
                codex_review: None,
                codex_subagent: None,
            },
            port: 8901,
            quick_start: false,
            key_header: KeyHeader::Bearer,
            extra_headers: Vec::new(),
            extra_env: Vec::new(),
        }
    }

    #[test]
    fn a_server_of_another_device_stands_in_only_when_every_field_it_sent_is_valid() {
        let shared = SharedServer {
            id: "p-kimi".into(),
            name: "Kimi".into(),
            template: "kimi".into(),
            icon: "kimi".into(),
            on: true,
            has_key: true,
            anthropic: true,
            responses: false,
            shared: true,
            models: Some(sample().models),
        };
        let server = shared.stand_in().unwrap();
        assert_eq!((server.anthropic_url.is_some(), server.responses_url.is_some()), (true, false));
        assert!(server.extra_env.is_empty() && server.extra_headers.is_empty());
        let refused = |change: fn(&mut SharedServer)| {
            let mut bad = shared.clone();
            change(&mut bad);
            bad.stand_in().err()
        };
        assert_eq!(refused(|s| s.id = "../key".into()), Some("providerInvalid"));
        assert_eq!(refused(|s| s.id = String::new()), Some("providerInvalid"));
        assert_eq!(refused(|s| s.template = "unknown".into()), Some("providerTemplateUnknown"));
        assert_eq!(refused(|s| s.name = "a\u{7}b".into()), Some("providerNameInvalid"));
        assert_eq!(refused(|s| s.models.as_mut().unwrap().codex = "x; rm".into()), Some("providerModelInvalid"));
        assert_eq!(refused(|s| s.shared = false), Some("providerNotShared"));
        assert_eq!(refused(|s| s.models = None), Some("providerNotShared"));
        assert_eq!(refused(|s| s.anthropic = false), Some("providerUrlMissing"));
    }

    #[test]
    fn addresses_are_https_or_http_to_this_machine_only() {
        assert_eq!(check_url(" https://api.moonshot.ai/anthropic/ "), Ok("https://api.moonshot.ai/anthropic".into()));
        assert_eq!(check_url("http://127.0.0.1:11434"), Ok("http://127.0.0.1:11434".into()));
        assert_eq!(check_url("http://localhost:1234/v1"), Ok("http://localhost:1234/v1".into()));
        assert_eq!(check_url("http://[::1]:1234/v1"), Ok("http://[::1]:1234/v1".into()));
        assert_eq!(check_url("http://192.168.1.20:11434"), Err("providerUrlNotLocal"));
        assert_eq!(check_url("http://api.example.com"), Err("providerUrlNotLocal"));
        for bad in [
            "",
            "ftp://example.com",
            "https://user:pass@example.com",
            "https://user@example.com",
            "https://example.com/?key=1",
            "https://example.com/#a",
            "file:///etc/passwd",
            "https://exa mple.com",
            "javascript:alert(1)",
            "https://example.com/a\nb",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        assert!(check_url(&format!("https://example.com/{}", "a".repeat(600))).is_err());
    }

    #[test]
    fn a_saved_server_is_checked_field_by_field() {
        assert!(sample().validated(&[], &[8899]).is_ok());
        let with = |change: &dyn Fn(&mut ProviderServer)| {
            let mut server = sample();
            change(&mut server);
            server.validated(&[], &[8899])
        };
        assert_eq!(with(&|s| s.id = "Bad Id".into()).err(), Some("providerInvalid"));
        assert_eq!(with(&|s| s.template = "nope".into()).err(), Some("providerTemplateUnknown"));
        assert_eq!(with(&|s| s.name = "  ".into()).err(), Some("providerNameInvalid"));
        assert_eq!(with(&|s| s.name = "x".repeat(61)).err(), Some("providerNameInvalid"));
        assert_eq!(with(&|s| s.icon = "../x".into()).err(), Some("providerIconInvalid"));
        assert_eq!(
            with(&|s| {
                s.anthropic_url = None;
                s.responses_url = Some(" ".into());
            })
            .err(),
            Some("providerUrlMissing")
        );
        assert_eq!(with(&|s| s.anthropic_url = Some("http://10.0.0.2".into())).err(), Some("providerUrlNotLocal"));
        assert_eq!(with(&|s| s.models.codex = "a\"b".into()).err(), Some("providerModelInvalid"));
        assert_eq!(with(&|s| s.models.codex_review = Some("x y".into())).err(), Some("providerModelInvalid"));
        assert_eq!(with(&|s| s.port = 80).err(), Some("providerPortInvalid"));
        assert_eq!(with(&|s| s.port = 8899).err(), Some("providerPortTaken"));
        let header = |name: &str, value: &str| Header { name: name.into(), value: value.into() };
        assert_eq!(with(&|s| s.extra_headers = vec![Header { name: "Authorization".into(), value: "x".into() }]).err(), Some("providerHeaderInvalid"));
        assert_eq!(with(&|s| s.extra_headers = vec![Header { name: "X-A".into(), value: "a\r\nb".into() }]).err(), Some("providerHeaderInvalid"));
        assert!(check_header(&header("X-Workspace", "ws-1")).is_ok());
        assert!(check_header(&header("Host", "x")).is_err());
        assert!(check_header(&header("X Y", "x")).is_err());
        let env = |name: &str| EnvVar { name: name.into(), value: "1".into() };
        assert!(check_env(&env("CLAUDE_CODE_MAX_OUTPUT_TOKENS")).is_ok());
        assert!(check_env(&env("CLAUDE_CODE_AUTO_COMPACT_WINDOW")).is_ok());
        assert!(check_env(&env("API_TIMEOUT_MS")).is_ok());
        for refused in ["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "PATH", "DYLD_INSERT_LIBRARIES",
            "HTTPS_PROXY", "NODE_OPTIONS", "claude_code_x", "CLAUDE_CODE_OAUTH_TOKEN", ""] {
            assert!(check_env(&env(refused)).is_err(), "{refused}");
        }
        assert_eq!(with(&|s| s.extra_env = vec![env("NODE_OPTIONS")]).err(), Some("providerEnvInvalid"));
        assert_eq!(with(&|s| s.extra_env = vec![env("API_TIMEOUT_MS"), env("API_TIMEOUT_MS")]).err(), Some("providerEnvInvalid"));
        assert_eq!(with(&|s| s.extra_env = (0..17).map(|n| env(&format!("CLAUDE_CODE_X{n}"))).collect()).err(), Some("providerEnvInvalid"));
        let trimmed = with(&|s| {
            s.name = "  Kimi  ".into();
            s.models.codex_review = Some(" ".into());
        })
        .unwrap();
        assert_eq!((trimmed.name.as_str(), trimmed.models.codex_review), ("Kimi", None));
    }

    #[test]
    fn two_servers_never_share_a_port_and_a_hand_edited_list_keeps_only_valid_servers() {
        let first = sample();
        let mut second = sample();
        second.id = "p-two".into();
        assert_eq!(second.clone().validated(&[first.clone()], &[]).err(), Some("providerPortTaken"));
        // The server itself does not count as a duplicate of its saved copy.
        assert!(first.clone().validated(&[first.clone()], &[]).is_ok());
        second.port = 8902;
        let mut broken = sample();
        broken.id = "p-bad".into();
        broken.port = 8903;
        broken.anthropic_url = Some("http://evil.example".into());
        let mut list = vec![first.clone(), first.clone(), second.clone(), broken];
        sanitize(&mut list);
        assert_eq!(list.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["p-kimi", "p-two"]);
    }
}
