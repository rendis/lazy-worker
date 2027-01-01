//! What each job of the engine suggests, and which models think. Both follow the documentation of the services, read
//! 2026-11-30; the service's own model list wins where it says more (the ChatGPT backend lists `supported_reasoning_levels`).
//!
//! - OpenAI Chat Completions and Gemini's compatible endpoint: `reasoning_effort` (https://aistudio.google.com/docs/openai).
//!   OpenAI refuses it on a model that does not reason, so only the reasoning models get it.
//! - OpenRouter: `reasoning.effort` (https://openrouter.ai/docs/guides/best-practices/reasoning-tokens); it leaves the field
//!   out of models that do not reason, so it is sent to all.
//! - Anthropic: `output_config.effort` (https://platform.claude.com/docs/en/build-with-claude/effort), on the models it lists.
//! - The ChatGPT backend: `reasoning.effort`, as the Codex client sends it.
//! - Copilot: `reasoning_effort`, with the levels that its model list names for each model
//!   (`capabilities.supports.reasoning_effort`), as the Copilot extension of VS Code sends it (read 2026-12-15).
//! - Claude Code: its option `--effort`, on the three models it names (`claude`, read 2026-12-30).
//!
//! A model that is not here gets no effort, and the control is hidden for it.

use super::chat::{CHATGPT_FAST_MODEL, CHATGPT_MODEL, COPILOT_FAST_MODEL, COPILOT_MODEL};
use crate::meetings::settings::{Effort, Plan, Role};
#[cfg(test)]
use crate::meetings::settings::Engine;
use serde::Serialize;

/// A model of a service. `efforts` is empty for a model that does not reason.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelChoice {
    pub id: String,
    pub name: String,
    pub efforts: Vec<Effort>,
    /// What the model costs in its plan, when the service's list says it (Copilot).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<Cost>,
    /// What a model of the person's own server (Ollama, LM Studio) can do for each job.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own: Option<super::own::OwnFit>,
    /// What OpenRouter's lists say of the model: whether it is free, and whether it has an endpoint with zero data retention.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub router: Option<Router>,
    /// Whether the model sees images, when the service's list says it (OpenRouter's `input_modalities`, Copilot's
    /// `supports.vision`). Shared screens offer only a model that may see them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sees: Option<bool>,
}

impl ModelChoice {
    /// OpenRouter lists an endpoint of the model that keeps no prompt.
    pub fn keeps_nothing(&self) -> bool {
        self.router.as_ref().is_some_and(|router| router.zdr)
    }
}

/// What OpenRouter says of a model: `free` costs nothing (an id that ends in `:free`, or a price of 0 in and out), and `zdr`
/// has an endpoint that keeps no prompt (`GET /api/v1/endpoints/zdr`, read 2026-12-19). `context` is the most tokens it reads,
/// and `about` the first words of OpenRouter's description of it (shown as text only).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Router {
    pub free: bool,
    pub zdr: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
}

/// What is left on an OpenRouter account: its credits (1 credit is 1 US dollar), and the requests to free models left today
/// of the day's limit. A part the key may not read stays `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Balance {
    pub credits: Option<f64>,
    pub free_left: Option<u64>,
    pub free_limit: Option<u64>,
}

/// What a model costs in a Copilot plan, as its model list says it. A plan bills by request (`multiplier`) or by tokens
/// (`input` and `output`), and the list carries the one of the account.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cost {
    /// How many premium requests one request counts as. 0 is a model that the plan includes.
    pub multiplier: Option<f64>,
    /// Credits for a million tokens read.
    pub input: Option<f64>,
    /// Credits for a million tokens written.
    pub output: Option<f64>,
}

impl Cost {
    /// One number to put the models of a list in order, the cheapest first. A summary reads a whole meeting and writes a
    /// page, so the tokens read weigh four times those written.
    pub fn weight(&self) -> f64 {
        match (self.input, self.output) {
            (None, None) => self.multiplier.unwrap_or(f64::MAX),
            (input, output) => input.unwrap_or(0.0) * 4.0 + output.unwrap_or(0.0),
        }
    }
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

/// The documented pick of a plan for a job: the fast model formats, the main one writes the summary. Copilot's formatting
/// pick is the cheap Haiku until its model list says better (`practical`).
pub fn suggested_model(plan: Plan, role: Role) -> &'static str {
    match (plan, role) {
        (Plan::Chatgpt, Role::Format) => CHATGPT_FAST_MODEL,
        (Plan::Chatgpt, Role::Summary) => CHATGPT_MODEL,
        (Plan::Copilot, Role::Format) => COPILOT_FAST_MODEL,
        (Plan::Copilot, Role::Summary) => COPILOT_MODEL,
        // Shared screens (21 real frames of Zoom, Teams and Meet, 2026-12-20): Claude Haiku 5.5 found all 21, GPT-6.2 Sol 18 and
        // GPT-6 Luna 16, so ChatGPT takes Sol.
        (Plan::Chatgpt, Role::Slides) => CHATGPT_MODEL,
        (Plan::Copilot, Role::Slides) => COPILOT_FAST_MODEL,
        (Plan::Claude, _) => super::claude::SUGGESTED,
    }
}

