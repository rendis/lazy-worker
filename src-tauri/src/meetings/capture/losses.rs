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

/// A long overload must not grow an unbounded second queue. After the first 256 ranges, widen
/// the last affected range of each cause instead. Ranges indicate *possibly* incomplete text.
#[derive(Default)]
pub struct Losses(Mutex<Vec<Loss>>);

impl Losses {
    pub fn record(&self, reason: Reason, start_ms: u64, end_ms: u64) {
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

    pub fn first_ms(&self) -> Option<u64> {
        self.0.lock().unwrap().iter().map(|span| span.start_ms).min()
    }

    pub fn snapshot(&self) -> Vec<Loss> {
        let mut spans = self.0.lock().unwrap().clone();
        spans.sort_by_key(|span| span.start_ms);
        spans
    }
}
