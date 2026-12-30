//! The recorder with the fake audio of the platform: a replay of two recordings through the canceller into the
//! stream, the question of the detector, the automatic start, the closed lid, and a helper that ends.

use super::*;
use crate::meetings::{capture::Speaker, model::Filter};
use crate::platform::{
    fake::{self, wav, wav_samples},
    AudioProcess, SAMPLE_RATE,
};
use std::{path::PathBuf, sync::mpsc::Receiver};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct TestHost {
    asked: Mutex<Vec<String>>,
    kinds: Mutex<Vec<Kind>>,
    withdrawn: Mutex<usize>,
    warnings: Mutex<Vec<Code>>,
}

impl Host for TestHost {
    fn ask(&self, offer: &Offer) {
        self.asked.lock().unwrap().push(offer.app.name.to_owned());
        self.kinds.lock().unwrap().push(offer.kind);
    }
    fn withdraw(&self) {
        *self.withdrawn.lock().unwrap() += 1;
    }
    fn warn(&self, code: Code) {
        self.warnings.lock().unwrap().push(code);
    }
}

struct Fixture {
    recorder: Arc<Recorder>,
    host: Arc<TestHost>,
    vault: Arc<Vault>,
    audio: Arc<fake::MeetingAudio>,
    stream: Stream,
    _folder: Folder,
}

/// Settings of a person who chose to be asked. By default a call is recorded by itself after a count.
fn asking() -> Settings {
    Settings { on_start: super::super::settings::OnStart::Ask, ..Settings::default() }
}

fn fixture(audio: fake::MeetingAudio, settings: Settings) -> Fixture {
    let folder = Folder(crate::test_support::fresh_path("lw-recorder"));
    let system = fake::system();
    let vault = Arc::new(Vault::new(folder.0.join("meetings"), system.secrets, system.verification, system.session_activity));
    let audio = Arc::new(audio);
    let recorder = Recorder::new(audio.clone(), vault.clone());
    let host = Arc::new(TestHost::default());
    recorder.set_host(host.clone());
    recorder.set_settings(Arc::new(move || settings.clone()));
    let (sink, frames) = sync_channel(capture::QUEUE);
    recorder.set_consumer(Arc::new(move |_, _| Ok(sink.clone())));
    Fixture { recorder, host, vault, audio, stream: Stream { frames, ..Stream::default() }, _folder: folder }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + crate::test_support::WAIT_BOUND;
    while !done() {
        assert!(Instant::now() < until, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn process(app: &str, input: bool) -> AudioProcess {
    AudioProcess { pid: 7, app: app.into(), input, output: true, call: false, call_ids: Vec::new() }
}

/// Noise with a slow envelope: something an echo canceller can learn from.
fn voice(seconds: usize, seed: u32) -> Vec<f32> {
    let mut state = seed;
    (0..seconds * SAMPLE_RATE as usize)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 8) as f32 / 8_388_608.0 - 1.0;
            noise * (0.5 + 0.5 * (i as f32 / SAMPLE_RATE as f32 * 3.0).sin().abs()) * 0.3
        })
        .collect()
}

fn energy(samples: &[f32]) -> f32 {
    samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len().max(1) as f32
}

/// What the stream gave so far, by speaker, with every other signal in order.
struct Stream {
    frames: Receiver<Signal>,
    you: Vec<f32>,
    others: Vec<f32>,
    others_ms: u64,
    /// Some sound of the microphone was of the person alone.
    personal: bool,
    rest: Vec<Signal>,
    ended: bool,
}

impl Default for Stream {
    fn default() -> Self {
        Self { frames: sync_channel(1).1, you: Vec::new(), others: Vec::new(), others_ms: 0, personal: false, rest: Vec::new(), ended: false }
    }
}

