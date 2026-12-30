//! What a person sends when they report a problem or an idea: their own words, and the journal when they choose to include it.
//! It goes nowhere by itself. The app fills a new issue of the project in the browser of the person, who reads it and sends it.

use super::{read, Line, MAX_AGE};
use crate::remote::window::percent_encode;
use serde::Deserialize;

const NEW_ISSUE: &str = "https://github.com/rendis/lazy-worker/issues/new";
/// Whoever is not signed in goes through the sign-in page of GitHub, whose link holds this one encoded once more. Beyond
/// about 6,600 characters it answers with an error (measured on 2026-12-29), so this is the most that one may take there.
const MAX_LINK: usize = 5_500;
/// What the field of the issue may get when the person pastes: an issue holds 65,536 characters.
const MAX_RECORD: usize = 48 * 1024;
/// The longest text of the person, in characters.
pub const MAX_TEXT: usize = 2_000;
/// Everything is told for this long, and after it only what went wrong.
const DETAIL_AGE: u64 = 24 * 60 * 60 * 1000;
/// How many lines before a crash say what led to it.
const LEAD: usize = 8;
const PASTE_HERE: &str = "[The whole record is on the clipboard. Paste it here, in place of this line.]\n";
const PASTE_TEXT_HERE: &str = "[The text is on the clipboard. Paste it here.]";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Problem,
    Idea,
}

/// A report as the person wrote it.
pub struct Report {
    pub kind: Kind,
    pub text: String,
    /// The record, when the person includes it.
    pub record: Option<Record>,
}

/// The journal in the words of a report. Its times count back from now. An issue shows when it was made, so whoever reads it
/// can tell when each thing happened, and the window says so.
#[derive(Clone)]
pub struct Record {
    head: String,
    lines: Vec<String>,
    /// The lines that say most, by their place in `lines`.
    main: Vec<usize>,
}

fn is_trouble(line: &Line) -> bool {
    matches!(line.kind.as_str(), "panic" | "crash" | "frame" | "cut" | "fail" | "fault" | "page" | "engine" | "meeting" | "loss")
}

fn is_end(line: &Line) -> bool {
    matches!(line.kind.as_str(), "panic" | "crash" | "cut")
}

/// `90061000` milliseconds are `25:01:01`.
fn ago(milliseconds: u64) -> String {
    let seconds = milliseconds / 1000;
    format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// The lines that fit in a record. What ended a run goes first, with what led to it, so the failures of the hours after a
/// crash never push it out. The newest of the rest take the room that is left.
fn fitting<'a>(lines: &[&'a Line], texts: Vec<String>) -> (Vec<&'a Line>, Vec<String>) {
    let mut vital = vec![false; lines.len()];
    for (at, line) in lines.iter().enumerate() {
        if is_end(line) {
            vital[at.saturating_sub(LEAD)..=at].fill(true);
        } else if line.kind == "frame" {
            vital[at] = true;
        }
    }
    let mut size = 0;
    let mut fits = vec![false; lines.len()];
    for first in [true, false] {
        for at in (0..lines.len()).rev().filter(|&at| vital[at] == first) {
            size += texts[at].len();
            if size > MAX_RECORD {
                break;
            }
            fits[at] = true;
        }
    }
    lines.iter().copied().zip(texts).zip(fits).filter_map(|(line, fits)| fits.then_some(line)).unzip()
}

impl Record {
    /// The record of this device now.
    pub fn now(system: &str) -> Self {
        let (lines, now) = read();
        Self::of(&lines, now, system)
    }

