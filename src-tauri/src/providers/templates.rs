//! The providers the app knows, as data. The webview builds a new provider server from one of them.
//!
//! Addresses and model ids come from each provider's own guide for Claude Code and Codex, read on
//! 2026-11-24. A model id ending in `[1m]` tells Claude Code that the model has a 1M-token window.
//! `{workspace}` in an address stands for the workspace id that the user types.

use super::settings::KeyHeader;
use serde::Serialize;

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct TemplateModels {
    pub opus: &'static str,
    pub sonnet: &'static str,
    pub haiku: &'static str,
    pub codex: &'static str,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    pub icon: &'static str,
    pub anthropic_url: Option<&'static str>,
    pub responses_url: Option<&'static str>,
    pub models: TemplateModels,
    /// The models the form offers when the provider gives no list.
    pub model_list: &'static [&'static str],
    /// False for a provider on this machine that takes no key.
    pub needs_key: bool,
    /// True when the addresses hold `{workspace}`.
    pub workspace: bool,
    pub key_header: KeyHeader,
    /// Variables its guide recommends for Claude Code.
    pub extra_env: &'static [(&'static str, &'static str)],
    /// The chip that groups the templates of one provider, such as several plans. The form offers the plans.
    pub family: Option<&'static str>,
    /// The name of this template within its family.
    pub plan: Option<&'static str>,
}

const NO_MODELS: TemplateModels = TemplateModels { opus: "", sonnet: "", haiku: "", codex: "" };

pub const TEMPLATES: &[Template] = &[
    Template {
        id: "kimi",
        name: "Kimi",
        icon: "kimi",
        anthropic_url: Some("https://api.moonshot.ai/anthropic"),
        responses_url: Some("https://api.moonshot.ai/v1"),
        models: TemplateModels { opus: "kimi-k3[1m]", sonnet: "kimi-k3[1m]", haiku: "kimi-k3[1m]", codex: "kimi-k3" },
        model_list: &["kimi-k3"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: None,
        plan: None,
    },
    Template {
        id: "glm",
        name: "GLM",
        icon: "bot",
        anthropic_url: Some("https://api.z.ai/api/anthropic"),
        responses_url: Some("https://api.z.ai/api/v1"),
        models: TemplateModels {
            opus: "glm-5.4[1m]",
            sonnet: "glm-5.4[1m]",
            haiku: "glm-5.3-flash[1m]",
            codex: "glm-5.4",
        },
        model_list: &["glm-5.4", "glm-5.3-flash"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: None,
        plan: None,
    },
    Template {
        id: "deepseek",
        name: "DeepSeek",
        icon: "deepseek",
        anthropic_url: Some("https://api.deepseek.com/anthropic"),
        responses_url: Some("https://api.deepseek.com"),
        models: TemplateModels {
            opus: "deepseek-v4-pro",
            sonnet: "deepseek-v4-pro",
            haiku: "deepseek-flash",
            codex: "deepseek-v4-pro",
        },
        model_list: &["deepseek-v4-pro", "deepseek-flash"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: None,
        plan: None,
    },
    Template {
        id: "qwen-token-plan",
        name: "Qwen (Token Plan)",
        icon: "qwen",
        anthropic_url: Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/apps/anthropic"),
        responses_url: Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1"),
        models: TemplateModels {
            opus: "qwen4-max-preview",
            sonnet: "qwen3.8-flash",
            haiku: "qwen3.6-flash",
            codex: "auto",
        },
        model_list: &["auto", "qwen4-max-preview", "qwen4-max", "qwen3.8-flash", "qwen3.6-flash"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "983616"), ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "64000")],
        family: Some("Qwen"),
        plan: Some("Token Plan"),
    },
    Template {
        id: "qwen-pay-as-you-go",
        name: "Qwen (Pay-as-you-go)",
        icon: "qwen",
        anthropic_url: Some("https://{workspace}.ap-southeast-1.maas.aliyuncs.com/apps/anthropic"),
        responses_url: Some("https://{workspace}.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1"),
        models: TemplateModels {
            opus: "qwen3.7-max",
            sonnet: "qwen3.7-max",
            haiku: "qwen3.6-flash",
            codex: "qwen3.7-max",
        },
        model_list: &["qwen3.7-max", "qwen3.6-flash"],
        needs_key: true,
        workspace: true,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: Some("Qwen"),
        plan: Some("Pay-as-you-go"),
    },
    // The Coding Plan speaks only Chat Completions to Codex, which Codex no longer supports.
    Template {
        id: "qwen-coding-plan",
        name: "Qwen (Coding Plan)",
        icon: "qwen",
        anthropic_url: Some("https://coding-intl.dashscope.aliyuncs.com/apps/anthropic"),
        responses_url: None,
        models: TemplateModels { opus: "qwen3.7-plus", sonnet: "qwen3.7-plus", haiku: "qwen3.7-plus", codex: "" },
        model_list: &["qwen3.7-plus"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: Some("Qwen"),
        plan: Some("Coding Plan"),
    },
    Template {
        id: "minimax",
        name: "MiniMax",
        icon: "minimax",
        anthropic_url: Some("https://api.minimax.io/anthropic"),
        responses_url: Some("https://api.minimax.io/v1"),
        models: TemplateModels {
            opus: "MiniMax-M3.1-Flash[1m]",
            sonnet: "MiniMax-M3.1-Flash[1m]",
            haiku: "MiniMax-M3.1-Flash[1m]",
            codex: "MiniMax-M3.1-Flash",
        },
        model_list: &["MiniMax-M3.1-Flash", "MiniMax-M3"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "524288")],
        family: None,
        plan: None,
    },
    Template {
        id: "openrouter",
        name: "OpenRouter",
        icon: "openrouter",
        anthropic_url: Some("https://openrouter.ai/api"),
        responses_url: Some("https://openrouter.ai/api/v1"),
        models: TemplateModels {
            opus: "~anthropic/claude-opus-latest[1m]",
            sonnet: "~anthropic/claude-sonnet-latest[1m]",
            haiku: "~anthropic/claude-haiku-latest",
            codex: "",
        },
        model_list: &[],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: None,
        plan: None,
    },
    Template {
        id: "ollama",
        name: "Ollama",
        icon: "ollama",
        anthropic_url: Some("http://127.0.0.1:11434"),
        responses_url: Some("http://127.0.0.1:11434/v1"),
        models: TemplateModels { opus: "", sonnet: "", haiku: "", codex: "gpt-oss:120b" },
        model_list: &[],
        needs_key: false,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: None,
        plan: None,
    },
    Template {
        id: "lmstudio",
        name: "LM Studio",
        icon: "lmstudio",
        anthropic_url: Some("http://127.0.0.1:1234"),
        responses_url: Some("http://127.0.0.1:1234/v1"),
        models: NO_MODELS,
        model_list: &[],
        needs_key: false,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: None,
        plan: None,
    },
    // For Claude Code only, as the gateway's Codex address is a separate product.
    Template {
        id: "vercel",
        name: "Vercel AI Gateway",
        icon: "bot",
        anthropic_url: Some("https://ai-gateway.vercel.sh/claude-code"),
        responses_url: None,
        models: NO_MODELS,
        model_list: &[],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1")],
        family: None,
        plan: None,
    },
    Template {
        id: "other",
        name: "Other",
        icon: "server",
        anthropic_url: None,
        responses_url: None,
        models: NO_MODELS,
        model_list: &[],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        family: None,
        plan: None,
    },
];

pub fn find(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|template| template.id == id)
}