impl Stream {
    /// Reads signals until `done` is true, or until the stream ends.
    fn pump(&mut self, done: impl Fn(&Stream) -> bool) {
        while !self.ended && !done(self) {
            match self.frames.recv_timeout(crate::test_support::WAIT_BOUND).expect("the stream goes on") {
                Signal::Audio(frame) if frame.speaker == Speaker::You => {
                    self.personal |= frame.personal;
                    self.you.extend(frame.samples);
                }
                Signal::Audio(frame) => {
                    self.others_ms = frame.start_ms + frame.samples.len() as u64 * 1000 / u64::from(SAMPLE_RATE);
                    self.others.extend(frame.samples);
                }
                signal => {
                    self.ended |= matches!(signal, Signal::Ended { .. });
                    self.rest.push(signal);
                }
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn a_replayed_call_comes_out_aligned_without_the_echo_and_the_meeting_is_kept() {
    // The recordings come as WAV files in memory, through the fake replay.
    let meeting = wav_samples(&wav(&voice(8, 5)));
    let delay = (SAMPLE_RATE / 8) as usize;
    let microphone: Vec<f32> = (0..meeting.len()).map(|i| if i >= delay { meeting[i - delay] * 0.5 } else { 0.0 }).collect();
    let route = Route { built_in_microphone: true, ..Route::default() };
    let mut fixture = fixture(fake::MeetingAudio::replay(&microphone, &meeting, route, 20, 1_000_000_000), Settings::default());

    let recording = fixture.recorder.start(Source::Everything, None).unwrap();
    assert!(fixture.recorder.recording().is_some_and(|current| current.id == recording.id));
    // The meeting exists in the vault from the first moment.
    assert_eq!(fixture.vault.list(&Filter::default()).unwrap().meetings.len(), 1);

    fixture.stream.pump(|stream| stream.others_ms >= 7_800);
    fixture.recorder.stop();
    fixture.stream.pump(|_| false);
    let stream = &fixture.stream;
    assert!(matches!(stream.rest.last(), Some(Signal::Ended { .. })));
    // Both channels are in step and as long as the replay.
    assert_eq!(stream.you.len(), stream.others.len());
    // The stop came after 7.8 s of 8 s were through.
    assert!(stream.others.len() >= 7 * SAMPLE_RATE as usize, "{} of {}", stream.others.len(), meeting.len());
    // The meeting is as it came. The microphone lost its echo.
    assert_eq!(&stream.others[..16_000], &meeting[..16_000]);
    let from = 4 * SAMPLE_RATE as usize;
    let reduction = 10.0 * (energy(&microphone[from..stream.you.len()]) / energy(&stream.you[from..]).max(1e-12)).log10();
    assert!(reduction > 15.0, "echo reduced by {reduction:.1} dB");

    wait_for("the recording to end", || fixture.recorder.recording().is_none());
    let commands = fixture.audio.commands.all();
    assert_eq!(commands.first(), Some(&Command::Capture(Source::Everything)));
    assert_eq!(commands.last(), Some(&Command::Stop));
    let items = fixture.vault.list(&Filter::default()).unwrap().meetings;
    assert_eq!((items.len(), items[0].id.as_str()), (1, recording.id.as_str()));
    assert!(fixture.host.warnings.lock().unwrap().is_empty());
}

#[test]
fn grabar_asks_for_the_microphone_from_the_app_once_before_the_helper_starts() {
    use crate::platform::MicrophoneAccess;
    let route = Route { headphones: true, ..Route::default() };
    let fixture = fixture(fake::MeetingAudio::replay(&[0.0; 16_000], &[0.0; 16_000], route, 20, 1_000_000_000), Settings::default());
    *fixture.audio.microphone.lock().unwrap() = MicrophoneAccess::NotAsked;
    fixture.recorder.start(Source::Everything, None).unwrap();
    assert_eq!(fixture.audio.asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(fixture.audio.microphone_access(), MicrophoneAccess::Allowed);
    // Already allowed (or refused): the person is not asked again.
    fixture.recorder.stop();
    wait_for("the recording to end", || fixture.recorder.recording().is_none());
    fixture.recorder.start(Source::Everything, None).unwrap();
    assert_eq!(fixture.audio.asked.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn detection_asks_once_for_a_program_that_listens_and_never_for_a_video() {
    let audio = fake::MeetingAudio::scripted(vec![
        // A video in Chrome only plays. Nobody asks.
        Message::Event(Event::Processes(vec![process("com.google.Chrome", false)])),
        Message::Event(Event::Processes(vec![process("com.google.Chrome", false), process("us.zoom.xos", true)])),
        Message::Event(Event::Processes(vec![process("us.zoom.xos", true)])),
    ]);
    let fixture = fixture(audio, asking());
    fixture.recorder.set_detecting(true);
    wait_for("the question", || !fixture.host.asked.lock().unwrap().is_empty());
    thread::sleep(Duration::from_millis(100));
    assert_eq!(*fixture.host.asked.lock().unwrap(), vec!["Zoom".to_owned()]);
    assert!(fixture.recorder.recording().is_none(), "nothing records before the answer");

    // "Ahora no" records nothing and takes the question away.
    fixture.recorder.answer(false);
    wait_for("the question to go", || *fixture.host.withdrawn.lock().unwrap() > 0);
    assert!(fixture.recorder.recording().is_none());
    assert!(fixture.audio.commands.all().is_empty());
}

#[test]
fn a_call_that_runs_before_detection_turns_on_is_asked_about() {
    // The preparation page read the programs, so the session is up and the helper will not send this list again.
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("us.zoom.xos", true)]))]);
    let fixture = fixture(audio, asking());
    fixture.recorder.with_sources(|sources| {
        assert_eq!(sources.len(), 1);
        fixture.recorder.set_detecting(true);
    });
    wait_for("the question", || !fixture.host.asked.lock().unwrap().is_empty());
    assert_eq!(*fixture.host.asked.lock().unwrap(), vec!["Zoom".to_owned()]);
}

#[test]
fn grabar_starts_the_recording_of_the_program_that_asked() {
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("com.google.Chrome.helper", true)]))]);
    let fixture = fixture(audio, asking());
    fixture.recorder.set_detecting(true);
    wait_for("the question", || !fixture.host.asked.lock().unwrap().is_empty());
    assert_eq!(*fixture.host.asked.lock().unwrap(), vec!["Chrome".to_owned()]);
    fixture.recorder.answer(true);
    wait_for("the recording", || fixture.recorder.recording().is_some());
    wait_for("the capture", || !fixture.audio.commands.all().is_empty());
    let chrome = detect::KNOWN.iter().find(|known| known.key == "chrome").unwrap();
    assert_eq!(fixture.audio.commands.all(), vec![Command::Capture(Source::Apps(chrome.ids()))]);
    let item = fixture.vault.list(&Filter::default()).unwrap().meetings.remove(0);
    assert_eq!(item.app.as_deref(), Some("chrome"));
}

#[test]
fn only_an_explicit_choice_records_everything() {
    let teams = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("com.microsoft.teams2", true), process("com.apple.Music", false)]))]);
    let fixture_teams = fixture(teams, asking());
    let recording = fixture_teams.recorder.start_manual("teams").unwrap();
    assert_eq!((recording.app, recording.browser), (Some("Microsoft Teams"), false));
    let ids = detect::KNOWN.iter().find(|known| known.key == "teams").unwrap().ids();
    wait_for("the capture", || !fixture_teams.audio.commands.all().is_empty());
    assert_eq!(fixture_teams.audio.commands.all(), vec![Command::Capture(Source::Apps(ids))]);
    assert_eq!(fixture_teams.vault.list(&Filter::default()).unwrap().meetings.remove(0).app.as_deref(), Some("teams"));

    let several = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("us.zoom.xos", true), process("com.microsoft.teams2", true)]))]);
    let fixture_several = fixture(several, Settings { shared_screens: true, propose_names: true, ..asking() });
    // Multiple probes share the detector's one scripted platform session.
    fixture_several.recorder.set_detecting(true);
    assert_eq!(fixture_several.recorder.sources().len(), 2);
    assert_eq!(fixture_several.recorder.start_manual("unknown").unwrap_err(), "meetingSourceUnavailable");
    assert_eq!(fixture_several.recorder.start_manual("chrome").unwrap_err(), "meetingSourceUnavailable");
    assert!(fixture_several.audio.commands.all().is_empty());
    let recording = fixture_several.recorder.start_manual("everything").unwrap();
    assert_eq!(recording.app, None);
    assert!(fixture_several.recorder.watching().is_none(), "all audio cannot read any window");
    wait_for("the capture", || !fixture_several.audio.commands.all().is_empty());
    assert_eq!(fixture_several.audio.commands.all(), vec![Command::Capture(Source::Everything)]);
    fixture_several.recorder.set_detecting(false);
    fixture_several.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    fixture_teams.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
}

#[test]
fn a_recording_that_the_person_starts_takes_the_place_of_the_count() {
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("us.zoom.xos", true)]))]);
    let f = fixture(audio, Settings::default());
    f.recorder.set_detecting(true);
    wait_for("the count", || !f.audio.commands.all().is_empty());
    let recording = f.recorder.start_manual("microphone").unwrap();
    wait_for("the capture of the person", || f.audio.commands.all().last() == Some(&Command::Capture(Source::Microphone(None))));
    // The count is over, and its time does not start a second recording.
    thread::sleep(COUNTDOWN + Duration::from_millis(400));
    assert_eq!(f.recorder.recording().map(|now| now.id), Some(recording.id));
    assert!(f.recorder.prompt().is_none());
    assert_eq!(f.vault.list(&Filter::default()).unwrap().meetings.len(), 1);
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
}

