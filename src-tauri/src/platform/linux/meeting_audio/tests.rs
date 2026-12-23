use super::*;
use crate::platform::AudioProcess;

fn properties(pairs: &[(&str, &str)]) -> graph::Properties {
    pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

fn node(graph: &mut Graph, id: u32, running: bool, class: &str, pairs: &[(&str, &str)]) {
    let mut all = properties(pairs);
    all.insert("media.class".into(), class.into());
    graph.apply(Change::Node { id, running, properties: all });
}

fn port(graph: &mut Graph, id: u32, node: u32, direction: &str, channel: &str) {
    graph.apply(Change::Port(id, properties(&[("node.id", &node.to_string()), ("port.direction", direction), ("audio.channel", channel)])));
}

/// Two inputs, one output, a browser in a call that listens to the second input, a player, and Lazy Worker (process 7).
fn desktop() -> Graph {
    let mut graph = Graph::new(7);
    for (id, pid, binary) in [(1, "100", "chrome"), (2, "200", "totem"), (3, "7", "lazy-worker")] {
        graph.apply(Change::Client(id, properties(&[("application.process.id", pid), ("application.process.binary", binary)])));
    }
    node(&mut graph, 10, true, "Audio/Source", &[("node.name", "built-in"), ("node.description", "Internal microphone")]);
    node(&mut graph, 11, true, "Audio/Source", &[("node.name", "usb"), ("node.description", "USB microphone")]);
    node(&mut graph, 12, true, "Audio/Sink", &[("node.name", "speakers"), ("node.description", "Speakers"), ("device.id", "50"), ("card.profile.device", "3")]);
    node(&mut graph, 20, true, "Stream/Output/Audio", &[("client.id", "1")]);
    node(&mut graph, 21, true, "Stream/Input/Audio", &[("client.id", "1")]);
    node(&mut graph, 22, false, "Stream/Output/Audio", &[("client.id", "2")]);
    node(&mut graph, 23, true, "Stream/Output/Audio", &[("client.id", "3")]);
    graph.apply(Change::Link(30, properties(&[("link.output.node", "11"), ("link.input.node", "21"), ("link.output.port", "1"), ("link.input.port", "2")])));
    graph.apply(Change::Default("default.audio.source".into(), Some("built-in".into())));
    graph.apply(Change::Default("default.audio.sink".into(), Some("speakers".into())));
    graph
}

#[test]
fn says_which_programs_listen_and_play_and_never_itself() {
    let process = |pid, app: &str, input, output| AudioProcess { pid, app: app.into(), input, output, call: false, call_ids: Vec::new() };
    assert_eq!(desktop().processes(), [process(100, "chrome", true, true), process(200, "totem", false, false)]);
}

#[test]
fn a_program_in_a_sandbox_is_named_by_its_package() {
    let mut graph = Graph::new(7);
    graph.apply(Change::Client(1, properties(&[("application.process.binary", "chrome"), ("pipewire.access.portal.app_id", "com.google.Chrome")])));
    node(&mut graph, 20, true, "Stream/Output/Audio", &[("client.id", "1")]);
    assert_eq!(graph.processes()[0].app, "com.google.Chrome");
}

#[test]
fn the_meeting_is_every_stream_of_its_programs_and_everything_leaves_our_sound_out() {
    let graph = desktop();
    assert_eq!(graph.playing(Program::OneOf(&["chrome".into()])), [20]);
    assert_eq!(graph.playing(Program::Any), [20, 22]);
}

#[test]
fn the_microphone_is_the_one_that_the_program_uses_and_else_the_default() {
    let mut graph = desktop();
    assert_eq!(graph.input_of(&["chrome".into()]), Some(11));
    assert_eq!(graph.input_of(&["zoom".into()]), None);
    assert_eq!(graph.default_input(), Some(10));
    assert_eq!(graph.input("usb"), Some(11));
    graph.apply(Change::Removed(11));
    assert_eq!((graph.input("usb"), graph.input_of(&["chrome".into()])), (None, None));
}

#[test]
fn links_the_channels_and_sends_one_channel_to_both() {
    let mut graph = desktop();
    port(&mut graph, 1, 90, "in", "FL");
    port(&mut graph, 2, 90, "in", "FR");
    port(&mut graph, 3, 20, "out", "FL");
    port(&mut graph, 4, 20, "out", "FR");
    port(&mut graph, 5, 20, "out", "LFE");
    port(&mut graph, 6, 10, "out", "MONO");
    port(&mut graph, 7, 10, "in", "MONO");
    assert_eq!(graph.links(&[20], 90).into_keys().collect::<Vec<_>>(), [(3, 1), (4, 2)]);
    assert_eq!(graph.links(&[10], 90).into_keys().collect::<Vec<_>>(), [(6, 1), (6, 2)]);
    assert!(graph.links(&[20], 91).is_empty(), "our stream has no ports yet");
}

#[test]
fn headphones_count_when_the_device_or_its_name_says_so() {
    let mut graph = desktop();
    assert!(!graph.route().headphones);
    graph.apply(Change::Route { device: 50, place: Slot { place: 3, plays: true }, headphones: true });
    assert!(graph.route().headphones);
    graph.apply(Change::Route { device: 50, place: Slot { place: 3, plays: true }, headphones: false });
    assert!(!graph.route().headphones);
    node(&mut graph, 13, true, "Audio/Sink", &[("node.name", "buds"), ("node.description", "Ana's Buds")]);
    graph.apply(Change::Default("default.audio.sink".into(), Some("buds".into())));
    assert!(graph.route().headphones);
}

#[test]
fn both_channels_become_one() {
    let bytes: Vec<u8> = [0.5f32, 0.25, -1.0, 1.0].iter().flat_map(|sample| sample.to_le_bytes()).collect();
    assert_eq!(mono(&bytes), [0.375, 0.0]);
    assert_eq!(named(r#"{"name":"alsa_input.usb"}"#).as_deref(), Some("alsa_input.usb"));
}

/// Two programs play different tones, and the capture of one hears only that one. It needs the desktop and its audio
/// server, and plays through the default output.
#[test]
#[ignore = "needs an audio server: run it in the session of the desktop"]
fn hears_one_program_and_not_the_other() {
    use std::process::Stdio;
    let folder = crate::test_support::temp_root().join(format!("lw-audio-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let tone = |name: &str, hertz: f32| {
        let path = folder.join(name);
        let samples: Vec<u8> = (0..48_000 * 8).flat_map(|at| (((at as f32 * hertz * std::f32::consts::TAU / 48_000.0).sin() * 8_000.0) as i16).to_le_bytes()).collect();
        std::fs::write(&path, samples).unwrap();
        path
    };
    // The same player under two names, as two programs.
    let play = |program: &str, file: &std::path::Path| {
        let copy = folder.join(program);
        std::fs::copy("/usr/bin/pw-cat", &copy).unwrap();
        crate::spawn::command(&copy).args(["-p", "--raw", "--rate", "48000", "--channels", "1", "--format", "s16"]).arg(file).stdin(Stdio::null()).spawn().unwrap()
    };
    let mut players = [play("one", &tone("one.raw", 440.0)), play("two", &tone("two.raw", 1_000.0))];
    let session = adapter().open().unwrap();
    session.send(Command::Capture(Source::Apps(vec!["one".into()]))).unwrap();
    let (mut meeting, mut microphone, mut events) = (Vec::new(), 0, Vec::new());
    let (mut last, mut heard_to, mut holes) = (0, [0u64; 2], Vec::new());
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        let message = session.receive(Duration::from_millis(200));
        if let Some(Message::Audio { channel, at_ns, samples }) = &message {
            let to = &mut heard_to[usize::from(*channel == Channel::Meeting)];
            if *to > 0 && at_ns.saturating_sub(*to) > 100_000_000 {
                holes.push((*channel, *to, (at_ns - *to) / 1_000_000));
            }
            *to = at_ns + samples.len() as u64 * 1_000_000_000 / u64::from(SAMPLE_RATE);
        }
        match message {
            Some(Message::Audio { channel: Channel::Meeting, samples, at_ns }) => {
                assert!(at_ns >= last, "the clock goes on");
                last = at_ns;
                meeting.extend(samples);
            }
            Some(Message::Audio { samples, .. }) => microphone += samples.len(),
            Some(Message::Event(event)) => events.push(event),
            Some(Message::Ended) => panic!("the session ended: {events:?}"),
            None => {}
        }
    }
    drop(session);
    for player in &mut players {
        let _ = player.kill();
        let _ = player.wait();
    }
    let _ = std::fs::remove_dir_all(&folder);
    let power = |hertz: f32| {
        let (mut a, mut b) = (0.0f32, 0.0f32);
        let heard = &meeting[meeting.len() / 2..];
        for (at, sample) in heard.iter().enumerate() {
            let turn = at as f32 * hertz * std::f32::consts::TAU / SAMPLE_RATE as f32;
            a += sample * turn.cos();
            b += sample * turn.sin();
        }
        a.hypot(b) / heard.len() as f32
    };
    let (own, other) = (power(440.0), power(1_000.0));
    eprintln!("{} s of the meeting, {} s of the microphone; own {own:.4}, other {other:.6}; {events:?}; holes {holes:?}", meeting.len() as f32 / 16_000.0, microphone as f32 / 16_000.0);
    assert!(holes.is_empty(), "the audio has holes: {holes:?}");
    assert!(own > 0.05 && other < own / 200.0, "own {own}, other {other}");
    assert!(meeting.len() > 4 * SAMPLE_RATE as usize && microphone > 4 * SAMPLE_RATE as usize);
}
