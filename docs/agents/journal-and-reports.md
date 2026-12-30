# Journal and reports

Rules for `src-tauri/src/journal.rs`, `src-tauri/src/journal/`, `src/app/report.ts` and `src/bridge/native/faults.ts`, and for **every new module, helper, window or background task**: what it does has to reach the report that a person sends from **Settings › About**.

The journal keeps what the app did for 7 days at most, on the device. A person reads it and decides to include it in a report.

## What arrives by itself

- **Every `Request`.** `dispatch` writes its name, where it ran, how long it took and its error code. A crash inside it says which one was running. Reads leave a line only when they fail or are slow.
- **Every panic** of the app, on any thread, with its place in the source.
- **A crash of the app** on macOS, with its frames. On Windows and Ubuntu the next run says only that the one before did not close, and what it was doing.
- **Every error that a page did not catch**, in each window whose script imports `src/bridge/desktop.ts`.

## What you add

| When you add… | Do this |
| --- | --- |
| Code that can fail | Give the cause: `map_err(journal::because("code"))`, `map_err(journal::because_io("code"))` for an `io::Error`, and `ok_or_else(journal::missing("code"))`. `map_err(\|_\| "code")` is only for a code that already says what failed, such as `badRequest`. |
| Work that no `Request` starts (a thread, a timer, a capture, a link) | Write `journal::event` when it starts to fail, stops or changes state. Nothing else sees it. |
| Something that repeats | Use `journal::event_paced`. The same line in a minute is counted, not written again. |
| A new kind of line that means trouble | Add it to `is_trouble` in `journal/report.rs`. A line that is not there leaves the report after a day. |
| A tool (`ToolId`) | Add its mode to `Tools::modes` in `main.rs`, so its changes of state are written. |
| A native helper | Add its name to `PROGRAMS` in `platform/macos/crash_reports.rs`, so its crash is read. Its failures reach the app as fixed codes. |
| A window | Add its label to `page::window`. |
| An answer that is a state and not a failure, such as `meetingsLocked` | Keep it out: do not use `because` for it. |

## What never enters

The app tells people that the record holds nothing of theirs, and the code has to keep that true.

- **Fixed words and numbers only.** A `Detail` takes a `&'static str` or a number, and a word is written only when it is in memory of the program that never changes (`platform::in_program`). Anything else comes out as `withheld`. Never add a way to give it a `String`, and never loosen that check.
- **A value of yours becomes a word through a `match`,** as `meetings/capture/losses.rs` does with its reasons.
- **No number that speaks of the person:** a count of their files, a port of theirs, the length of a text. Durations, error numbers and our own counters are fine.
- **Nothing sends it.** The person opens the issue, which is public, and the switch to include the record starts off each time.

`journal/report.rs` fills in the fields of `.github/ISSUE_TEMPLATE/` by their `id`. Change both together.

## Prove it

Make the new code fail on purpose in a development copy, open **Report a problem or an idea › See what it says**, and try to say what failed, and where, from the record alone. If you cannot, a cause or an event is missing. Use an invented name and path while you do it, and check that neither is there.

## Read a report

Start from the last lines. The times count back from the report.

- `do` starts an operation. `ok`, `fail` and `slow` end it.
- `fault` says where in the source something failed, and why.
- `state` is a change of a tool. `meeting`, `loss`, `link` and `engine` come from work that runs by itself.
- `page` is an error of a window.
- `cut` says that the run before did not close, and what it was doing.
- `panic` and `crash` say what ended a run. `frame` lines follow a crash, the last call first.

An `offset` of a `frame in=app` turns into the name of the function with `atos -o <program> -l 0x100000000 <0x100000000 + offset>`, on the program of that version.