#[test]
fn a_count_that_ends_while_the_recording_of_the_person_starts_leaves_it_alone() {
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("us.zoom.xos", true)]))]);
    let f = fixture(audio, Settings::default());
    f.recorder.set_detecting(true);
    wait_for("the count", || !f.audio.commands.all().is_empty());
    // `start` in two steps, with the end of the count between them.
    f.recorder.prepare(&Source::Microphone(None), None, None).unwrap();
    let recording = f.recorder.recording().unwrap();
    thread::sleep(COUNTDOWN + Duration::from_millis(400));
    assert_eq!(f.recorder.recording().map(|now| now.id), Some(recording.id.clone()));
    f.recorder.send(Control::Capture);
    wait_for("the capture of the person", || f.audio.commands.all().last() == Some(&Command::Capture(Source::Microphone(None))));
    assert_eq!(f.recorder.recording().map(|now| now.id), Some(recording.id));
    assert!(f.recorder.prompt().is_none() && f.recorder.held().is_empty());
    assert_eq!(f.vault.list(&Filter::default()).unwrap().meetings.len(), 1);
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
}

#[test]
fn grabar_automaticamente_records_without_asking() {
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("us.zoom.xos", true)]))]);
    let settings = Settings { on_start: OnStart::Record, ..Settings::default() };
    let fixture = fixture(audio, settings);
    fixture.recorder.set_detecting(true);
    // The count is shown, and it hears the call from its first moment.
    wait_for("the count", || fixture.recorder.prompt().is_some_and(|prompt| prompt.kind == Kind::Count && prompt.app == "Zoom" && prompt.left_ms <= prompt.total_ms));
    wait_for("the capture", || !fixture.audio.commands.all().is_empty());
    assert!(fixture.recorder.recording().is_none(), "nothing is written before the count is over");
    wait_for("the recording", || fixture.recorder.recording().is_some());
    assert_eq!(*fixture.host.kinds.lock().unwrap(), [Kind::Count]);
    assert_eq!(fixture.audio.commands.all().len(), 1, "the capture of the count goes on");
}

#[test]
fn detection_opens_another_session_when_the_helper_ends_and_asks_about_the_call_that_runs() {
    let audio = fake::MeetingAudio::scripted(vec![Message::Ended]);
    audio.next.lock().unwrap().push_back(vec![Message::Event(Event::Processes(vec![process("us.zoom.xos", true)]))]);
    let fixture = fixture(audio, asking());
    fixture.recorder.set_detecting(true);
    wait_for("the question", || !fixture.host.asked.lock().unwrap().is_empty());
    assert!(fixture.recorder.detecting());
    assert_eq!(fixture.recorder.error(), None, "one failure that is over is not told");
    assert!(fixture.host.warnings.lock().unwrap().is_empty());
}

#[test]
fn a_recording_that_the_helper_cuts_is_told_and_its_call_is_recorded_again() {
    let zoom = || Message::Event(Event::Processes(vec![process("us.zoom.xos", true)]));
    let audio = fake::MeetingAudio::scripted(vec![zoom()]);
    audio.next.lock().unwrap().push_back(vec![zoom()]);
    let fixture = fixture(audio, Settings::default());
    fixture.recorder.set_detecting(true);
    wait_for("the recording", || fixture.recorder.recording().is_some());
    let first = fixture.recorder.recording().unwrap().id;
    fixture.audio.later.lock().unwrap().push_back(Message::Ended);
    wait_for("the second recording", || fixture.recorder.recording().is_some_and(|recording| recording.id != first));
    assert_eq!(*fixture.host.warnings.lock().unwrap(), ["meetingAudioFailed"]);
    assert_eq!(fixture.vault.list(&Filter::default()).unwrap().meetings.len(), 2, "what was heard before the cut is kept");
}

#[test]
fn detection_that_keeps_failing_is_told_once_goes_on_trying_and_stops_when_turned_off() {
    // No session opens after the first one.
    let fixture = fixture(fake::MeetingAudio::scripted(vec![Message::Ended]), asking());
    let opens = || fixture.audio.opens.load(std::sync::atomic::Ordering::SeqCst);
    fixture.recorder.set_detecting(true);
    wait_for("more tries than the one that is told", || opens() > REOPEN_TOLD + 2);
    assert!(fixture.recorder.detecting());
    assert_eq!(fixture.recorder.error(), Some("meetingAudioFailed"));
    assert_eq!(*fixture.host.warnings.lock().unwrap(), ["meetingAudioFailed"]);
    fixture.recorder.set_detecting(false);
    wait_for("the thread to go", || fixture.recorder.control.lock().unwrap().is_none());
    // A try that was already on its way may still end.
    thread::sleep(Duration::from_millis(100));
    let tried = opens();
    thread::sleep(Duration::from_millis(200));
    assert_eq!(opens(), tried, "nothing tries again once it is off");
}

#[test]
fn a_recording_starts_with_detection_off_and_ends_when_the_helper_ends() {
    let route = Route { lid_closed: true, built_in_microphone: true, ..Route::default() };
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Route(route)), Message::Ended]);
    let mut fixture = fixture(audio, Settings::default());
    assert!(!fixture.recorder.detecting());
    fixture.recorder.start(Source::Everything, None).unwrap();
    fixture.stream.pump(|_| false);
    assert!(matches!(fixture.stream.rest.last(), Some(Signal::Ended { .. })));
    wait_for("the recording to end", || fixture.recorder.recording().is_none());
    assert_eq!(fixture.recorder.error(), Some("meetingAudioFailed"));
    // The lid was closed with the built-in microphone: the person was told.
    assert!(fixture.host.warnings.lock().unwrap().contains(&WARN_MICROPHONE_CUT));
    // The thread is gone, so a new recording starts a new session.
    wait_for("the thread to go", || fixture.recorder.control.lock().unwrap().is_none());
}

#[test]
fn the_lid_note_goes_once_the_recording_hears_another_microphone() {
    // At the start the route is the default input, the built-in one under a closed lid; then the recording opens the
    // input of the meeting program (an iPhone), and the note is no longer true.
    let cut = Route { lid_closed: true, built_in_microphone: true, ..Route::default() };
    let phone = Route { built_in_microphone: false, ..cut };
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Route(cut)), Message::Event(Event::Route(phone))]);
    let fixture = fixture(audio, Settings::default());
    fixture.recorder.start(Source::Everything, None).unwrap();
    wait_for("the note", || fixture.host.warnings.lock().unwrap().contains(&WARN_MICROPHONE_CUT));
    wait_for("the note to go", || fixture.recorder.recording().is_some_and(|recording| recording.warning.is_none()));
}