/// A model that cannot answer without thinking at length, which a light job such as formatting must not wait for.
fn reasoning_only(id: &str) -> bool {
    let id = id.to_lowercase();
    ["thinking", "reasoner", "-r1"].iter().any(|word| id.contains(word))
}

/// The model to format with, from a list that says what each one costs: the cheapest that answers without long thinking, never
/// the expensive one. `None` when the list names no price.
pub fn practical(list: &[ModelChoice]) -> Option<&ModelChoice> {
    list.iter()
        .filter(|model| model.cost.is_some() && !reasoning_only(&model.id))
        .min_by(|a, b| a.cost.map_or(f64::MAX, |cost| cost.weight()).total_cmp(&b.cost.map_or(f64::MAX, |cost| cost.weight())))
}

/// A model id apart from its version: `claude-sonnet-5.6` is the family `claude-sonnet-` + `` at 5.6, and `gpt-6.2-sol` is
/// `gpt-` + `-sol` at 6.2. The version is the first part of the id that is only numbers. An id with none has no family.
fn family(id: &str) -> Option<(String, Vec<u32>, String)> {
    let mut at = 0;
    for part in id.split('-') {
        let version: Option<Vec<u32>> = part.split('.').map(|number| number.parse().ok()).collect();
        if let Some(version) = version {
            return Some((id[..at].to_owned(), version, id[at + part.len()..].to_owned()));
        }
        at += part.len() + 1;
    }
    None
}

/// The newest model of the family of `tested` that a service lists, so a suggestion follows its family without a release of
/// the app: the same name with a higher version (never a variant such as `-fast` or a dated copy), at no higher price, and
/// with zero retention where the tested one has it, or always when the person asks for it (`zdr`). Without such a model,
/// `tested` itself.
pub fn newest(tested: &str, list: &[ModelChoice], zdr: bool) -> String {
    let Some((name, version, rest)) = family(tested) else { return tested.to_owned() };
    let now = list.iter().find(|model| model.id == tested);
    let price = |model: &ModelChoice| model.cost.map(|cost| cost.weight());
    let no_worse = |model: &ModelChoice| {
        let dearer = now.and_then(price).zip(price(model)).is_some_and(|(now, new)| new > now);
        let needs = zdr || now.is_some_and(ModelChoice::keeps_nothing);
        !dearer && (!needs || model.keeps_nothing())
    };
    list.iter()
        .filter(|model| no_worse(model))
        .filter_map(|model| family(&model.id).filter(|(other, at, end)| *other == name && *end == rest && *at > version).map(|(_, at, _)| (at, model)))
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map_or_else(|| tested.to_owned(), |(_, model)| model.id.clone())
}

/// The suggested model of each plan for one job.
#[derive(Serialize)]
pub struct ByPlan {
    pub chatgpt: String,
    pub copilot: String,
    pub claude: String,
}

/// The effort that goes with the suggested model of a plan for a job, where that model takes it. The owner chose low for
/// ChatGPT (2026-11-30) and medium for the summaries of Copilot (2026-12-15); the live formatting is a light job.
pub fn suggested_effort(plan: Plan, role: Role) -> Effort {
    match (plan, role) {
        (Plan::Copilot | Plan::Claude, Role::Summary) => Effort::Medium,
        _ => Effort::Low,
    }
}

/// Whose model list a suggestion reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Listed {
    Plan(Plan),
    Openrouter,
}

/// The suggested effort of each plan for one job.
#[derive(Serialize)]
pub struct EffortByPlan {
    pub chatgpt: Effort,
    pub copilot: Effort,
    pub claude: Effort,
}

/// The suggested effort of each plan for each job.
#[derive(Serialize)]
pub struct SuggestedEffort {
    pub format: EffortByPlan,
    pub summary: EffortByPlan,
    pub slides: EffortByPlan,
}

