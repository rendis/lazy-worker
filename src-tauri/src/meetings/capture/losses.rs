//! Only spans and their cause leave memory. The capture, reader and writer of one meeting share this list.
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    Capture,
    Queue,
    Model,
    Storage,
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Loss {
    pub start_ms: u64,
    pub end_ms: u64,
    pub reason: Reason,
}

/// Missing audio or text counts only when the person would notice it: more than this much in all, or more than this share of
/// the meeting (our rule). The document (`Meeting::loss_note`), the export and the final summary follow the same rule.
pub const NOTE_MS: u64 = 30_000;
pub const NOTE_SHARE: f64 = 0.05;

/// The spans that are a gap of the meeting, in order: they have a length. A span of zero length marks nothing: only a model
/// or storage failure leaves one, and its extent is unknown.
pub fn gaps(losses: &[Loss]) -> Vec<Loss> {
    let mut spans: Vec<Loss> = losses.iter().copied().filter(|loss| loss.end_ms > loss.start_ms).collect();
    spans.sort_by_key(|loss| loss.start_ms);
    spans
}

/// The time that the spans cover, each moment once.
pub fn lost_ms(losses: &[Loss]) -> u64 {
    let (mut total, mut end) = (0, 0);
    for loss in gaps(losses) {
        total += loss.end_ms.saturating_sub(loss.start_ms.max(end));
        end = end.max(loss.end_ms);
    }
    total
}

/// Whether the note about missing audio or text shows, and the final summary waits for the person: enough is lost, or
/// something failed whose extent is unknown. A short gap, such as the last half second of a call, never does it.
pub fn worth_note(losses: &[Loss], seconds: u64) -> bool {
    large(losses) || lost_ms(losses) as f64 > NOTE_SHARE * seconds as f64 * 1000.0
}

/// The part of the rule that a meeting still running can answer: its share waits for the whole length, because two seconds
/// are a large share of the first ten.
fn large(losses: &[Loss]) -> bool {
    let unknown = losses.iter().any(|loss| loss.end_ms <= loss.start_ms && loss.reason != Reason::Capture);
    unknown || lost_ms(losses) > NOTE_MS
}

/// A long overload must not grow an unbounded second queue. After the first 256 ranges, widen
/// the last affected range of each cause instead. Ranges indicate *possibly* incomplete text.
#[derive(Default)]
pub struct Losses(Mutex<Vec<Loss>>);

impl Losses {
    pub fn record(&self, reason: Reason, start_ms: u64, end_ms: u64) {
        let word = match reason {
            Reason::Capture => "capture",
            Reason::Queue => "queue",
            Reason::Model => "model",
            Reason::Storage => "storage",
            Reason::Interrupted => "interrupted",
        };
        crate::journal::event_paced("loss", &[("reason", word.into())], &[("at_ms", start_ms.into()), ("ms", end_ms.saturating_sub(start_ms).into())]);
        crate::meetings::diagnostics::note(format_args!("loss reason={reason:?} start_ms={start_ms} end_ms={end_ms}"));
        let mut span = Loss { reason, start_ms, end_ms: end_ms.max(start_ms) };
        let mut ranges = self.0.lock().unwrap();
        if ranges.len() >= 256 {
            if let Some(previous) = ranges.iter().rfind(|range| range.reason == reason) {
                span.start_ms = span.start_ms.min(previous.start_ms);
                span.end_ms = span.end_ms.max(previous.end_ms);
            }
        }
        // Frames from the two channels may arrive out of order, as may a failure from the writer.
        ranges.retain(|range| {
            if range.reason != reason || range.end_ms < span.start_ms || span.end_ms < range.start_ms {
                return true;
            }
            span.start_ms = span.start_ms.min(range.start_ms);
            span.end_ms = span.end_ms.max(range.end_ms);
            false
        });
        ranges.push(span);
    }

    pub fn partial(&self) -> bool {
        !self.0.lock().unwrap().is_empty()
    }

    /// Whether the meeting that runs has lost enough to say so (`large`).
    pub fn large(&self) -> bool {
        large(&self.0.lock().unwrap())
    }

    pub fn first_ms(&self) -> Option<u64> {
        self.0.lock().unwrap().iter().map(|span| span.start_ms).min()
    }

    pub fn snapshot(&self) -> Vec<Loss> {
        let mut spans = self.0.lock().unwrap().clone();
        spans.sort_by_key(|span| span.start_ms);
        spans
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loss(start_ms: u64, end_ms: u64, reason: Reason) -> Loss {
        Loss { start_ms, end_ms, reason }
    }

    #[test]
    fn the_note_shows_only_for_a_loss_the_person_would_notice() {
        assert!(gaps(&[loss(5, 5, Reason::Capture)]).is_empty());
        assert_eq!(lost_ms(&[loss(0, 10_000, Reason::Capture), loss(5_000, 12_000, Reason::Queue), loss(40_000, 41_000, Reason::Capture)]), 13_000);
        assert!(!worth_note(&[loss(0, 0, Reason::Capture)], 3600));
        assert!(!worth_note(&[loss(0, 20_000, Reason::Capture)], 3600));
        assert!(!worth_note(&[loss(3_599_500, 3_600_000, Reason::Capture)], 3600), "half a second at the end of a call");
        assert!(worth_note(&[loss(0, 31_000, Reason::Capture)], 3600));
        assert!(worth_note(&[loss(0, 20_000, Reason::Capture)], 200), "more than 5 % of a short meeting");
        assert!(worth_note(&[loss(0, 0, Reason::Model)], 3600), "a failure whose extent is unknown");
    }

    #[test]
    fn a_meeting_that_runs_speaks_of_a_loss_by_its_length_and_never_by_its_share() {
        let losses = Losses::default();
        losses.record(Reason::Capture, 12_000, 14_000);
        assert!(losses.partial() && !losses.large(), "two seconds at the start of a call");
        losses.record(Reason::Queue, 60_000, 89_000);
        assert!(losses.large(), "31 s in all");
        let failed = Losses::default();
        failed.record(Reason::Storage, 0, 0);
        assert!(failed.large(), "a failure whose extent is unknown");
    }
}