#[test]
fn a_recording_ends_once_the_call_window_has_been_gone_for_the_grace_time() {
    let fixture = fixture(fake::MeetingAudio::default(), Settings::default());
    let id = fixture.recorder.start(Source::Everything, None).unwrap().id;
    let closed = || fixture.recorder.shared.lock().unwrap().recording.as_ref().and_then(|active| active.call_closed);
    // No call window was seen yet: a recording before the call opens never ends for it.
    fixture.recorder.call_window(&id, false, Vec::new());
    assert!(closed().is_none());
    fixture.recorder.call_window(&id, true, Vec::new());
    fixture.recorder.call_window("other", false, Vec::new());
    assert!(closed().is_none(), "another meeting's window changes nothing");
    fixture.recorder.call_window(&id, false, Vec::new());
    let since = closed().expect("the window went");
    // It comes back (a window that was moved to another space): the call goes on.
    fixture.recorder.call_window(&id, true, Vec::new());
    assert!(closed().is_none());
    fixture.recorder.call_window(&id, false, Vec::new());
    assert!(closed().is_some_and(|again| again >= since));
    // The grace time has passed, whatever audio the program keeps.
    fixture.recorder.shared.lock().unwrap().recording.as_mut().unwrap().call_closed = Instant::now().checked_sub(END_GRACE);
    wait_for("the end", || fixture.recorder.recording().is_none());
    assert!(fixture.audio.commands.all().contains(&Command::Stop));
}

#[test]
fn a_second_recording_is_refused_and_a_pause_keeps_the_meeting_open() {
    let fixture = fixture(fake::MeetingAudio::default(), Settings::default());
    fixture.recorder.start(Source::Everything, None).unwrap();
    assert_eq!(fixture.recorder.start(Source::Everything, None).unwrap_err(), BUSY);
    fixture.recorder.pause(true).unwrap();
    wait_for("the pause", || fixture.recorder.recording().is_some_and(|recording| recording.paused));
    fixture.recorder.pause(false).unwrap();
    wait_for("the resume", || fixture.recorder.recording().is_some_and(|recording| !recording.paused));
    fixture.recorder.stop();
    wait_for("the end", || fixture.recorder.recording().is_none());
    assert_eq!(fixture.audio.commands.all(), vec![Command::Capture(Source::Everything), Command::Stop, Command::Capture(Source::Everything), Command::Stop]);
}

#[test]
fn a_device_that_cannot_open_audio_ends_the_recording_and_keeps_no_empty_meeting() {
    // `fake::MeetingAudio` opens once. The second open fails, as a missing helper does.
    let audio = fake::MeetingAudio::default();
    drop(audio.open());
    let fixture = fixture(audio, Settings::default());
    fixture.recorder.start(Source::Everything, None).unwrap();
    wait_for("the failure", || fixture.recorder.recording().is_none());
    assert_eq!(fixture.recorder.error(), Some("meetingAudioFailed"));
    // The empty meeting goes right after the recording ends, so the library is read once it has.
    wait_for("the empty meeting to go", || fixture.vault.list(&Filter::default()).unwrap().meetings.is_empty());
}

#[test]
fn a_playing_program_with_an_exact_zero_channel_is_reported_once_and_sound_takes_the_report_back() {
    let start = Instant::now();
    let mut hearing = Hearing::new(start);
    let later = |seconds| start + Duration::from_secs(seconds);
    assert!(!hearing.silent(later(19), true), "too early");
    assert!(!hearing.silent(later(30), false), "the program plays nothing, so nothing is wrong");
    assert!(hearing.silent(later(30), true));
    assert!(!hearing.silent(later(31), true), "once");
    assert!(!hearing.hear(&[0.0; 160]), "zeros are no sound");
    assert!(hearing.hear(&[0.0, 0.02]), "the first sound after the report clears it");
    assert!(!hearing.hear(&[0.5]));
    let mut quiet_then_loud = Hearing::new(start);
    assert!(!quiet_then_loud.hear(&[0.3]), "sound before the report needs no clearing");
    assert!(!quiet_then_loud.silent(later(60), true), "a channel that was heard is never silent");
}

#[test]
fn the_level_follows_the_loudness_of_each_channel_and_reaches_the_views_at_its_pace() {
    assert_eq!(loudness(&[]), 0.0);
    assert_eq!(loudness(&[0.0; 160]), 0.0);
    // -10 dBFS and louder is full; -60 dBFS and quieter is nothing; -35 dBFS is half.
    assert_eq!(loudness(&[0.5; 160]), 1.0);
    assert_eq!(loudness(&[0.0005; 160]), 0.0);
    assert!((loudness(&[10f32.powf(-35.0 / 20.0); 160]) - 0.5).abs() < 0.01);

    let start = Instant::now();
    let mut meter = Meter::new(start);
    assert_eq!(meter.hear(Channel::Microphone, &[0.5; 160], start), None, "too soon");
    assert_eq!(meter.hear(Channel::Meeting, &[0.0; 160], start + LEVEL_EVERY / 2), None);
    let level = meter.hear(Channel::Meeting, &[0.0; 160], start + LEVEL_EVERY).expect("time to send");
    assert_eq!(level, Level { you: 1.0, others: 0.0 }, "the loudest since the last one");
    let level = meter.hear(Channel::Microphone, &[0.0; 160], start + LEVEL_EVERY * 2).expect("time to send");
    assert_eq!(level, Level::default(), "the peak starts again");
}

#[test]
fn an_audio_only_program_never_offers_or_opens_a_window() {
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("com.tinyspeck.slackmacgap", true)]))]);
    let f = fixture(audio, Settings { shared_screens: true, propose_names: true, ..asking() });
    f.recorder.set_detecting(true);
    let offered = f.recorder.sources();
    assert_eq!(offered.len(), 1);
    assert!(!offered[0].shares);
    f.recorder.start_manual("slack").unwrap();
    assert!(f.recorder.watching().is_none());
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
}

#[test]
fn microphone_only_stays_local_on_resume_and_never_watches_windows() {
    let f = fixture(fake::MeetingAudio::default(), Settings::default());
    let active = f.recorder.start_manual("microphone").unwrap();
    assert!(active.microphone_only && !active.partial && f.recorder.watching().is_none());
    f.recorder.pause(true).unwrap();
    f.recorder.pause(false).unwrap();
    wait_for("the resume", || f.audio.commands.all().len() >= 3);
    let mic = Command::Capture(Source::Microphone(None));
    assert_eq!(f.audio.commands.all(), [mic.clone(), Command::Stop, mic]);
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
}