    fn of(lines: &[Line], now: u64, system: &str) -> Self {
        let age = |line: &Line| now.saturating_sub(line.at);
        let kept: Vec<&Line> = lines.iter().filter(|line| age(line) <= if is_trouble(line) { MAX_AGE } else { DETAIL_AGE }).collect();
        let texts: Vec<String> = kept
            .iter()
            .map(|line| {
                let details: String = line
                    .details
                    .iter()
                    .map(|(name, value)| match value.parse::<u64>() {
                        // The one time that a line may hold.
                        Ok(at) if name == "when" => format!(" when=-{}", ago(now.saturating_sub(at))),
                        _ => format!(" {name}={value}"),
                    })
                    .collect();
                format!("-{} {}{details}\n", ago(age(line)), line.kind)
            })
            .collect();
        let (kept, texts) = fitting(&kept, texts);
        let ends: Vec<usize> = (0..kept.len()).filter(|&at| is_end(kept[at])).collect();
        let main = (0..kept.len())
            .filter(|&at| is_trouble(kept[at]) || ends.iter().any(|&end| at < end && end - at <= LEAD) || kept.len() - at <= LEAD)
            .collect();
        let head = format!("Lazy Worker {} on {system}\nTimes count back from this report.\n", env!("CARGO_PKG_VERSION"));
        Self { head, lines: texts, main }
    }

    pub fn whole(&self) -> String {
        format!("{}\n{}", self.head, self.lines.concat())
    }

    /// The newest of what says most, while `fits` takes it.
    fn short(&self, fits: impl Fn(&str) -> bool) -> String {
        let text = |from: usize| format!("{}{PASTE_HERE}\n{}", self.head, self.main[from..].iter().map(|&at| self.lines[at].as_str()).collect::<String>());
        // Each line more only makes it longer.
        let from = (0..=self.main.len()).collect::<Vec<_>>().partition_point(|&from| !fits(&text(from)));
        text(from.min(self.main.len()))
    }
}

/// Where a report goes: the page to open, and what the person has to paste there when it does not fit in the link.
#[derive(Debug, PartialEq, Eq)]
pub struct Sending {
    pub link: String,
    pub paste: Option<String>,
}

/// The length of a link inside the link of the sign-in page.
fn length_behind_sign_in(link: &str) -> usize {
    link.chars().map(|character| if character.is_ascii_alphanumeric() { 1 } else { 3 }).sum()
}

impl Report {
    fn link(&self, text: &str, record: Option<&str>) -> String {
        let (template, title) = match self.kind {
            Kind::Problem => ("problem.yml", "[Problem] "),
            Kind::Idea => ("idea.yml", "[Idea] "),
        };
        let first: String = self.text.lines().next().unwrap_or_default().chars().take(60).collect();
        let mut link = format!("{NEW_ISSUE}?template={template}&title={}&text={}", percent_encode(&format!("{title}{first}")), percent_encode(text));
        if let Some(record) = record {
            link.push_str("&record=");
            link.push_str(&percent_encode(record));
        }
        link
    }

    /// `longest` is how long a link the system takes (`platform::WebPage::longest`).
    pub fn sending(&self, longest: usize) -> Sending {
        let fits = |link: &str| link.len() <= longest && length_behind_sign_in(link) <= MAX_LINK;
        let whole = self.record.as_ref().map(Record::whole);
        let link = self.link(&self.text, whole.as_deref());
        if fits(&link) {
            return Sending { link, paste: None };
        }
        // A text of 2,000 characters may not fit alone when it is written in an alphabet that takes nine for each one.
        if !fits(&self.link(&self.text, self.record.as_ref().map(|record| record.head.as_str()))) {
            let record = whole.as_ref().map(|_| PASTE_HERE);
            return Sending { link: self.link(PASTE_TEXT_HERE, record), paste: Some(self.text()) };
        }
        let short = self.record.as_ref().map(|record| record.short(|short| fits(&self.link(&self.text, Some(short)))));
        Sending { link: self.link(&self.text, short.as_deref()), paste: whole }
    }

