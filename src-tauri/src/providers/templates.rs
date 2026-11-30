//! The providers the app knows, as data. The webview builds a new provider server from one of them.
//!
//! Addresses, model ids, and Claude Code variables come from each provider's own guide for Claude Code
//! and Codex. Each template names its pages and the date they were read. A model id ending in `[1m]`
//! tells Claude Code that the model has a 1M-token window; Claude Code strips it before the request.
//! `{workspace}` in an address stands for the workspace id that the user types.
//!
//! The gateway joins `/v1/messages` to the Anthropic address and `/responses` to the Responses address,
//! so each address is the base the guide gives to Claude Code or Codex. Codex accepts only
//! `wire_api = "responses"`, so a provider without a Responses API is for Claude Code only.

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

/// A Codex setting that a provider's guide gives, sent as `-c key=value`. Each variant is one key of
/// https://learn.chatgpt.com/docs/config-file/config-reference (read 2026-11-25), so no free text, and no
/// secret, can reach Codex's arguments this way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodexOption {
    /// `model_reasoning_effort`, a string such as `high` or `max`.
    ReasoningEffort(&'static str),
    /// `model_context_window`, a number of tokens.
    ContextWindow(u32),
}

/// The values of `model_reasoning_effort` that the config reference names.
pub const REASONING_EFFORTS: [&str; 6] = ["low", "medium", "high", "xhigh", "max", "ultra"];

impl CodexOption {
    /// The key and its value as TOML.
    pub fn pair(self) -> (&'static str, String) {
        match self {
            Self::ReasoningEffort(effort) => ("model_reasoning_effort", format!("\"{effort}\"")),
            Self::ContextWindow(tokens) => ("model_context_window", tokens.to_string()),
        }
    }

    pub fn is_valid(self) -> bool {
        match self {
            Self::ReasoningEffort(effort) => REASONING_EFFORTS.contains(&effort),
            Self::ContextWindow(tokens) => tokens > 0,
        }
    }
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
    /// Codex settings its guide recommends. The launch adds them; the webview never sees or sends them.
    #[serde(skip)]
    pub codex_options: &'static [CodexOption],
    /// The chip that groups the templates of one provider, such as several plans. The form offers the plans.
    pub family: Option<&'static str>,
    /// The name of this template within its family.
    pub plan: Option<&'static str>,
}

const NO_MODELS: TemplateModels = TemplateModels { opus: "", sonnet: "", haiku: "", codex: "" };