#[test]
fn missing_models_denied_permission_or_voice_enrollment_do_not_leave_phantom_meetings() {
    let f = fixture(fake::MeetingAudio::default(), Settings::default());
    f.recorder.set_preflight(Arc::new(|| Err("meetingsModelsMissing")));
    assert_eq!(f.recorder.start_manual("microphone").unwrap_err(), "meetingsModelsMissing");
    let id = f.recorder.create_notes().unwrap();
    assert!(f.vault.read(&id).unwrap().segments.is_empty());
    f.recorder.set_preflight(Arc::new(|| Ok(())));
    let guard = f.recorder.microphone.acquire().unwrap();
    assert_eq!(f.recorder.start_manual("everything").unwrap_err(), BUSY);
    drop(guard);
    *f.audio.microphone.lock().unwrap() = crate::platform::MicrophoneAccess::Denied;
    assert_eq!(f.recorder.start_manual("microphone").unwrap_err(), "meetingsMicrophoneDenied");
    assert_eq!(f.vault.list(&Filter::default()).unwrap().meetings.len(), 1);
    assert!(f.audio.commands.all().is_empty());
}

#[test]
fn a_short_loss_is_kept_without_a_word_and_the_writer_ends_after_the_meeting_is_sealed() {
    let f = fixture(fake::MeetingAudio::replay(&voice(2, 7), &[], Route::default(), 20, 1_000_000_000), Settings::default());
    let (told, sealed) = std::sync::mpsc::channel();
    let vault = f.vault.clone();
    f.recorder.set_consumer(Arc::new(move |meeting, losses| {
        losses.record(Reason::Capture, 100, 2_100);
        let (sink, signals) = sync_channel(4096);
        let (told, vault, meeting) = (told.clone(), vault.clone(), meeting.to_owned());
        // It waits for each signal with the vault in its hands: an end that comes before the meeting is sealed finds nothing there.
        std::thread::spawn(move || loop {
            let mut over = false;
            let _ = vault.edit_meta(&meeting, |meta| loop {
                match signals.recv_timeout(Duration::from_millis(50)) {
                    Ok(Signal::Ended { .. }) => {
                        let _ = told.send(meta.losses.len());
                        return over = true;
                    }
                    Ok(_) => {}
                    Err(error) => return over = error == std::sync::mpsc::RecvTimeoutError::Disconnected,
                }
            });
            if over {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        });
        Ok(sink)
    }));
    f.recorder.start_manual("microphone").unwrap();
    wait_for("the loss", || f.recorder.recording().is_some_and(|r| r.first_loss_ms == Some(100)));
    assert!(!f.recorder.recording().unwrap().partial);
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    assert_eq!(sealed.recv_timeout(crate::test_support::WAIT_BOUND).unwrap(), 1, "the losses and the length are sealed before the writer ends");
    assert!(!f.host.warnings.lock().unwrap().contains(&"meetingIncomplete"));
}

#[test]
fn a_stalled_capture_queue_marks_live_and_encrypted_history() {
    // More than the 30 s that are worth saying.
    let audio = fake::MeetingAudio::replay(&voice(40, 7), &[], Route::default(), 20, 1_000_000_000);
    let f = fixture(audio, Settings::default());
    // A real bounded channel whose reader never consumes a frame.
    let (sink, _unread) = sync_channel(0);
    f.recorder.set_consumer(Arc::new(move |_, _| Ok(sink.clone())));
    let active = f.recorder.start_manual("microphone").unwrap();
    wait_for("partial", || f.recorder.recording().is_some_and(|r| r.partial));
    assert!(f.recorder.recording().unwrap().first_loss_ms.is_some());
    wait_for("the warning", || f.host.warnings.lock().unwrap().contains(&"meetingIncomplete"));
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    wait_for("the writer to finish", || f.recorder.control.lock().unwrap().is_none());
    f.vault.lock();
    f.vault.unlock(false).unwrap();
    let spans = f.vault.read(&active.id).unwrap().losses;
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].reason, Reason::Queue);
    assert!(spans[0].end_ms > spans[0].start_ms);
}

#[test]
fn a_disconnected_reader_keeps_the_gap_and_the_dropped_frame_separate() {
    let (sink, incoming) = sync_channel(1);
    drop(incoming);
    let losses = Losses::default();
    Engine::emit(&sink, &losses, vec![
        Signal::Gap { speaker: Speaker::You, start_ms: 150, ms: 500 },
        Signal::Audio(capture::Frame { speaker: Speaker::You, start_ms: 650, personal: false, samples: vec![0.1; 320] }),
    ]);
    let spans = losses.snapshot();
    assert_eq!((spans[0].reason, spans[0].start_ms, spans[0].end_ms), (Reason::Capture, 150, 650));
    assert_eq!((spans[1].reason, spans[1].start_ms, spans[1].end_ms), (Reason::Queue, 650, 670));
}

#[test]
fn a_failed_microphone_marks_the_interval_while_playback_continues() {
    let f = fixture(fake::MeetingAudio::scripted(vec![
        Message::Event(Event::Failed(Channel::Microphone, "meetingsMicrophoneDenied")),
        Message::Audio { channel: Channel::Meeting, at_ns: 1_000_000_000, samples: vec![0.1; 16_000] },
    ]), Settings::default());
    let active = f.recorder.start_manual("everything").unwrap();
    wait_for("playback", || f.stream.frames.try_recv().is_ok());
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    let lost = f.vault.read(&active.id).unwrap().losses;
    assert_eq!(lost.len(), 1);
    assert_eq!((lost[0].reason, lost[0].start_ms, lost[0].end_ms), (Reason::Capture, 0, 1000));
}

#[test]
fn a_meeting_channel_that_fails_mid_call_never_reopens_the_microphone_and_the_gap_is_real() {
    // The helper builds its tap again by itself: the app sends no second capture, which would close and reopen the microphone.
    let f = fixture(fake::MeetingAudio::scripted(vec![
        Message::Audio { channel: Channel::Meeting, at_ns: 1_000_000_000, samples: vec![0.1; 16_000] },
        Message::Event(Event::Failed(Channel::Meeting, "meetingsCaptureFailed")),
        Message::Audio { channel: Channel::Meeting, at_ns: 5_000_000_000, samples: vec![0.1; 16_000] },
    ]), Settings::default());
    let active = f.recorder.start_manual("everything").unwrap();
    wait_for("the channel to come back", || !f.recorder.shared.lock().unwrap().recording.as_ref().unwrap().losses.snapshot().is_empty());
    thread::sleep(RECOVER_GRACE * 2);
    assert!(!f.host.warnings.lock().unwrap().contains(&"meetingsCaptureFailed"), "a channel that came back is not told");
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    assert_eq!(f.audio.commands.all().iter().filter(|command| matches!(command, Command::Capture(_))).count(), 1);
    let lost = f.vault.read(&active.id).unwrap().losses;
    assert_eq!(lost.iter().map(|span| (span.reason, span.start_ms, span.end_ms)).collect::<Vec<_>>(), vec![(Reason::Capture, 1000, 4000)]);
}

