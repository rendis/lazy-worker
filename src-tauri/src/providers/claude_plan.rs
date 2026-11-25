//! The Claude sign-in of this Mac, which it may share with the devices it controls as their hub.
//!
//! The person pastes the long-lived token that `claude setup-token` prints. It goes to the Keychain
//! like a provider key, under its own account, and no request answers it. A device that the hub shares
//! it with reaches it only through a standby channel of the hub (`serve:claudeplan`). The hub serves
//! each request by the rules of every gateway (`gateway::serve_device`): the Anthropic paths only,
//! the caller's credentials out, `Authorization: Bearer <the sign-in of this Mac>` in, and
//! `anthropic-version` and `anthropic-beta` unchanged, so Claude Code's `oauth` beta goes with it.
//! The answer streams back, and the log holds no content.
//!
//! Claude Code on the device runs with `CLAUDE_CODE_OAUTH_TOKEN` set to a token of its own launch,
//! which it sends as `Authorization: Bearer` without checking it first (seen with Claude Code 2.1.302
//! and 2.1.332). The device never has the sign-in of the hub.

use super::{gateway::Config, keys::Secret, settings::KeyHeader, upstream};

/// The Keychain account of the sign-in. A provider server id is `p-<hex>`, so none is this.
pub const ID: &str = "claude-plan";
pub const UPSTREAM: &str = "https://api.anthropic.com";
/// The beta that makes the Anthropic API take a sign-in token. Claude Code sends it with its own betas.
pub const OAUTH_BETA: &str = "oauth-2025-04-20";
/// Headers that Claude Code sends with a sign-in besides the forwarded ones. They name the client and
/// its session, never the person.
pub const FORWARDED: [&str; 2] = ["x-app", "x-claude-code-session-id"];

/// What the gateway sends a request of a device with.
pub fn config(token: Option<Secret>) -> Config {
    Config {
        server: ID.to_owned(),
        anthropic_url: Some(UPSTREAM.to_owned()),
        responses_url: None,
        key_header: KeyHeader::Bearer,
        // Claude Code sends its own `anthropic-beta`, `oauth` among them. One more would repeat it.
        headers: Vec::new(),
        key: token,
        extra_forwarded: &FORWARDED,
    }
}

/// A sign-in token as the person pasted it. An API key is not one: it goes in a provider server.
pub fn check_token(token: &str) -> Result<(), &'static str> {
    super::check_key(token).map_err(|_| "claudePlanTokenInvalid")?;
    if token.trim().starts_with("sk-ant-api") {
        return Err("claudePlanIsApiKey");
    }
    Ok(())
}

/// Asks the Anthropic API for its models with the token: `GET /v1/models`, which costs nothing and
/// takes a sign-in token with the `oauth` beta.
pub fn probe() -> upstream::Probe<'static> {
    static HEADERS: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    let headers = HEADERS.get_or_init(|| vec![("anthropic-beta".to_owned(), OAUTH_BETA.to_owned())]);
    upstream::Probe { anthropic_url: Some(UPSTREAM), responses_url: None, key_header: KeyHeader::Bearer, headers }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_token_is_checked_and_an_api_key_is_refused() {
        assert!(check_token(" sk-ant-oat01-abc_DEF-123 ").is_ok());
        assert_eq!(check_token("sk-ant-api03-abc"), Err("claudePlanIsApiKey"));
        for bad in ["", "sk ant", "sk\r\nX: 1"] {
            assert_eq!(check_token(bad), Err("claudePlanTokenInvalid"), "{bad:?}");
        }
        let config = config(None);
        assert_eq!((config.anthropic_url.as_deref(), config.responses_url.as_deref()), (Some(UPSTREAM), None));
        assert!(config.headers.is_empty(), "Claude Code sends its own betas");
    }
}