    /// The report as text, to send it in another way.
    pub fn text(&self) -> String {
        match &self.record {
            Some(record) => format!("{}\n\n```text\n{}```\n", self.text, record.whole()),
            None => format!("{}\n", self.text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000_000;

    fn line(ago_s: u64, rest: &str) -> Line {
        Line::parse(&format!("{} {rest}", NOW - ago_s * 1000)).unwrap()
    }

    fn report(text: &str, lines: &[Line]) -> Report {
        Report { kind: Kind::Problem, text: text.into(), record: Some(Record::of(lines, NOW, "macos 26 aarch64")) }
    }

    #[test]
    fn times_count_back_and_no_hour_of_the_day_shows() {
        let whole = Record::of(&[line(90_061, "crash signal=SIGSEGV when=1799999940000"), line(5, "state tool=proxy")], NOW, "macos 26").whole();
        assert!(whole.contains("-25:01:01 crash signal=SIGSEGV when=-0:01:00\n-0:00:05 state tool=proxy\n"), "{whole}");
        assert!(!whole.contains("17999") && !whole.contains("18000"));
    }

    #[test]
    fn after_a_day_only_what_went_wrong_stays() {
        let day = 24 * 60 * 60;
        let whole = Record::of(&[line(9 * day, "fail op=a"), line(2 * day, "ok op=b"), line(2 * day, "fail op=c"), line(60, "ok op=d")], NOW, "x").whole();
        assert!(whole.contains("op=c") && whole.contains("op=d") && !whole.contains("op=a") && !whole.contains("op=b"));
    }

    #[test]
    fn a_short_report_goes_whole_in_the_link() {
        let sending = report("It closed", &[line(3, "fail op=setTheme code=saveFailed")]).sending(usize::MAX);
        assert_eq!(sending.paste, None);
        assert!(sending.link.starts_with("https://github.com/rendis/lazy-worker/issues/new?template=problem.yml&title=%5BProblem%5D%20It%20closed&text=It%20closed&record="));
        assert!(sending.link.contains("saveFailed"));
        assert!(crate::platform::web_page::openable(&sending.link));
    }

    #[test]
    fn a_long_record_leaves_the_newest_trouble_in_the_link_and_the_rest_to_paste() {
        let mut lines: Vec<Line> = (0..500).rev().map(|at| line(100 + at, &format!("fail op=getStatuses code=workerUnavailable{at}"))).collect();
        lines.extend([line(9, "do op=startMeetingRecording id=9"), line(5, "crash program=lazy-worker signal=SIGSEGV")]);
        let report = report("Se cerró sola al grabar", &lines);
        let sending = report.sending(usize::MAX);
        assert!(length_behind_sign_in(&sending.link) <= MAX_LINK);
        assert!(sending.link.contains("SIGSEGV") && sending.link.contains("startMeetingRecording") && !sending.link.contains("workerUnavailable499"));
        assert!(sending.paste.unwrap().contains("workerUnavailable499"));
    }

    #[test]
    fn a_text_that_does_not_fit_goes_on_the_clipboard() {
        let report = report(&"録".repeat(MAX_TEXT), &[line(3, "fail op=setTheme")]);
        let sending = report.sending(usize::MAX);
        assert!(length_behind_sign_in(&sending.link) <= MAX_LINK);
        assert!(sending.paste.is_some_and(|paste| paste.contains("録") && paste.contains("setTheme")));
    }

    #[test]
    fn a_crash_stays_in_the_record_however_much_fails_after_it() {
        let mut lines = vec![line(89_999, "crash program=lazy-worker signal=SIGSEGV"), line(89_999, "frame in=app offset=9000")];
        lines.extend((0..5_000).rev().map(|at| line(at * 10, &format!("fail op=getStatuses code=linkDown at={at}"))));
        let whole = Record::of(&lines, NOW, "macos 26").whole();
        assert!(whole.len() <= MAX_RECORD + 200);
        assert!(whole.contains("signal=SIGSEGV") && whole.contains("offset=9000") && whole.contains(" at=0\n") && !whole.contains(" at=4999\n"));
    }

    #[test]
    fn a_link_is_never_longer_than_the_system_takes() {
        let lines: Vec<Line> = (0..40).rev().map(|at| line(at, "fail op=getStatuses code=workerUnavailable")).collect();
        let report = report("It closed", &lines);
        assert!(report.sending(usize::MAX).link.len() > 2_000);
        let short = report.sending(2_000);
        assert!(short.link.len() <= 2_000 && short.link.contains("workerUnavailable") && short.paste.is_some());
    }

    #[test]
    fn without_the_record_nothing_of_it_goes() {
        let sending = Report { kind: Kind::Idea, text: "A darker theme".into(), record: None }.sending(usize::MAX);
        assert!(!sending.link.contains("record") && sending.paste.is_none() && sending.link.contains("template=idea.yml"));
    }
}