#[test]
fn a_meeting_channel_that_stays_away_is_told_after_the_grace_and_the_loss_runs_on() {
    let f = fixture(fake::MeetingAudio::scripted(vec![
        Message::Audio { channel: Channel::Meeting, at_ns: 1_000_000_000, samples: vec![0.1; 16_000] },
        Message::Event(Event::Failed(Channel::Meeting, "meetingsCaptureFailed")),
        Message::Audio { channel: Channel::Microphone, at_ns: 5_000_000_000, samples: vec![0.1; 16_000] },
    ]), Settings::default());
    let active = f.recorder.start_manual("everything").unwrap();
    let started = Instant::now();
    wait_for("the warning", || f.host.warnings.lock().unwrap().contains(&"meetingsCaptureFailed"));
    assert!(started.elapsed() >= RECOVER_GRACE, "the helper gets its grace first: {:?}", started.elapsed());
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    assert_eq!(f.audio.commands.all().iter().filter(|command| matches!(command, Command::Capture(_))).count(), 1, "the microphone is never reopened");
    let lost = f.vault.read(&active.id).unwrap().losses;
    assert_eq!(lost.iter().map(|span| (span.reason, span.start_ms, span.end_ms)).collect::<Vec<_>>(), vec![(Reason::Capture, 1000, 5000)]);
}

#[test]
fn a_meeting_channel_told_as_failed_takes_the_warning_back_once_it_returns() {
    use std::sync::atomic::Ordering::SeqCst;
    let f = fixture(fake::MeetingAudio::scripted(vec![
        Message::Audio { channel: Channel::Meeting, at_ns: 1_000_000_000, samples: vec![0.1; 16_000] },
        Message::Event(Event::Failed(Channel::Meeting, "meetingsCaptureFailed")),
        // The helper rebuilt the tap after the grace: meeting audio comes back.
        Message::Audio { channel: Channel::Meeting, at_ns: 20_000_000_000, samples: vec![0.1; 16_000] },
    ]), Settings::default());
    f.audio.hold.store(true, SeqCst);
    f.audio.pass.store(1, SeqCst);
    f.recorder.start_manual("everything").unwrap();
    wait_for("the warning", || f.recorder.recording().is_some_and(|recording| recording.warning == Some("meetingsCaptureFailed")));
    f.audio.pass.store(1, SeqCst);
    wait_for("the warning to clear", || f.recorder.recording().is_some_and(|recording| recording.warning.is_none()));
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
}

#[test]
fn a_channel_that_fails_while_the_call_is_quiet_is_left_to_the_helper_and_not_told() {
    let call = vec![process("us.zoom.xos", true)];
    let audio = fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(call))]);
    let f = fixture(audio, Settings { on_start: OnStart::Record, ..Settings::default() });
    f.recorder.set_detecting(true);
    wait_for("the recording", || f.recorder.recording().is_some());
    // The program stops all audio: the recording is quiet, and its end waits for the grace time.
    f.calls(Vec::new());
    f.audio.later.lock().unwrap().push_back(Message::Event(Event::Failed(Channel::Meeting, "meetingsCaptureFailed")));
    thread::sleep(RECOVER_GRACE * 3);
    assert_eq!(f.audio.commands.all().iter().filter(|command| matches!(command, Command::Capture(_))).count(), 1);
    assert!(!f.host.warnings.lock().unwrap().contains(&"meetingsCaptureFailed"));
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
}

#[test]
fn a_channel_missing_across_a_pause_loses_no_paused_time() {
    use std::sync::atomic::Ordering::SeqCst;
    let f = fixture(fake::MeetingAudio::scripted(vec![
        Message::Audio { channel: Channel::Meeting, at_ns: 1_000_000_000, samples: vec![0.1; 16_000] },
        Message::Event(Event::Failed(Channel::Meeting, "meetingsCaptureFailed")),
        Message::Audio { channel: Channel::Microphone, at_ns: 1_000_000_000, samples: vec![0.1; 32_000] },
        // After the pause: the meeting clock went on to 10 s.
        Message::Audio { channel: Channel::Meeting, at_ns: 10_000_000_000, samples: vec![0.1; 16_000] },
    ]), Settings::default());
    f.audio.hold.store(true, SeqCst);
    f.audio.pass.store(2, SeqCst);
    let active = f.recorder.start_manual("everything").unwrap();
    wait_for("the audio before the pause", || f.audio.pass.load(SeqCst) == 0);
    thread::sleep(Duration::from_millis(100));
    f.recorder.pause(true).unwrap();
    wait_for("the pause", || f.audio.commands.all().contains(&Command::Stop));
    f.recorder.pause(false).unwrap();
    wait_for("the resume", || f.audio.commands.all().iter().filter(|command| matches!(command, Command::Capture(_))).count() == 2);
    f.audio.pass.store(1, SeqCst);
    wait_for("the audio after the resume", || f.audio.pass.load(SeqCst) == 0);
    thread::sleep(Duration::from_millis(100));
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    let lost = f.vault.read(&active.id).unwrap().losses;
    assert_eq!(lost.iter().map(|span| (span.reason, span.start_ms, span.end_ms)).collect::<Vec<_>>(), vec![(Reason::Capture, 1000, 2000)]);
}

#[test]
fn a_channel_that_fails_as_the_call_ends_is_no_loss() {
    let f = fixture(fake::MeetingAudio::scripted(vec![
        Message::Audio { channel: Channel::Meeting, at_ns: 1_000_000_000, samples: vec![0.1; 16_000] },
        Message::Event(Event::Failed(Channel::Meeting, "meetingsCaptureFailed")),
    ]), Settings::default());
    f.audio.hold.store(true, std::sync::atomic::Ordering::SeqCst);
    let active = f.recorder.start_manual("everything").unwrap();
    f.recorder.shared.lock().unwrap().recording.as_mut().unwrap().call_closed = Some(Instant::now());
    f.audio.pass.store(1, std::sync::atomic::Ordering::SeqCst);
    wait_for("the failure to be read", || f.audio.pass.load(std::sync::atomic::Ordering::SeqCst) == 0);
    thread::sleep(Duration::from_millis(100));
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    assert_eq!(f.audio.commands.all().iter().filter(|command| matches!(command, Command::Capture(_))).count(), 1);
    assert!(f.vault.read(&active.id).unwrap().losses.is_empty());
}

