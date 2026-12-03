//! What each job of the engine suggests, and which models think. Both follow the documentation of the services, read
//! 2026-11-30; the service's own model list wins where it says more (the ChatGPT backend lists `supported_reasoning_levels`).
//!
//! - OpenAI Chat Completions and Gemini's compatible endpoint: `reasoning_effort` (https://aistudio.google.com/docs/openai).
//!   OpenAI refuses it on a model that does not reason, so only the reasoning models get it.
//! - OpenRouter: `reasoning.effort` (https://openrouter.ai/docs/guides/best-practices/reasoning-tokens); it leaves the field
//!   out of models that do not reason, so it is sent to all.
//! - Anthropic: `output_config.effort` (https://platform.claude.com/docs/en/build-with-claude/effort), on the models it lists.
//! - The ChatGPT backend: `reasoning.effort`, as the Codex client sends it.
//!
//! A model that is not here gets no effort, and the control is hidden for it.

use super::chat::{CHATGPT_FAST_MODEL, CHATGPT_MODEL, COPILOT_MODEL};
use crate::meetings::settings::{Effort, Plan, Role};
#[cfg(test)]
use crate::meetings::settings::Engine;
use serde::Serialize;

/// A model of a service. `efforts` is empty for a model that does not reason.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    pub efforts: Vec<Effort>,
}

/// Whether the model of a server of this template reasons, so that effort may be sent to it.
pub fn supported(template: &str, model: &str) -> bool {
    let model = model.strip_prefix("models/").unwrap_or(model);
    match template {
        "openai" => {
            model.starts_with("gpt-5")
                || model.starts_with("gpt-6")
                || (model.starts_with('o') && model.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
        }
        "gemini" => ["gemini-2.5", "gemini-3", "gemini-4"].iter().any(|name| model.starts_with(name)),
        "openrouter" => true,
        "anthropic" => [
            "fable", "mythos", "opus-5", "sonnet-5", "haiku-5", "opus-4-8", "opus-4-7", "opus-4-6", "sonnet-4-6", "opus-4-5",
        ]
        .iter()
        .any(|name| model.contains(name)),
        _ => false,
    }
}

/// The levels to offer for a model: all three where it reasons, none where it does not.
pub fn choices(template: &str, model: &str) -> Vec<Effort> {
    if supported(template, model) { vec![Effort::Low, Effort::Medium, Effort::High] } else { Vec::new() }
}

/// The documented pick of a plan for a job: the fast model formats, the main one writes the summary.
pub fn suggested_model(plan: Plan, role: Role) -> &'static str {
    match (plan, role) {
        (Plan::Chatgpt, Role::Format) => CHATGPT_FAST_MODEL,
        (Plan::Chatgpt, Role::Summary) => CHATGPT_MODEL,
        (Plan::Copilot, _) => COPILOT_MODEL,
    }
}

/// The suggested model of each plan for one job.
#[derive(Serialize)]
pub struct ByPlan {
    pub chatgpt: &'static str,
    pub copilot: &'static str,
}

/// The suggested model of each plan for each job, which the settings name next to "Restablecer sugerido".
#[derive(Serialize)]
pub struct Suggested {
    pub format: ByPlan,
    pub summary: ByPlan,
}

pub fn suggested() -> Suggested {
    let by_plan = |role| ByPlan { chatgpt: suggested_model(Plan::Chatgpt, role), copilot: suggested_model(Plan::Copilot, role) };
    Suggested { format: by_plan(Role::Format), summary: by_plan(Role::Summary) }
}

/// A plan that names no model gets the suggested one of the job. Other engines name their model already.
#[cfg(test)]
pub fn with_suggested_model(engine: Engine, role: Role) -> Engine {
    match engine {
        Engine::Plan { plan, model: None } => Engine::Plan { plan, model: Some(suggested_model(plan, role).to_owned()) },
        engine => engine,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_models_that_reason_get_an_effort() {
        assert!(supported("openai", "gpt-6.1-sol") && supported("openai", "o3-mini") && !supported("openai", "gpt-4o"));
        assert!(supported("gemini", "models/gemini-3-flash") && !supported("gemini", "gemma-3"));
        assert!(supported("anthropic", "claude-sonnet-5-5") && !supported("anthropic", "claude-3-5-haiku-latest"));
        assert!(supported("openrouter", "vendor/any") && !supported("kimi", "kimi-k2"));
        assert_eq!(choices("deepseek", "deepseek-chat"), Vec::<Effort>::new());
    }

    #[test]
    fn a_plan_without_a_model_gets_the_one_of_the_job() {
        let named = |role| match with_suggested_model(Engine::Plan { plan: Plan::Chatgpt, model: None }, role) {
            Engine::Plan { model, .. } => model.unwrap(),
            _ => unreachable!(),
        };
        assert_eq!((named(Role::Format).as_str(), named(Role::Summary).as_str()), (CHATGPT_FAST_MODEL, CHATGPT_MODEL));
        assert_eq!(with_suggested_model(Engine::Local, Role::Format), Engine::Local);
    }
}