/// The models suggested on OpenRouter, at low effort, the first one taken by default. For summaries, the three of the evaluation
/// on six recorded meetings and one with a reversed decision (2026-12-19), best first: GPT-6.2 Sol, then Claude Sonnet 5.5, then
/// Claude Haiku 5.5, twenty times cheaper and still usable. For the live text, the fast models of the two plans. Each has
/// endpoints of zero data retention.
pub const OPENROUTER_SUMMARY: &[&str] = &["openai/gpt-6.2-sol", "anthropic/claude-sonnet-5.5", "anthropic/claude-haiku-5.5"];
pub const OPENROUTER_FORMAT: &[&str] = &["anthropic/claude-haiku-5.5", "openai/gpt-6-luna"];
/// For shared screens, the two that found all 21 real frames of Zoom, Teams and Meet (2026-12-20), the cheap one first.
pub const OPENROUTER_SLIDES: &[&str] = &["anthropic/claude-haiku-5.5", "anthropic/claude-sonnet-5.5"];

/// The models suggested on OpenRouter for a job, as tested.
pub fn routed_models(role: Role) -> &'static [&'static str] {
    match role {
        Role::Format => OPENROUTER_FORMAT,
        Role::Summary => OPENROUTER_SUMMARY,
        Role::Slides => OPENROUTER_SLIDES,
    }
}

/// The model of a plan that the app suggests for a job, from the list of the plan. Where that list says what each model costs
/// (Copilot), the formatting takes the cheap, fast one of it (`practical`), never an expensive one.
pub fn suggested_of(plan: Plan, role: Role, list: &[ModelChoice]) -> String {
    let cheap = if plan == Plan::Copilot && role == Role::Format { practical(list) } else { None };
    cheap.map_or_else(|| newest(suggested_model(plan, role), list, false), |model| model.id.clone())
}

/// The suggested models of one engine for each job, the first one first.
#[derive(Serialize)]
pub struct ByJob {
    pub format: Vec<String>,
    pub summary: Vec<String>,
    pub slides: Vec<String>,
}

/// The suggested model and effort of each plan for each job, which the settings name next to "Restablecer sugerido", and the
/// suggested models of OpenRouter.
#[derive(Serialize)]
pub struct Suggested {
    pub format: ByPlan,
    pub summary: ByPlan,
    pub slides: ByPlan,
    pub effort: SuggestedEffort,
    pub openrouter: ByJob,
}