#[test]
fn starting_after_the_sources_were_listed_reuses_the_session_without_a_second_probe() {
    let f = fixture(fake::MeetingAudio::scripted(vec![Message::Event(Event::Processes(vec![process("zoom.us", true)]))]), Settings::default());
    let listed = Instant::now();
    f.recorder.sources();
    let first = listed.elapsed();
    let again = Instant::now();
    f.recorder.sources();
    // The helper session is still up: the second listing reads the list it has, with no probe and no wait.
    assert!(again.elapsed() <= first.max(Duration::from_millis(50)), "{:?} then {first:?}", again.elapsed());
    assert!(f.recorder.control.lock().unwrap().is_some(), "the thread stays up for the start that follows");
}

#[test]
fn a_writer_that_cannot_start_never_opens_audio() {
    let f = fixture(fake::MeetingAudio::default(), Settings::default());
    f.recorder.set_consumer(Arc::new(|_, _| Err("meetingsTranscribeFailed")));
    f.recorder.start_manual("microphone").unwrap();
    wait_for("writer failure", || f.host.warnings.lock().unwrap().contains(&"meetingsTranscribeFailed"));
    assert!(f.recorder.recording().is_none());
    assert!(f.vault.list(&Filter::default()).unwrap().meetings.is_empty());
    assert!(f.audio.commands.all().is_empty());
}

#[test]
fn editing_a_live_title_and_notes_survives_pause_stop_and_reopening_the_vault() {
    use crate::meetings::model::Change;
    let f = fixture(fake::MeetingAudio::default(), asking());
    let id = f.recorder.start_manual("microphone").unwrap().id;
    f.vault.update(&id, &Change {
        title: Some("Design review".into()),
        notes: Some("Check final dates".into()),
        ..Change::default()
    }).unwrap();
    f.recorder.pause(true).unwrap();
    wait_for("a pause", || f.recorder.recording().is_some_and(|r| r.paused));
    f.recorder.pause(false).unwrap();
    wait_for("a resume", || f.recorder.recording().is_some_and(|r| !r.paused));
    f.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    wait_for("the recorder to finish", || f.recorder.control.lock().unwrap().is_none());
    f.vault.lock();
    f.vault.unlock(false).unwrap();
    let reopened = f.vault.read(&id).unwrap();
    assert_eq!(reopened.item.title, "Design review");
    assert!(!reopened.item.title_auto);
    assert_eq!(reopened.notes, "Check final dates");
}

// ---- several calls ----

const TEAMS: &str = "com.microsoft.teams2";
const ZOOM: &str = "us.zoom.xos";

/// A program in the call that these ids name.
fn calling(app: &str, ids: &[u64]) -> AudioProcess {
    AudioProcess { pid: 8, app: app.into(), input: true, output: true, call: true, call_ids: ids.to_vec() }
}

impl Fixture {
    /// The system says which programs are in a call now.
    fn calls(&self, list: Vec<AudioProcess>) {
        self.audio.later.lock().unwrap().push_back(Message::Event(Event::Processes(list)));
    }

    /// Both channels hear this for 100 ms.
    fn sound(&self, at_ms: u64) {
        for channel in [Channel::Microphone, Channel::Meeting] {
            self.audio.later.lock().unwrap().push_back(Message::Audio { channel, at_ns: 1_000_000_000 + at_ms * 1_000_000, samples: vec![0.1; 1600] });
        }
    }

    fn current(&self) -> Option<(String, bool)> {
        self.recorder.recording().map(|recording| (recording.id, recording.held))
    }
}

/// A fixture that records by itself, with the signals that each meeting's writer got.
type Written = Arc<Mutex<std::collections::HashMap<String, Vec<Signal>>>>;

fn automatic() -> (Fixture, Written) {
    let fixture = fixture(fake::MeetingAudio::default(), Settings { on_start: OnStart::Record, ..Settings::default() });
    let written = Written::default();
    let into = written.clone();
    fixture.recorder.set_consumer(Arc::new(move |meeting, _| {
        let (sink, frames) = sync_channel(capture::QUEUE);
        let (into, meeting) = (into.clone(), meeting.to_owned());
        thread::spawn(move || {
            while let Ok(signal) = frames.recv() {
                into.lock().unwrap().entry(meeting.clone()).or_default().push(signal);
            }
        });
        Ok(sink)
    }));
    fixture.recorder.set_detecting(true);
    (fixture, written)
}

fn ended(written: &Written, meeting: &str) -> bool {
    written.lock().unwrap().get(meeting).is_some_and(|signals| matches!(signals.last(), Some(Signal::Ended { .. })))
}

fn sounds(written: &Written, meeting: &str) -> usize {
    written.lock().unwrap().get(meeting).map_or(0, |signals| signals.iter().filter(|signal| matches!(signal, Signal::Audio(_))).count())
}

#[test]
fn a_call_right_after_another_is_a_meeting_of_its_own() {
    let (fixture, written) = automatic();
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the first meeting", || fixture.current().is_some());
    let first = fixture.current().unwrap().0;
    fixture.sound(0);
    wait_for("its sound", || sounds(&written, &first) > 0);
    // The person hangs up and is called again: the ids are all new, with nothing between.
    fixture.calls(vec![calling(TEAMS, &[20, 21])]);
    wait_for("the end of the first", || ended(&written, &first));
    wait_for("the second meeting", || fixture.current().is_some_and(|(id, _)| id != first));
    assert!(fixture.recorder.held().is_empty(), "a call that is over does not wait");
    assert_eq!(fixture.vault.list(&Filter::default()).unwrap().meetings.len(), 2);
}

#[test]
fn a_call_answered_during_another_is_recorded_apart_and_the_first_goes_on_after_it() {
    let (fixture, written) = automatic();
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily", || fixture.current().is_some());
    let daily = fixture.current().unwrap().0;
    fixture.sound(0);
    wait_for("its sound", || sounds(&written, &daily) > 0);

    fixture.calls(vec![calling(TEAMS, &[10, 11]), calling(ZOOM, &[5])]);
    wait_for("the count of the other call", || fixture.recorder.prompt().is_some_and(|prompt| prompt.app == "Zoom" && prompt.holds));
    assert!(fixture.current().is_some_and(|(id, held)| id == daily && held), "the daily is paused meanwhile");
    assert_eq!(fixture.recorder.watching().map(|watch| watch.id), Some(OFFERED.to_owned()));
    assert_eq!(fixture.recorder.watching_recording().map(|watch| watch.id), None, "a chosen window says nothing of a call that is only offered");
    // What is said during the count belongs to the call that is answered.
    fixture.sound(5_000);
    wait_for("the other meeting", || fixture.current().is_some_and(|(id, _)| id != daily));
    let other = fixture.current().unwrap().0;
    wait_for("the sound of the count", || sounds(&written, &other) > 0);
    assert_eq!(fixture.recorder.held().iter().map(|held| held.id.as_str()).collect::<Vec<_>>(), [daily.as_str()]);
    assert!(written.lock().unwrap()[&daily].iter().any(|signal| matches!(signal, Signal::Held)), "its model may go");
    let heard = sounds(&written, &daily);

    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily again", || fixture.current() == Some((daily.clone(), false)));
    fixture.sound(9_000);
    wait_for("the daily goes on", || sounds(&written, &daily) > heard);
    let recording = fixture.recorder.recording().unwrap();
    assert!(!recording.paused);
    assert_eq!(recording.pauses.len(), 1, "the document says where it waited");
    let pauses = recording.pauses;
    fixture.recorder.stop();
    wait_for("the end", || ended(&written, &daily) && fixture.recorder.recording().is_none());
    assert_eq!(fixture.vault.read(&daily).unwrap().pauses, pauses);
}