#[cfg(test)]
mod tests {
    use super::super::settings::{check_env, check_model, check_url, EnvVar, Models, ProviderServer};
    use super::*;

    #[test]
    fn every_template_builds_a_server_that_passes_the_checks() {
        for (at, template) in TEMPLATES.iter().enumerate() {
            assert!(TEMPLATES[..at].iter().all(|other| other.id != template.id), "{}", template.id);
            let fill = |url: Option<&str>| url.map(|url| url.replace("{workspace}", "ws-1a2b3c"));
            for url in [template.anthropic_url, template.responses_url].into_iter().flatten() {
                assert_eq!(url.contains("{workspace}"), template.workspace, "{}", template.id);
                check_url(&url.replace("{workspace}", "ws-1a2b3c")).unwrap();
                // A key goes in clear text only to this machine.
                assert!(url.starts_with("https://") || url.starts_with("http://127.0.0.1:"), "{url}");
                assert!(!template.needs_key || url.starts_with("https://"), "{url}");
            }
            for model in [template.models.opus, template.models.sonnet, template.models.haiku, template.models.codex]
                .iter()
                .chain(template.model_list)
            {
                check_model(model).unwrap();
            }
            assert!(template.responses_url.is_some() || template.models.codex.is_empty(), "{}", template.id);
            for (name, value) in template.extra_env {
                check_env(&EnvVar { name: (*name).into(), value: (*value).into() }).unwrap();
            }
            if template.id == "other" {
                continue;
            }
            let server = ProviderServer {
                id: String::new(),
                template: template.id.into(),
                name: template.name.into(),
                icon: template.icon.into(),
                anthropic_url: fill(template.anthropic_url),
                responses_url: fill(template.responses_url),
                models: Models {
                    opus: template.models.opus.into(),
                    sonnet: template.models.sonnet.into(),
                    haiku: template.models.haiku.into(),
                    codex: template.models.codex.into(),
                    codex_review: None,
                    codex_subagent: None,
                },
                port: 8900,
                quick_start: false,
                key_header: template.key_header,
                extra_headers: Vec::new(),
                extra_env: template
                    .extra_env
                    .iter()
                    .map(|(name, value)| EnvVar { name: (*name).into(), value: (*value).into() })
                    .collect(),
            };
            server.validated(&[], &[]).unwrap();
        }
    }

    #[test]
    fn a_family_is_one_run_of_named_plans() {
        let mut seen: Vec<&str> = Vec::new();
        for (at, template) in TEMPLATES.iter().enumerate() {
            assert_eq!(template.family.is_some(), template.plan.is_some(), "{}", template.id);
            let (Some(family), Some(plan)) = (template.family, template.plan) else { continue };
            for text in [family, plan] {
                assert!(!text.is_empty() && text.len() <= 24 && text.trim() == text, "{}", template.id);
            }
            // The chip opens the first plan, so the plans of a family sit together, each with its own name.
            let previous = at.checked_sub(1).and_then(|before| TEMPLATES[before].family);
            if previous != Some(family) {
                assert!(!seen.contains(&family), "{family} is split");
                seen.push(family);
            }
            assert!(
                TEMPLATES.iter().filter(|other| other.family == Some(family) && other.plan == Some(plan)).count() == 1,
                "{}",
                template.id
            );
            assert!(template.id != "other");
        }
        assert_eq!(TEMPLATES.iter().filter(|template| template.family == Some("Qwen")).count(), 3);
    }

    #[test]
    fn claude_code_only_templates_have_no_codex_address() {
        for id in ["vercel", "qwen-coding-plan"] {
            assert!(find(id).unwrap().responses_url.is_none());
        }
        assert!(find("ollama").is_some_and(|template| !template.needs_key));
        assert!(find("lmstudio").is_some_and(|template| !template.needs_key));
        assert!(find("missing").is_none());
    }
}
