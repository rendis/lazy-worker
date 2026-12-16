//! Dev only: keeps the audio of a recording, one 16 kHz mono wav per channel, so the speech benchmark (`npm run test:speech`)
//! can measure the speech model on a real call. It exists only in a copy that is not a release and only when the process
//! starts with `LW_KEEP_SPEECH_AUDIO=1`; a release never writes a sample, whatever the environment says. The folder is
//! `speech-audio` in the app's folder (0700, files 0600). `npm run speech:clean` deletes it.
//!
//! The files are the audio of the meeting as the transcription hears it (after the echo canceller), on the meeting clock:
//! a gap in the capture is silence. Nothing else is kept: no text, no names.

use super::super::capture::Speaker;
use std::{
    fs::File,
    io::{Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

const VARIABLE: &str = "LW_KEEP_SPEECH_AUDIO";
const FOLDER: &str = "speech-audio";
const RATE: u32 = crate::platform::SAMPLE_RATE;
/// How many samples go by before the header says how long the file is again, so a crash leaves a readable file.
const SEAL_EVERY: usize = RATE as usize * 5;

static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();

/// Turns the keeping on for this process, in a folder of the app's. Does nothing in a release or without the variable.
pub fn start(app_folder: &Path) {
    if crate::platform::released() || std::env::var_os(VARIABLE).is_none_or(|value| value.is_empty() || value == "0") {
        return;
    }
    // `prepare` makes the folder 0700, as every folder of the app's configuration.
    let folder = app_folder.join(FOLDER);
    if crate::preferences::prepare(&folder).is_ok() {
        let _ = DIRECTORY.set(folder);
    }
}

/// The wav files of one recording, or none when the keeping is off.
pub struct Keep {
    folder: PathBuf,
    name: String,
    channels: [Option<Channel>; 2],
}

struct Channel {
    file: File,
    /// Samples written, and how many of them the header already says.
    written: usize,
    sealed: usize,
}

impl Keep {
    pub fn open(meeting: &str) -> Option<Self> {
        Some(Self::in_folder(DIRECTORY.get()?.clone(), meeting))
    }

    pub(super) fn in_folder(folder: PathBuf, meeting: &str) -> Self {
        // The id of a meeting is not content, but the name stays short and plain.
        let name: String = meeting.chars().filter(char::is_ascii_alphanumeric).take(12).collect();
        Self { folder, name, channels: [None, None] }
    }

    /// Adds a frame of a channel at `start_ms` of the meeting clock.
    pub fn frame(&mut self, speaker: Speaker, start_ms: u64, samples: &[f32]) {
        let at = usize::from(speaker == Speaker::Others);
        if self.channels[at].is_none() {
            let channel = if at == 0 { "you" } else { "others" };
            let path = self.folder.join(format!("{}.{channel}.wav", self.name));
            self.channels[at] = crate::platform::open_private(&path, false).ok().and_then(|file| {
                file.set_len(0).ok()?;
                let mut channel = Channel { file, written: 0, sealed: 0 };
                channel.seal().ok()?;
                Some(channel)
            });
        }
        if let Some(channel) = self.channels[at].as_mut() {
            if channel.append(start_ms, samples).is_err() {
                self.channels[at] = None;
            }
        }
    }

    pub fn finish(&mut self) {
        for channel in self.channels.iter_mut().flatten() {
            let _ = channel.seal();
        }
        self.channels = [None, None];
    }
}

impl Drop for Keep {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Channel {
    fn append(&mut self, start_ms: u64, samples: &[f32]) -> std::io::Result<()> {
        let due = (start_ms * u64::from(RATE) / 1000) as usize;
        let mut bytes = Vec::with_capacity((due.saturating_sub(self.written) + samples.len()) * 2);
        // A gap in the capture is silence, so the file keeps the meeting clock.
        if due > self.written {
            bytes.resize((due - self.written) * 2, 0);
            self.written = due;
        }
        for sample in samples {
            bytes.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&bytes)?;
        self.written += samples.len();
        if self.written - self.sealed >= SEAL_EVERY {
            self.seal()?;
        }
        Ok(())
    }

    /// Writes the header for the samples so far (16-bit PCM, mono).
    fn seal(&mut self) -> std::io::Result<()> {
        let data = (self.written * 2) as u32;
        let mut header = Vec::with_capacity(44);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&(36 + data).to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&RATE.to_le_bytes());
        header.extend_from_slice(&(RATE * 2).to_le_bytes());
        header.extend_from_slice(&2u16.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(b"data");
        header.extend_from_slice(&data.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.sealed = self.written;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_audio_is_kept_as_wav_files_on_the_meeting_clock() {
        let folder = crate::test_support::fresh_path("lw-keep");
        std::fs::create_dir_all(&folder).unwrap();
        let mut keep = Keep::in_folder(folder.clone(), "m-abc/../def");
        keep.frame(Speaker::You, 0, &[0.5; 160]);
        // 100 ms of silence where the capture had a hole, then more speech.
        keep.frame(Speaker::You, 110, &[-0.5; 160]);
        keep.frame(Speaker::Others, 0, &[0.25; 320]);
        keep.finish();
        let path = folder.join("mabcdef.you.wav");
        let samples = crate::platform::fake::wav_samples(&std::fs::read(&path).unwrap());
        assert_eq!(samples.len(), 110 * 16 + 160);
        assert!(samples[..160].iter().all(|s| (s - 0.5).abs() < 1e-3));
        assert!(samples[160..110 * 16].iter().all(|s| *s == 0.0));
        assert!(samples[110 * 16..].iter().all(|s| (s + 0.5).abs() < 1e-3));
        assert_eq!(crate::platform::fake::wav_samples(&std::fs::read(folder.join("mabcdef.others.wav")).unwrap()).len(), 320);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn nothing_is_kept_unless_it_was_asked_for() {
        assert!(Keep::open("m1").is_none());
    }
}