/// Whether the last sound of the microphone that a meeting's writer got was of the person alone.
fn personal(written: &Written, meeting: &str) -> Option<bool> {
    written.lock().unwrap().get(meeting)?.iter().rev().find_map(|signal| match signal {
        Signal::Audio(frame) if frame.speaker == Speaker::You => Some(frame.personal),
        _ => None,
    })
}

#[test]
fn a_headset_makes_the_microphone_of_a_call_personal_also_after_the_call_waited() {
    let wearing = |worn: bool| Message::Event(Event::Route(Route { personal_microphone: worn, ..Route::default() }));
    let (fixture, written) = automatic();
    fixture.audio.later.lock().unwrap().push_back(wearing(true));
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily", || fixture.current().is_some());
    let daily = fixture.current().unwrap().0;
    fixture.sound(0);
    wait_for("its sound", || personal(&written, &daily) == Some(true));
    // Another call takes its place, and the headset comes off meanwhile.
    fixture.calls(vec![calling(TEAMS, &[10, 11]), calling(ZOOM, &[5])]);
    wait_for("the other meeting", || fixture.current().is_some_and(|(id, _)| id != daily));
    fixture.audio.later.lock().unwrap().push_back(wearing(false));
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily again", || fixture.current() == Some((daily.clone(), false)));
    fixture.sound(9_000);
    wait_for("the open microphone", || personal(&written, &daily) == Some(false));
}

#[test]
fn a_headset_says_nothing_of_a_recording_that_is_not_of_a_call() {
    let route = Route { personal_microphone: true, ..Route::default() };
    let second = vec![0.1; SAMPLE_RATE as usize];
    let mut fixture = fixture(fake::MeetingAudio::replay(&second, &second, route, 20, 1_000_000_000), Settings::default());
    fixture.recorder.start(Source::Everything, None).unwrap();
    fixture.stream.pump(|stream| stream.others_ms >= 800);
    assert!(!fixture.stream.you.is_empty() && !fixture.stream.personal, "several people may share the microphone of a room");
}

#[test]
fn a_call_that_the_person_does_not_want_leaves_nothing_and_the_first_one_waits_for_it() {
    let (fixture, written) = automatic();
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily", || fixture.current().is_some());
    let daily = fixture.current().unwrap().0;
    fixture.calls(vec![calling(TEAMS, &[10, 11]), calling(ZOOM, &[5])]);
    wait_for("the count", || fixture.recorder.prompt().is_some());
    fixture.sound(0);
    fixture.recorder.answer(false);
    wait_for("the count to go", || fixture.recorder.prompt().is_none());
    // Zoom still sounds: nothing of it may reach the daily.
    thread::sleep(COUNTDOWN * 2);
    assert_eq!(fixture.current(), Some((daily.clone(), true)));
    assert_eq!(sounds(&written, &daily), 0);
    assert_eq!(fixture.vault.list(&Filter::default()).unwrap().meetings.len(), 1);
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily again", || fixture.current() == Some((daily.clone(), false)));
}

#[test]
fn a_pause_of_the_person_is_never_undone_by_a_call() {
    let (fixture, _) = automatic();
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily", || fixture.current().is_some());
    let daily = fixture.current().unwrap().0;
    wait_for("the capture", || !fixture.audio.commands.all().is_empty());
    fixture.recorder.pause(true).unwrap();
    wait_for("the pause", || fixture.recorder.recording().unwrap().paused);
    fixture.calls(vec![calling(TEAMS, &[10, 11]), calling(ZOOM, &[5])]);
    wait_for("the other meeting", || fixture.current().is_some_and(|(id, _)| id != daily));
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    fixture.recorder.stop();
    wait_for("the daily again", || fixture.current().is_some_and(|(id, _)| id == daily));
    thread::sleep(Duration::from_millis(300));
    assert!(fixture.recorder.recording().unwrap().paused, "only the person goes on with it");
}

#[test]
fn the_person_can_go_back_to_a_meeting_on_hold_and_quitting_ends_them_all() {
    let (fixture, written) = automatic();
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    wait_for("the daily", || fixture.current().is_some());
    let daily = fixture.current().unwrap().0;
    fixture.calls(vec![calling(TEAMS, &[10, 11]), calling(ZOOM, &[5])]);
    wait_for("the other meeting", || fixture.current().is_some_and(|(id, _)| id != daily));
    let other = fixture.current().unwrap().0;
    assert_eq!(fixture.recorder.take("nothing"), Err("meetingNoRecording"));
    fixture.recorder.take(&daily).unwrap();
    wait_for("the daily", || fixture.current() == Some((daily.clone(), false)));
    assert_eq!(fixture.recorder.held().len(), 1);
    fixture.recorder.stop_and_wait(crate::test_support::WAIT_BOUND);
    wait_for("both to end", || ended(&written, &daily) && ended(&written, &other));
    assert!(fixture.recorder.recording().is_none() && fixture.recorder.held().is_empty());
}

#[test]
fn a_recording_of_everything_is_never_cut_by_a_call() {
    let (fixture, _) = automatic();
    let id = fixture.recorder.start(Source::Everything, None).unwrap().id;
    fixture.calls(vec![calling(TEAMS, &[10, 11])]);
    thread::sleep(COUNTDOWN * 3);
    assert_eq!(fixture.current(), Some((id, false)));
    assert!(fixture.recorder.prompt().is_none());
}

#[test]
fn a_recording_starts_with_no_prompt_while_the_vault_is_locked() {
    let settings = Settings { require_touch_id: true, ..Settings::default() };
    let f = fixture(fake::MeetingAudio::default(), settings);
    f.vault.unlock(false).unwrap();
    f.vault.lock();
    let recording = f.recorder.start(Source::Apps(Vec::new()), None).unwrap();
    assert!(f.vault.shut() && f.vault.state().locked, "the person still has to prove themselves to read");
    f.recorder.stop();
    wait_for("the recording to end", || f.recorder.recording().is_none());
    f.vault.unlock(false).unwrap();
    assert!(f.vault.read(&recording.id).is_ok(), "the meeting is there");
}
