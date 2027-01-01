use super::*;

/// The programs of Windows that hold meetings, as `programs` names them.
#[test]
fn the_programs_of_windows_are_known() {
    use crate::meetings::detect::KNOWN;
    for (app, key) in [("Zoom", "zoom"), ("ms-teams", "teams"), ("Discord", "discord"), ("slack", "slack"), ("chrome", "chrome"), ("msedge", "edge"), ("firefox", "firefox"), ("brave", "brave")] {
        let process = crate::platform::AudioProcess { pid: 1, app: app.into(), input: true, output: true, call: false, call_ids: Vec::new() };
        assert_eq!(KNOWN.iter().find(|known| known.runs(&process)).map(|known| known.key), Some(key));
    }
}

/// Needs a device with sound: `cargo test hears_this_device -- --ignored --nocapture`. It says how much came of each
/// channel for five seconds, and never what it was. `APPS=chrome,Zoom` hears only those programs.
#[test]
#[ignore]
fn hears_this_device() {
    let apps = std::env::var("APPS").unwrap_or_default();
    let apps: Vec<String> = apps.split(',').filter(|app| !app.is_empty()).map(str::to_owned).collect();
    let session = adapter().open().unwrap();
    session.send(Command::Capture(if apps.is_empty() { Source::Everything } else { Source::Apps(apps) })).unwrap();
    let mut heard: HashMap<Channel, (u64, u64, usize, f32, u64)> = HashMap::new();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        match session.receive(Duration::from_millis(100)) {
            Some(Message::Audio { channel, at_ns, samples }) => {
                let end = at_ns + samples.len() as u64 * 62_500;
                let one = heard.entry(channel).or_insert((at_ns, at_ns, 0, 0.0, 0));
                one.4 = one.4.max(at_ns.abs_diff(one.1));
                one.1 = end;
                one.2 += samples.len();
                one.3 = samples.iter().fold(one.3, |most, sample| most.max(sample.abs()));
            }
            Some(Message::Event(event)) => println!("{event:?}"),
            Some(Message::Ended) => panic!("the session ended"),
            None => {}
        }
    }
    for (channel, (first, last, samples, peak, jump)) in heard {
        println!("{channel:?}: {samples} samples in {} ms, peak {peak:.6}, largest jump {} us, {} ms behind", (last - first) / 1_000_000, jump / 1000, now_ns().saturating_sub(last) / 1_000_000);
    }
}