/// `list` gives the models that a service was last seen to offer: each suggestion is the newest of its family there.
pub fn suggested(list: &dyn Fn(Listed) -> Vec<ModelChoice>) -> Suggested {
    let (chatgpt, copilot, openrouter) = (list(Listed::Plan(Plan::Chatgpt)), list(Listed::Plan(Plan::Copilot)), list(Listed::Openrouter));
    let by_plan = |role| ByPlan { chatgpt: suggested_of(Plan::Chatgpt, role, &chatgpt), copilot: suggested_of(Plan::Copilot, role, &copilot), claude: suggested_model(Plan::Claude, role).into() };
    let routed = |role| routed_models(role).iter().map(|id| newest(id, &openrouter, false)).collect();
    let effort = |role| EffortByPlan { chatgpt: suggested_effort(Plan::Chatgpt, role), copilot: suggested_effort(Plan::Copilot, role), claude: suggested_effort(Plan::Claude, role) };
    Suggested {
        format: by_plan(Role::Format),
        summary: by_plan(Role::Summary),
        slides: by_plan(Role::Slides),
        effort: SuggestedEffort { format: effort(Role::Format), summary: effort(Role::Summary), slides: effort(Role::Slides) },
        openrouter: ByJob { format: routed(Role::Format), summary: routed(Role::Summary), slides: routed(Role::Slides) },
    }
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

    fn priced(id: &str, input: f64, output: f64) -> ModelChoice {
        ModelChoice { id: id.into(), name: id.into(), efforts: Vec::new(), cost: Some(Cost { multiplier: None, input: Some(input), output: Some(output) }), own: None, router: None, sees: None }
    }

    #[test]
    fn formatting_takes_the_cheap_fast_model_of_the_list_and_never_the_expensive_one() {
        // The Copilot list of 2026-12-15, in any order.
        let mut list = vec![
            priced("claude-opus-5.5", 400.0, 2000.0), priced("kimi-k3", 300.0, 1500.0), priced("gemini-4-neon", 300.0, 1500.0),
            priced("claude-sonnet-5.5", 200.0, 1000.0), priced("gemini-4-hydrogen", 150.0, 750.0), priced("claude-haiku-5.5", 10.0, 50.0),
        ];
        assert_eq!(practical(&list).map(|model| model.id.as_str()), Some("claude-haiku-5.5"));
        // A cheaper model that only reasons is no pick for a light job, and a model with no price is not compared.
        list.push(priced("deepseek-r1", 5.0, 20.0));
        list.push(ModelChoice { id: "free".into(), name: "free".into(), efforts: Vec::new(), cost: None, own: None, router: None, sees: None });
        assert_eq!(practical(&list).map(|model| model.id.as_str()), Some("claude-haiku-5.5"));
        assert_eq!(practical(&[]), None);
        // Without a list, Copilot formats with the cheap model and writes summaries with the main one.
        assert_eq!((suggested_model(Plan::Copilot, Role::Format), suggested_model(Plan::Copilot, Role::Summary)), (COPILOT_FAST_MODEL, COPILOT_MODEL));
    }

    #[test]
    fn a_suggestion_follows_the_newest_model_of_its_family() {
        // The Copilot list of 2026-12-23: Sonnet 5.6 came at the price of 5.5.
        let list = [
            priced("claude-haiku-5.5", 10.0, 50.0), priced("claude-sonnet-5.5", 200.0, 1000.0), priced("claude-sonnet-5.6", 200.0, 1000.0),
            priced("claude-sonnet-5.7-fast", 200.0, 1000.0), priced("claude-sonnet-4.6", 200.0, 1000.0), priced("claude-opus-5.9", 400.0, 2000.0),
        ];
        assert_eq!(newest("claude-sonnet-5.5", &list, false), "claude-sonnet-5.6", "not a variant, not another family");
        assert_eq!(newest("claude-haiku-5.5", &list, false), "claude-haiku-5.5");
        assert_eq!(newest("claude-sonnet-5.5", &[], false), "claude-sonnet-5.5", "nothing listed yet");
        // Numbers and not words order the versions, and the name may go on after them.
        assert_eq!(newest("gpt-6.2-sol", &[priced("gpt-6.10-sol", 1.0, 1.0), priced("gpt-6.9-sol", 1.0, 1.0), priced("gpt-7-luna", 1.0, 1.0)], false), "gpt-6.10-sol");
        // The tested one is gone from the list: the newest that is there.
        assert_eq!(newest("claude-sonnet-5.5", &[priced("claude-sonnet-6", 200.0, 1000.0)], false), "claude-sonnet-6");
        // A dearer one is the person's choice, never the app's.
        assert_eq!(newest("claude-sonnet-5.5", &[priced("claude-sonnet-5.5", 200.0, 1000.0), priced("claude-sonnet-6", 300.0, 1500.0)], false), "claude-sonnet-5.5");
        // A dated copy is not a new version, and one that keeps the prompt does not replace one that does not.
        let routed = |id: &str, zdr| ModelChoice { router: Some(Router { free: false, zdr, context: None, about: None }), ..priced(id, 2.0, 10.0) };
        assert_eq!(newest("anthropic/claude-sonnet-5.5", &[routed("anthropic/claude-sonnet-5.5", true), routed("anthropic/claude-sonnet-5.6", false), routed("anthropic/claude-sonnet-5.5-20270101", true)], false), "anthropic/claude-sonnet-5.5");
        assert_eq!(newest("anthropic/claude-sonnet-5.5", &[routed("anthropic/claude-sonnet-5.5", true), routed("anthropic/claude-sonnet-5.6", true)], false), "anthropic/claude-sonnet-5.6");
        // With zero retention asked, a model that no list shows with it is never taken, whatever is known of the tested one.
        assert_eq!(newest("anthropic/claude-sonnet-5.5", &[routed("anthropic/claude-sonnet-5.5", false), routed("anthropic/claude-sonnet-5.6", false)], true), "anthropic/claude-sonnet-5.5");
        assert_eq!(newest("anthropic/claude-sonnet-5.5", &[routed("anthropic/claude-sonnet-5.5", false), routed("anthropic/claude-sonnet-5.6", true)], true), "anthropic/claude-sonnet-5.6");
        assert_eq!(newest("own-model", &list, false), "own-model");
    }

    #[test]
    fn a_plan_without_a_model_gets_the_one_of_the_job() {
        let named = |role| match with_suggested_model(Engine::Plan { plan: Plan::Chatgpt, model: None }, role) {
            Engine::Plan { model, .. } => model.unwrap(),
            _ => unreachable!(),
        };
        assert_eq!((named(Role::Format).as_str(), named(Role::Summary).as_str()), (CHATGPT_FAST_MODEL, CHATGPT_MODEL));
        assert_eq!(with_suggested_model(Engine::Unset, Role::Format), Engine::Unset);
    }
}
