//! What the calls of a meeting used ("Consumo"): for each job, engine and model, how many calls, how many tokens when the
//! service says it, and the credits that follow from the price list when the service published one (Copilot's model list).
//! Numbers only: no text of a meeting, no key, no address.
//!
//! The vault keeps it as one record per meeting (`records::USAGE`), replaced by the newest, in a kind that the last stable
//! release does not read and so ignores.

use super::effort::Cost;
use serde::{Deserialize, Serialize};

/// What one call used, as its service reported it. `known` is false when the answer carried no counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub known: bool,
    pub input: u64,
    pub output: u64,
    /// The part of `input` that the service read from its prompt cache.
    pub cached: u64,
}

impl Tokens {
    pub fn of(input: u64, output: u64, cached: u64) -> Self {
        Self { known: true, input, output, cached }
    }
}

/// The use of one job (`format`, `summary`) with one engine and model, in one meeting.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Spent {
    pub job: String,
    /// `local`, `chatgpt`, `copilot`, `claude`, or the name of the provider server.
    pub engine: String,
    pub model: String,
    pub calls: u32,
    /// Calls that ended with an error. They count in `calls`.
    pub failed: u32,
    /// Calls whose answer carried token counts. When fewer than `calls`, the totals are a lower bound.
    pub measured: u32,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// An estimate from the price list of the plan (`Cost`), for the calls that were measured. `None` when no price is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credits: Option<f64>,
}

impl Spent {
    pub fn one(job: &str, engine: &str, model: &str, outcome: &Result<Tokens, ()>, cost: Option<Cost>) -> Self {
        let tokens = outcome.as_ref().ok().copied().filter(|tokens| tokens.known);
        let credits = tokens.zip(cost).and_then(|(tokens, cost)| {
            let (input, output) = (cost.input?, cost.output?);
            Some((tokens.input as f64 * input + tokens.output as f64 * output) / 1_000_000.0)
        });
        Self {
            job: job.to_owned(),
            engine: engine.to_owned(),
            model: model.to_owned(),
            calls: 1,
            failed: u32::from(outcome.is_err()),
            measured: u32::from(tokens.is_some()),
            input: tokens.map_or(0, |tokens| tokens.input),
            output: tokens.map_or(0, |tokens| tokens.output),
            cached: tokens.map_or(0, |tokens| tokens.cached),
            credits,
        }
    }

    fn same(&self, other: &Self) -> bool {
        (&self.job, &self.engine, &self.model) == (&other.job, &other.engine, &other.model)
    }
}

/// Adds calls to the lines of a meeting: a call joins the line of its job, engine and model.
pub fn add(lines: &mut Vec<Spent>, calls: impl IntoIterator<Item = Spent>) {
    for call in calls {
        let Some(line) = lines.iter_mut().find(|line| line.same(&call)) else {
            lines.push(call);
            continue;
        };
        line.calls = line.calls.saturating_add(call.calls);
        line.failed = line.failed.saturating_add(call.failed);
        line.measured = line.measured.saturating_add(call.measured);
        line.input = line.input.saturating_add(call.input);
        line.output = line.output.saturating_add(call.output);
        line.cached = line.cached.saturating_add(call.cached);
        line.credits = match (line.credits, call.credits) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(0.0) + b.unwrap_or(0.0)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_of_one_job_engine_and_model_join_one_line_with_their_tokens_and_credits() {
        let cost = Some(Cost { multiplier: None, input: Some(10.0), output: Some(50.0) });
        let mut lines = Vec::new();
        add(&mut lines, [
            Spent::one("format", "copilot", "haiku", &Ok(Tokens::of(2000, 400, 0)), cost),
            Spent::one("format", "copilot", "haiku", &Ok(Tokens::of(1000, 100, 500)), cost),
            Spent::one("format", "copilot", "haiku", &Ok(Tokens::default()), cost),
            Spent::one("format", "copilot", "haiku", &Err(()), cost),
            Spent::one("summary", "copilot", "sonnet", &Ok(Tokens::of(10_000, 1000, 0)), None),
        ]);
        assert_eq!(lines.len(), 2);
        let format = &lines[0];
        assert_eq!((format.calls, format.failed, format.measured, format.input, format.output, format.cached), (4, 1, 2, 3000, 500, 500));
        // 3000 in at 10 and 500 out at 50 credits for a million tokens.
        assert!((format.credits.unwrap() - 0.055).abs() < 1e-9);
        assert_eq!((lines[1].calls, lines[1].credits), (1, None), "no price list, no estimate");
    }
}