pub const TEMPLATES: &[Template] = &[
    // https://aistudio.google.com/docs/openai (read 2026-11-29): Gemini's OpenAI-compatible endpoint serves
    // Chat Completions, embeddings, images and batches, and lists models at `GET /models`. The page names no
    // Responses API, and Gemini has no Anthropic Messages side. So neither Claude Code nor Codex (which takes
    // `wire_api = "responses"` only) can use this server through Proxy; Meetings can (it calls Chat Completions).
    // The address sits in `responses_url` because the gateway and Test take `/models` from there. Models from
    // https://aistudio.google.com/docs/models (read 2026-11-29); no Pro model is stable on that page.
    Template {
        id: "gemini",
        name: "Gemini",
        icon: "googlegemini",
        anthropic_url: None,
        responses_url: Some("https://generativelanguage.googleapis.com/v1beta/openai"),
        models: NO_MODELS,
        model_list: &["gemini-3.8-flash", "gemini-3.6-flash", "gemini-3.5-flash-lite", "gemini-3.1-pro-preview"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        codex_options: &[],
        family: None,
        plan: None,
    },
    // https://platform.claude.com/docs/en/api/overview and https://platform.claude.com/docs/en/models/overview
    // (read 2026-11-29): the Messages API at https://api.anthropic.com takes the key in `x-api-key` (the
    // documented fallback of `Authorization`), and has no Responses API, so it is for Claude Code only.
    Template {
        id: "anthropic",
        name: "Anthropic",
        icon: "claude",
        anthropic_url: Some("https://api.anthropic.com"),
        responses_url: None,
        models: TemplateModels { opus: "claude-opus-5-5", sonnet: "claude-sonnet-5-5", haiku: "claude-haiku-5-5", codex: "" },
        model_list: &["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::XApiKey,
        extra_env: &[],
        codex_options: &[],
        family: None,
        plan: None,
    },
    // https://developers.openai.com/api/docs/models (read 2026-11-29): the API at https://api.openai.com/v1 serves
    // Responses, so Codex works; it has no Anthropic side. `gpt-6.2-sol` is the page's everyday model.
    Template {
        id: "openai",
        name: "OpenAI",
        icon: "openai",
        anthropic_url: None,
        responses_url: Some("https://api.openai.com/v1"),
        models: TemplateModels { opus: "", sonnet: "", haiku: "", codex: "gpt-6.2-sol" },
        model_list: &["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6-luna"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[],
        codex_options: &[],
        family: None,
        plan: None,
    },
    // https://platform.kimi.ai/docs/guide/claude-code-kimi.md and
    // https://platform.kimi.ai/docs/guide/codex-kimi.md, read 2026-11-25. Claude Code gets kimi-k3 and
    // Codex gets kimi-k3.1-pro, as each guide says. The guides also set `ANTHROPIC_MODEL` to kimi-k3[1m]
    // and Codex's `model_context_window = 1048576`, which the launch sends. An older guide on
    // platform.kimi.com gives https://api.moonshot.cn/anthropic for mainland China.
    Template {
        id: "kimi",
        name: "Kimi",
        icon: "kimi",
        anthropic_url: Some("https://api.moonshot.ai/anthropic"),
        responses_url: Some("https://api.moonshot.ai/v1"),
        models: TemplateModels {
            opus: "kimi-k3[1m]",
            sonnet: "kimi-k3[1m]",
            haiku: "kimi-k3[1m]",
            codex: "kimi-k3.1-pro",
        },
        model_list: &["kimi-k3", "kimi-k3.1-pro", "kimi-k3.1-pro-highspeed"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[
            ("ANTHROPIC_DEFAULT_FABLE_MODEL", "kimi-k3[1m]"),
            ("CLAUDE_CODE_SUBAGENT_MODEL", "kimi-k3[1m]"),
            ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"),
            ("CLAUDE_CODE_EFFORT_LEVEL", "max"),
        ],
        codex_options: &[CodexOption::ContextWindow(1_048_576)],
        family: None,
        plan: None,
    },
    // https://docs.z.ai/devpack/tool/claude, https://docs.z.ai/devpack/quick-start.md and
    // https://docs.z.ai/devpack/tool/codex.md, read 2026-11-25. The addresses take a GLM Coding Plan key,
    // of an Individual or a Team plan; a key of the standard model API is not interchangeable. The Codex
    // guide also sets `model_reasoning_effort = "max"`, which the launch sends. Mainland China:
    // https://open.bigmodel.cn/api/anthropic
    // (https://docs.bigmodel.cn/cn/coding-plan/tool/claude), whose guide also sets the fable model and a
    // 512000 compact window.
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
        extra_env: &[
            ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"),
            ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "1000000"),
            ("API_TIMEOUT_MS", "3000000"),
            ("DISABLE_TELEMETRY", "1"),
            ("CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT", "0"),
        ],
        codex_options: &[CodexOption::ReasoningEffort("max")],
        family: None,
        plan: None,
    },
    // https://api-docs.deepseek.com/quick_start/agent_integrations/claude_code/,
    // https://api-docs.deepseek.com/quick_start/agent_integrations/codex/ and
    // https://api-docs.deepseek.com/guides/responses_api, read 2026-11-25. The Claude Code guide puts
    // deepseek-flash on every alias; the Anthropic API guide maps claude-opus names to deepseek-v4-pro,
    // which stays in the list. The Codex guide gives `https://api.deepseek.com/` with a trailing slash and
    // `model_reasoning_effort = "high"`, which the launch sends. The Responses API is stateless: no `store`,
    // no `previous_response_id`.
    Template {
        id: "deepseek",
        name: "DeepSeek",
        icon: "deepseek",
        anthropic_url: Some("https://api.deepseek.com/anthropic"),
        responses_url: Some("https://api.deepseek.com"),
        models: TemplateModels {
            opus: "deepseek-flash[1m]",
            sonnet: "deepseek-flash[1m]",
            haiku: "deepseek-flash",
            codex: "deepseek-flash",
        },
        model_list: &["deepseek-flash", "deepseek-v4-pro"],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[
            ("CLAUDE_CODE_SUBAGENT_MODEL", "deepseek-flash"),
            ("CLAUDE_CODE_EFFORT_LEVEL", "max"),
            ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "786432"),
        ],
        codex_options: &[CodexOption::ReasoningEffort("high")],
        family: None,
        plan: None,
    },
    // https://www.alibabacloud.com/help/en/model-studio/claude-code and
    // https://www.alibabacloud.com/help/en/model-studio/codex, both updated and read 2026-11-25, Singapore.
    // The guide's main model is `auto` through `ANTHROPIC_MODEL`. It asks for
    // `CLAUDE_CODE_MAX_OUTPUT_TOKENS=131072` only when long answers are cut. The list is the Codex catalog
    // of the Personal Token Plan.
    Template {
        id: "qwen-token-plan",
        name: "Qwen (Token Plan)",
        icon: "qwen",
        anthropic_url: Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/apps/anthropic"),
        responses_url: Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1"),
        models: TemplateModels {
            opus: "qwen4-max",
            sonnet: "qwen3.8-flash",
            haiku: "qwen3.6-flash",
            codex: "auto",
        },
        model_list: &[
            "auto",
            "qwen4-max",
            "qwen3.8-max",
            "qwen3.8-flash",
            "qwen3.7-max",
            "qwen3.7-plus",
            "qwen3.6-flash",
            "glm-5.3",
            "glm-5.2",
            "deepseek-v4.1-flash",
            "deepseek-v4.1-flash-1017",
            "deepseek-v4-pro",
            "deepseek-v4-pro-0813",
            "deepseek-v4-flash-0731",
        ],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[("CLAUDE_CODE_SUBAGENT_MODEL", "auto"), ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "983616")],
        codex_options: &[],
        family: Some("Qwen"),
        plan: Some("Token Plan"),
    },
    // The same pages, read 2026-11-25. The workspace id is the first label of the host. The guide's FAQ
    // also names https://dashscope-intl.aliyuncs.com/apps/anthropic, with no workspace, and does not say
    // when it applies. The list is the Codex catalog of Pay-as-you-go, with the haiku model.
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
        model_list: &["qwen3.8-max", "qwen3.7-max", "qwen3.6-flash", "deepseek-v4-pro", "glm-5.2"],
        needs_key: true,
        workspace: true,
        key_header: KeyHeader::Bearer,
        extra_env: &[("CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-max")],
        codex_options: &[],
        family: Some("Qwen"),
        plan: Some("Pay-as-you-go"),
    },
    // The same pages, read 2026-11-25. The Coding Plan speaks only Chat Completions to Codex, which needs
    // Codex 0.93.0 or earlier, so it is for Claude Code only.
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
        extra_env: &[("CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-plus")],
        codex_options: &[],
        family: Some("Qwen"),
        plan: Some("Coding Plan"),
    },
    // https://platform.minimax.io/docs/m-plan/claude-code.md, https://platform.minimax.io/docs/m-plan/codex.md,
    // https://platform.minimax.io/docs/api-reference/responses-create.md and
    // https://platform.minimax.io/docs/faq/models.md, read 2026-11-25. The guides use an M Plan key. The
    // Codex guide also sets `model_context_window = 524288`, which the launch sends. The Responses API
    // ignores `store` and `previous_response_id`. Mainland China: https://api.minimaxi.com/anthropic.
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
        extra_env: &[("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "524288"), ("CLAUDE_CODE_EFFORT_LEVEL", "max")],
        codex_options: &[CodexOption::ContextWindow(524_288)],
        family: None,
        plan: None,
    },
    // https://openrouter.ai/docs/guides/guides/claude-code-integration,
    // https://openrouter.ai/docs/guides/guides/codex-cli and
    // https://openrouter.ai/docs/api/reference/responses/overview, read 2026-11-25. The Responses API is
    // stateless and refuses `store: true` and a `previous_response_id`. Model discovery is optional in the
    // guide and left out, because OpenRouter lists hundreds of models.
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
            codex: "~openai/gpt-sol-latest",
        },
        model_list: &[],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[
            ("ANTHROPIC_DEFAULT_FABLE_MODEL", "~anthropic/claude-fable-latest[1m]"),
            ("CLAUDE_CODE_SUBAGENT_MODEL", "~anthropic/claude-opus-latest[1m]"),
        ],
        codex_options: &[],
        family: None,
        plan: None,
    },
    // https://docs.ollama.com/integrations/claude-code and https://docs.ollama.com/integrations/codex,
    // read 2026-11-25. The guides write localhost; the local models come from Test. Ollama's cloud,
    // https://ollama.com with an Ollama key, is the alternative for Claude Code.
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
        codex_options: &[],
        family: None,
        plan: None,
    },
    // https://lmstudio.ai/docs/integrations/claude-code, https://lmstudio.ai/docs/integrations/codex and
    // https://lmstudio.ai/docs/developer/openai-compat/responses, read 2026-11-25. A key is needed only when
    // "Require Authentication" is on, and LM Studio then takes it in either header.
    Template {
        id: "lmstudio",
        name: "LM Studio",
        icon: "lmstudio",
        anthropic_url: Some("http://127.0.0.1:1234"),
        responses_url: Some("http://127.0.0.1:1234/v1"),
        models: TemplateModels { opus: "", sonnet: "", haiku: "", codex: "openai/gpt-oss-20b" },
        model_list: &[],
        needs_key: false,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[("CLAUDE_CODE_ATTRIBUTION_HEADER", "0")],
        codex_options: &[],
        family: None,
        plan: None,
    },
    // https://vercel.com/docs/ai-gateway/coding-agents/claude-code and
    // https://vercel.com/docs/ai-gateway/coding-agents/codex, both updated 2026-09-13 and read 2026-11-25.
    // One AI Gateway key serves both compatibility addresses. The Codex address lists its models in Codex's
    // own shape, keyed by `slug`.
    Template {
        id: "vercel",
        name: "Vercel AI Gateway",
        icon: "bot",
        anthropic_url: Some("https://ai-gateway.vercel.sh/claude-code"),
        responses_url: Some("https://ai-gateway.vercel.sh/codex/v1"),
        models: TemplateModels { opus: "", sonnet: "", haiku: "", codex: "openai/gpt-6-astra" },
        model_list: &[],
        needs_key: true,
        workspace: false,
        key_header: KeyHeader::Bearer,
        extra_env: &[("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1")],
        codex_options: &[],
        family: None,
        plan: None,
    },
    // https://code.claude.com/docs/en/llm-gateway-connect, read 2026-11-25: when a provider does not say
    // which header it reads, use `ANTHROPIC_AUTH_TOKEN`, which is `Authorization: Bearer`.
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
        codex_options: &[],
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
            assert!(template.responses_url.is_some() || template.codex_options.is_empty(), "{}", template.id);
            for option in template.codex_options {
                assert!(option.is_valid(), "{}: {option:?}", template.id);
            }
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
    fn codex_options_are_known_keys_with_checked_values() {
        assert_eq!(CodexOption::ReasoningEffort("max").pair(), ("model_reasoning_effort", "\"max\"".to_owned()));
        assert_eq!(CodexOption::ContextWindow(524_288).pair(), ("model_context_window", "524288".to_owned()));
        assert!(!CodexOption::ReasoningEffort("max\" -c x=\"y").is_valid());
        assert!(!CodexOption::ReasoningEffort("").is_valid());
        assert!(!CodexOption::ContextWindow(0).is_valid());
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
        let only: Vec<&str> =
            TEMPLATES.iter().filter(|template| template.anthropic_url.is_some() && template.responses_url.is_none()).map(|template| template.id).collect();
        assert_eq!(only, ["anthropic", "qwen-coding-plan"]);
        assert!(find("ollama").is_some_and(|template| !template.needs_key));
        assert!(find("lmstudio").is_some_and(|template| !template.needs_key));
        assert!(find("missing").is_none());
    }

    /// The addresses, models, and variables of each provider's guide, as the comment above its template
    /// cites them. A change here is a change to what a guide says, so check the guide first.
    #[test]
    fn each_template_keeps_the_values_of_its_guide() {
        type Pin = (&'static str, Option<&'static str>, Option<&'static str>, [&'static str; 4], &'static [(&'static str, &'static str)]);
        let pins: [Pin; 15] = [
            ("gemini", None, Some("https://generativelanguage.googleapis.com/v1beta/openai"), ["", "", "", ""], &[]),
            ("anthropic", Some("https://api.anthropic.com"), None, ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", ""], &[]),
            ("openai", None, Some("https://api.openai.com/v1"), ["", "", "", "gpt-6.2-sol"], &[]),
            (
                "kimi",
                Some("https://api.moonshot.ai/anthropic"),
                Some("https://api.moonshot.ai/v1"),
                ["kimi-k3[1m]", "kimi-k3[1m]", "kimi-k3[1m]", "kimi-k3.1-pro"],
                &[
                    ("ANTHROPIC_DEFAULT_FABLE_MODEL", "kimi-k3[1m]"),
                    ("CLAUDE_CODE_SUBAGENT_MODEL", "kimi-k3[1m]"),
                    ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"),
                    ("CLAUDE_CODE_EFFORT_LEVEL", "max"),
                ],
            ),
            (
                "glm",
                Some("https://api.z.ai/api/anthropic"),
                Some("https://api.z.ai/api/v1"),
                ["glm-5.4[1m]", "glm-5.4[1m]", "glm-5.3-flash[1m]", "glm-5.4"],
                &[
                    ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "1000000"),
                    ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "1000000"),
                    ("API_TIMEOUT_MS", "3000000"),
                    ("DISABLE_TELEMETRY", "1"),
                    ("CLAUDE_CODE_SIMPLE_SYSTEM_PROMPT", "0"),
                ],
            ),
            (
                "deepseek",
                Some("https://api.deepseek.com/anthropic"),
                Some("https://api.deepseek.com"),
                ["deepseek-flash[1m]", "deepseek-flash[1m]", "deepseek-flash", "deepseek-flash"],
                &[
                    ("CLAUDE_CODE_SUBAGENT_MODEL", "deepseek-flash"),
                    ("CLAUDE_CODE_EFFORT_LEVEL", "max"),
                    ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "786432"),
                ],
            ),
            (
                "qwen-token-plan",
                Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/apps/anthropic"),
                Some("https://token-plan.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1"),
                ["qwen4-max", "qwen3.8-flash", "qwen3.6-flash", "auto"],
                &[("CLAUDE_CODE_SUBAGENT_MODEL", "auto"), ("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "983616")],
            ),
            (
                "qwen-pay-as-you-go",
                Some("https://{workspace}.ap-southeast-1.maas.aliyuncs.com/apps/anthropic"),
                Some("https://{workspace}.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1"),
                ["qwen3.7-max", "qwen3.7-max", "qwen3.6-flash", "qwen3.7-max"],
                &[("CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-max")],
            ),
            (
                "qwen-coding-plan",
                Some("https://coding-intl.dashscope.aliyuncs.com/apps/anthropic"),
                None,
                ["qwen3.7-plus", "qwen3.7-plus", "qwen3.7-plus", ""],
                &[("CLAUDE_CODE_SUBAGENT_MODEL", "qwen3.7-plus")],
            ),
            (
                "minimax",
                Some("https://api.minimax.io/anthropic"),
                Some("https://api.minimax.io/v1"),
                ["MiniMax-M3.1-Flash[1m]", "MiniMax-M3.1-Flash[1m]", "MiniMax-M3.1-Flash[1m]", "MiniMax-M3.1-Flash"],
                &[("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "524288"), ("CLAUDE_CODE_EFFORT_LEVEL", "max")],
            ),
            (
                "openrouter",
                Some("https://openrouter.ai/api"),
                Some("https://openrouter.ai/api/v1"),
                [
                    "~anthropic/claude-opus-latest[1m]",
                    "~anthropic/claude-sonnet-latest[1m]",
                    "~anthropic/claude-haiku-latest",
                    "~openai/gpt-sol-latest",
                ],
                &[
                    ("ANTHROPIC_DEFAULT_FABLE_MODEL", "~anthropic/claude-fable-latest[1m]"),
                    ("CLAUDE_CODE_SUBAGENT_MODEL", "~anthropic/claude-opus-latest[1m]"),
                ],
            ),
            ("ollama", Some("http://127.0.0.1:11434"), Some("http://127.0.0.1:11434/v1"), ["", "", "", "gpt-oss:120b"], &[]),
            (
                "lmstudio",
                Some("http://127.0.0.1:1234"),
                Some("http://127.0.0.1:1234/v1"),
                ["", "", "", "openai/gpt-oss-20b"],
                &[("CLAUDE_CODE_ATTRIBUTION_HEADER", "0")],
            ),
            (
                "vercel",
                Some("https://ai-gateway.vercel.sh/claude-code"),
                Some("https://ai-gateway.vercel.sh/codex/v1"),
                ["", "", "", "openai/gpt-6-astra"],
                &[("CLAUDE_CODE_ENABLE_GATEWAY_MODEL_DISCOVERY", "1")],
            ),
            ("other", None, None, ["", "", "", ""], &[]),
        ];
        assert_eq!(pins.len(), TEMPLATES.len());
        let options: Vec<(&str, &[CodexOption])> =
            TEMPLATES.iter().filter(|template| !template.codex_options.is_empty()).map(|template| (template.id, template.codex_options)).collect();
        assert_eq!(
            options,
            [
                ("kimi", &[CodexOption::ContextWindow(1_048_576)][..]),
                ("glm", &[CodexOption::ReasoningEffort("max")][..]),
                ("deepseek", &[CodexOption::ReasoningEffort("high")][..]),
                ("minimax", &[CodexOption::ContextWindow(524_288)][..]),
            ]
        );
        for (id, anthropic, responses, [opus, sonnet, haiku, codex], env) in pins {
            let template = find(id).unwrap();
            assert_eq!((template.anthropic_url, template.responses_url), (anthropic, responses), "{id}");
            let models = &template.models;
            assert_eq!([models.opus, models.sonnet, models.haiku, models.codex], [opus, sonnet, haiku, codex], "{id}");
            assert_eq!(template.extra_env, env, "{id}");
            // Every provider's guide sends the key as a bearer token, but Anthropic's own API takes `x-api-key`.
            assert_eq!(template.key_header, if id == "anthropic" { KeyHeader::XApiKey } else { KeyHeader::Bearer }, "{id}");
            for (name, _) in template.extra_env {
                assert!(!["ANTHROPIC_BASE_URL", "ANTHROPIC_AUTH_TOKEN", "ANTHROPIC_API_KEY", "ANTHROPIC_MODEL"].contains(name), "{id}");
                assert!(!name.starts_with("ANTHROPIC_DEFAULT_") || name.ends_with("FABLE_MODEL"), "{id}: {name}");
            }
            // The default models are offered in the form's list when the provider gives none.
            for model in [opus, sonnet, haiku, codex] {
                let bare = model.trim_end_matches("[1m]");
                assert!(model.is_empty() || template.model_list.is_empty() || template.model_list.contains(&bare), "{id}: {model}");
            }
        }
    }
}
