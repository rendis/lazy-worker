//! The macOS adapter of `CrashReports`: the `.ips` files of `~/Library/Logs/DiagnosticReports`. The first line is a header
//! and the rest is one JSON document (https://developer.apple.com/documentation/xcode/interpreting-the-json-format-of-a-crash-report).

use crate::platform::{Crash, PROGRAM, CrashFrame as Frame, CrashReports};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::UNIX_EPOCH,
};

/// The app and the helpers of its bundle.
const PROGRAMS: [&str; 7] = [
    PROGRAM,
    "activity-helper",
    "meeting-capture-helper",
    "app-mirror-helper",
    "meetings-models",
    "meetings-llm",
    "meetings-speakers",
];
const KINDS: [&str; 7] =
    ["EXC_BAD_ACCESS", "EXC_BAD_INSTRUCTION", "EXC_ARITHMETIC", "EXC_BREAKPOINT", "EXC_CRASH", "EXC_RESOURCE", "EXC_GUARD"];
const SIGNALS: [&str; 8] = ["SIGSEGV", "SIGBUS", "SIGILL", "SIGTRAP", "SIGABRT", "SIGFPE", "SIGKILL", "SIGSYS"];
const MAX_FRAMES: usize = 24;
/// A report is a few hundred kilobytes.
const MAX_BYTES: u64 = 16 * 1024 * 1024;

pub fn adapter() -> Arc<dyn CrashReports> {
    Arc::new(DiagnosticReports(std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Logs/DiagnosticReports"))))
}

struct DiagnosticReports(Option<PathBuf>);

impl CrashReports for DiagnosticReports {
    fn since(&self, at: u64) -> Vec<Crash> {
        let entries = self.0.as_deref().and_then(|folder| fs::read_dir(folder).ok());
        let mut crashes: Vec<_> = entries.into_iter().flatten().flatten().filter_map(|entry| read(&entry.path(), at)).collect();
        crashes.sort_by_key(|crash| crash.at);
        crashes
    }
}

fn read(path: &Path, since: u64) -> Option<Crash> {
    // The name starts with the program, so the reports of other programs are never opened.
    let name = path.file_name()?.to_str()?;
    if !name.ends_with(".ips") || !PROGRAMS.iter().any(|program| name.starts_with(program)) {
        return None;
    }
    let facts = fs::metadata(path).ok()?;
    let at = facts.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64;
    if at < since || facts.len() > MAX_BYTES {
        return None;
    }
    parse(&fs::read_to_string(path).ok()?, at)
}

fn known(words: &'static [&'static str], value: Option<&Value>) -> &'static str {
    let value = value.and_then(Value::as_str).unwrap_or_default();
    words.iter().find(|word| **word == value).copied().unwrap_or("other")
}

fn parse(text: &str, at: u64) -> Option<Crash> {
    let report: Value = serde_json::from_str(text.split_once('\n')?.1).ok()?;
    let program = known(&PROGRAMS, report.get("procName"));
    if program == "other" {
        return None;
    }
    let images = report["usedImages"].as_array();
    let own = |frame: &Value| images.and_then(|images| images.get(frame["imageIndex"].as_u64()? as usize)?.get("name")?.as_str()) == Some(program);
    let thread = report["faultingThread"].as_u64().unwrap_or_default() as usize;
    let frames = report["threads"][thread]["frames"].as_array().into_iter().flatten();
    // The system may write the report well after the crash.
    let crashed = report["captureTime"].as_str().and_then(|time| chrono::DateTime::parse_from_str(time, "%Y-%m-%d %H:%M:%S%.f %z").ok());
    Some(Crash {
        program,
        at: crashed.and_then(|time| time.timestamp_millis().try_into().ok()).unwrap_or(at),
        kind: known(&KINDS, report.pointer("/exception/type")),
        signal: known(&SIGNALS, report.pointer("/exception/signal")),
        frames: frames.take(MAX_FRAMES).filter_map(|frame| Some(Frame { own: own(frame), offset: frame["imageOffset"].as_u64()? })).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(name: &str) -> String {
        let body = serde_json::json!({
            "procName": name,
            "procPath": "/Users/ana/Applications/Lazy Worker.app/Contents/MacOS/lazy-worker",
            "exception": { "type": "EXC_BAD_ACCESS", "signal": "SIGSEGV", "subtype": "KERN_INVALID_ADDRESS at 0x0 of ana" },
            "captureTime": "2026-12-29 19:52:00.2007 -0300",
            "faultingThread": 1,
            "threads": [{ "frames": [] }, { "name": "ana's thread", "frames": [
                { "imageOffset": 40, "imageIndex": 1, "symbol": "abort" },
                { "imageOffset": 9000, "imageIndex": 0, "symbol": "ana::secret" },
            ] }],
            "usedImages": [{ "name": name, "path": "/Users/ana/x" }, { "name": "libsystem_c.dylib" }],
        });
        format!("{{\"app_name\":\"{name}\"}}\n{body:#}")
    }

    #[test]
    fn a_report_gives_only_fixed_words_and_offsets() {
        let crash = parse(&report("lazy-worker"), 7).unwrap();
        assert_eq!(crash, Crash {
            program: "lazy-worker", at: 1_798_584_720_200, kind: "EXC_BAD_ACCESS", signal: "SIGSEGV",
            frames: vec![Frame { own: false, offset: 40 }, Frame { own: true, offset: 9000 }],
        });
    }

    #[test]
    fn another_program_or_a_broken_report_gives_nothing() {
        assert_eq!(parse(&report("Safari"), 7), None);
        for broken in ["", "{}", "{}\n", "{}\n{", "{}\n[]"] {
            assert_eq!(parse(broken, 7), None, "{broken}");
        }
    }
}
