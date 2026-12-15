//! How much of a plan is left, as each service says it to its own client. Both answers are private to those clients, so a
//! field that is not there means "not known", never an error.
//!
//! - Copilot: `quota_snapshots` and `quota_reset_date` of `GET /copilot_internal/user`, as the Copilot extension of VS Code
//!   reads them (`CopilotUserQuotaInfo` in its `chatQuotaService.ts`, read 2026-12-15): each snapshot has
//!   `percent_remaining`, `unlimited` and `has_quota`.
//! - ChatGPT: `rate_limit.primary_window` and `secondary_window` of `GET /wham/usage`, as the Codex client reads them
//!   (`RateLimitStatusPayload` in `codex-rs`, read 2026-12-15): each window has `used_percent`, `limit_window_seconds` and
//!   `reset_at`. A plan has no credits there, only how much of each window is used.

use serde::Serialize;
use serde_json::Value;

/// What the least-left measure of a plan counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Window {
    /// The credits or requests of the billing period (Copilot).
    Credits,
    /// A window of hours (ChatGPT's short one).
    Session,
    /// A window of days (ChatGPT's weekly one).
    Week,
}

/// How much of a plan is left: the measure with the least left, because that one stops the plan first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    /// Percent left, from 0 to 100. 100 when `unlimited`.
    pub left: u8,
    pub window: Window,
    /// Seconds since the Unix epoch when it is full again, when the service says it.
    pub resets_at: Option<u64>,
    pub unlimited: bool,
}

/// A window of a day or less is a session; a longer one is the weekly one.
const SESSION_MAX: u64 = 24 * 60 * 60;

fn percent(value: &Value) -> Option<u8> {
    let number = value.as_f64()?;
    number.is_finite().then(|| number.clamp(0.0, 100.0).floor() as u8)
}

/// A date as GitHub writes it: a day (`2027-01-01`) or a moment (RFC 3339). A day is its first second in UTC.
fn moment(text: &str) -> Option<u64> {
    if let Ok(at) = chrono::DateTime::parse_from_rfc3339(text) {
        return u64::try_from(at.timestamp()).ok();
    }
    let day = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    u64::try_from(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp()).ok()
}

/// Copilot: the snapshot with the least left, among those that count for chat. Code completions have their own quota,
/// which a summary never uses.
pub fn copilot(body: &Value) -> Option<Usage> {
    let snapshots = body.get("quota_snapshots")?.as_object()?;
    let resets_at = |snapshot: &Value| {
        snapshot.get("reset_date").or_else(|| body.get("quota_reset_date")).and_then(Value::as_str).and_then(moment)
    };
    let counted: Vec<&Value> = snapshots
        .iter()
        .filter(|(name, snapshot)| name.as_str() != "completions" && snapshot.get("has_quota") != Some(&Value::Bool(false)))
        .map(|(_, snapshot)| snapshot)
        .collect();
    let limited = counted
        .iter()
        .filter(|snapshot| snapshot.get("unlimited") != Some(&Value::Bool(true)))
        .filter_map(|snapshot| Some((percent(snapshot.get("percent_remaining")?)?, *snapshot)))
        .min_by_key(|(left, _)| *left);
    match limited {
        Some((left, snapshot)) => Some(Usage { left, window: Window::Credits, resets_at: resets_at(snapshot), unlimited: false }),
        None if !counted.is_empty() => Some(Usage { left: 100, window: Window::Credits, resets_at: None, unlimited: true }),
        None => None,
    }
}

/// ChatGPT: the window with the least left.
pub fn chatgpt(body: &Value) -> Option<Usage> {
    let limit = body.get("rate_limit")?;
    ["primary_window", "secondary_window"]
        .iter()
        .filter_map(|name| {
            let window = limit.get(name)?;
            let used = percent(window.get("used_percent")?)?;
            let seconds = window.get("limit_window_seconds").and_then(Value::as_u64).unwrap_or(0);
            Some(Usage {
                left: 100 - used,
                window: if seconds <= SESSION_MAX { Window::Session } else { Window::Week },
                resets_at: window.get("reset_at").and_then(Value::as_u64).filter(|at| *at > 0),
                unlimited: false,
            })
        })
        .min_by_key(|usage| usage.left)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn copilot_says_the_least_left_of_what_a_chat_uses() {
        let body = json!({"quota_reset_date": "2027-01-01", "quota_snapshots": {
            "chat": {"percent_remaining": 100.0, "unlimited": true},
            "completions": {"percent_remaining": 3.0, "unlimited": false},
            "premium_interactions": {"percent_remaining": 41.7, "unlimited": false, "has_quota": true},
        }});
        assert_eq!(copilot(&body), Some(Usage { left: 41, window: Window::Credits, resets_at: Some(1_798_761_600), unlimited: false }));
        // A plan with no limit says so, and a snapshot of its own date wins over the account's.
        let free = json!({"quota_snapshots": {"chat": {"percent_remaining": 100, "unlimited": true}}});
        assert_eq!(copilot(&free), Some(Usage { left: 100, window: Window::Credits, resets_at: None, unlimited: true }));
        let own = json!({"quota_reset_date": "2027-01-01", "quota_snapshots": {"credits": {"percent_remaining": 9, "reset_date": "2027-02-01T00:00:00Z"}}});
        assert_eq!(copilot(&own).unwrap().resets_at, Some(1_801_440_000));
        // An answer without the field is not known, and a quota that the account does not have does not count.
        assert_eq!(copilot(&json!({"copilot_plan": "individual"})), None);
        assert_eq!(copilot(&json!({"quota_snapshots": {"premium_interactions": {"percent_remaining": 0, "has_quota": false}}})), None);
    }

    #[test]
    fn chatgpt_says_the_window_with_the_least_left() {
        let body = json!({"plan_type": "plus", "rate_limit": {
            "primary_window": {"used_percent": 42, "limit_window_seconds": 18000, "reset_at": 1_800_000_000u64},
            "secondary_window": {"used_percent": 84, "limit_window_seconds": 604_800, "reset_at": 1_800_500_000u64},
        }});
        assert_eq!(chatgpt(&body), Some(Usage { left: 16, window: Window::Week, resets_at: Some(1_800_500_000), unlimited: false }));
        let short = json!({"rate_limit": {"primary_window": {"used_percent": 130, "limit_window_seconds": 18000, "reset_at": 0}, "secondary_window": null}});
        assert_eq!(chatgpt(&short), Some(Usage { left: 0, window: Window::Session, resets_at: None, unlimited: false }));
        assert_eq!(chatgpt(&json!({"rate_limit": null})), None);
        assert_eq!(chatgpt(&json!({})), None);
    }
}
