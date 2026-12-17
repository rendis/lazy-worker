//! The audio of a recording while its meeting is processed, and never after: the end-of-meeting pass of the transcription
//! (`Transcription::improve`) reads the whole meeting again, so the audio must outlive the live chunks, but the rule of
//! Meetings stays that no audio is kept once the meeting is processed.
//!
//! - One file per recording in `meeting-audio/` of the app's folder (the folder 0700 through `preferences::prepare`, the
//!   file 0600 through `platform::open_private`), named by a random id: never the title, never the meeting id.
//! - Sealed block by block with XChaCha20-Poly1305 (the vault's `crypto`) under a random key that lives only in this
//!   process's memory. Nothing on disk opens it: after a crash or a quit the file is noise. A block is about a second of one
//!   channel (16 kHz mono, 16-bit samples) with its channel and its place on the meeting clock, sealed with its index as
//!   associated data, so blocks cannot be swapped, dropped from the middle or replayed unnoticed, and the file ends with a sealed
//!   end block that counts the blocks before it, so a file cut at its end reads as cut too.
//! - Deleted when the end pass is over (done or failed), when the meeting is deleted or keeps only its summary
//!   (`Vault::set_forget`), when the writer of the recording ends without a pass, and at launch (`AudioStore::open` empties
//!   the folder: what is there belongs to a process that died with its key).
//! - A write that fails (a full disk) ends the keeping: the file goes, the transcript keeps its live text, and a full disk
//!   is told to the person (`DISK_FULL`). Both channels are kept, silence included: about 64 KB a second (0.7 GB for 3 h).
//! - No path, id or title of it ever reaches a log.
//!
//! The dev-only copy for the speech benchmark (`keep.rs`, `LW_KEEP_SPEECH_AUDIO`) is apart and stays dev-only.

use super::super::{capture::Speaker, vault::crypto::{self, SecretKey}};
use crate::platform::{Code, SAMPLE_RATE};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};
use zeroize::Zeroizing;

const FOLDER_FILE_SUFFIX: &str = ".audio";
/// About a second of one channel per block.
const BLOCK_SAMPLES: usize = SAMPLE_RATE as usize;
/// A block on disk: its length, then nonce, ciphertext and tag. The length is checked before anything is read.
const MAX_SEALED: usize = 1 + 8 + 4 + 2 * 2 * BLOCK_SAMPLES + crypto::SEAL_OVERHEAD;
const SAMPLES_PER_MS: u64 = SAMPLE_RATE as u64 / 1000;
/// A frame that starts up to this late still follows the one before it in a block (the chunker's rule).
const FOLLOW_MS: u64 = 20;
/// The code of a pass that found no audio it could read.
pub const NO_AUDIO: Code = "meetingsTranscribeFailed";
/// The disk filled while the audio was kept: the transcript keeps its live text, and the person is told why.
pub const DISK_FULL: Code = "meetingsImproveDiskFull";
/// The channel byte of the last block: it says the file ends there, with the number of blocks before it.
const END: u8 = 0xff;

/// Why a recording has no audio for its pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lost {
    /// Deleted (the meeting went, or kept only its summary), never started, or a write failed.
    Gone,
    /// A write failed because the disk is full.
    DiskFull,
}

fn aad(index: u64) -> [u8; 16] {
    let mut aad = *b"lw-audio\0\0\0\0\0\0\0\0";
    aad[8..].copy_from_slice(&index.to_le_bytes());
    aad
}

fn channel(speaker: Speaker) -> u8 {
    u8::from(speaker == Speaker::Others)
}

/// The folder of the files and the recordings that write one now.
pub struct AudioStore {
    folder: PathBuf,
    recordings: Mutex<HashMap<String, Arc<Retained>>>,
}

/// The file of one recording and its key.
struct Retained {
    path: PathBuf,
    key: SecretKey,
    writing: Mutex<Writing>,
}

#[derive(Default)]
struct Writing {
    file: Option<BufWriter<File>>,
    blocks: u64,
    /// The frames of each channel that wait to fill a block: where they start, and the samples.
    pending: [Option<(u64, Vec<i16>)>; 2],
    /// The file is gone (deleted, or a write failed): frames are dropped.
    gone: bool,
    /// The write that failed found the disk full.
    full: bool,
}

impl AudioStore {
    /// The store in `folder`, which it prepares (0700) and empties: a file there is from a process that ended, and its key
    /// went with it.
    pub fn open(folder: PathBuf) -> Arc<Self> {
        let store = Arc::new(Self { folder, recordings: Mutex::default() });
        store.sweep();
        store
    }

    /// Deletes every audio file of the folder. Only at launch, before any recording.
    fn sweep(&self) {
        let Ok(entries) = std::fs::read_dir(&self.folder) else { return };
        for entry in entries.flatten() {
            if entry.file_name().to_str().is_some_and(|name| name.ends_with(FOLDER_FILE_SUFFIX)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Starts the file of a recording. A recording that cannot keep its audio still runs: only the end pass is lost.
    pub fn begin(&self, meeting: &str) -> Result<Recording, Code> {
        crate::preferences::prepare(&self.folder).map_err(|_| NO_AUDIO)?;
        let mut name = [0u8; 16];
        crypto::random(&mut name);
        let name: String = name.iter().map(|byte| format!("{byte:02x}")).collect();
        let path = self.folder.join(format!("{name}{FOLDER_FILE_SUFFIX}"));
        let file = crate::platform::open_private(&path, true).map_err(|_| NO_AUDIO)?;
        let retained = Arc::new(Retained { path, key: SecretKey::random(), writing: Mutex::new(Writing { file: Some(BufWriter::new(file)), ..Writing::default() }) });
        if let Some(old) = self.recordings.lock().unwrap().insert(meeting.to_owned(), retained.clone()) {
            old.delete();
        }
        Ok(Recording(retained))
    }

    /// Ends the writing of a recording and opens what it wrote for reading. The file stays until `discard`.
    pub fn finish(&self, meeting: &str) -> Result<Audio, Lost> {
        let retained = self.recordings.lock().unwrap().get(meeting).cloned().ok_or(Lost::Gone)?;
        retained.close()?;
        Ok(Audio(retained))
    }

    /// Deletes the audio of a meeting, if it has any: the pass is over, or the meeting is gone.
    pub fn discard(&self, meeting: &str) {
        if let Some(retained) = self.recordings.lock().unwrap().remove(meeting) {
            retained.delete();
        }
    }

    /// Whether any meeting keeps audio now: it records, or its end-of-meeting pass has not finished. A restart would lose it.
    pub fn holds_any(&self) -> bool {
        !self.recordings.lock().unwrap().is_empty()
    }

    /// Whether a meeting has audio now (for the tests of the lifecycle).
    #[cfg(test)]
    pub fn holds(&self, meeting: &str) -> bool {
        self.recordings.lock().unwrap().get(meeting).is_some_and(|retained| retained.path.exists())
    }

    #[cfg(test)]
    pub fn files(&self) -> usize {
        std::fs::read_dir(&self.folder).map(|entries| entries.flatten().count()).unwrap_or(0)
    }
}

/// The last holder of a recording's audio deletes it, whatever path let it go (a store dropped with the app).
impl Drop for Retained {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Retained {
    fn delete(&self) {
        let mut writing = self.writing.lock().unwrap();
        writing.gone = true;
        writing.file = None;
        writing.pending = [None, None];
        let _ = std::fs::remove_file(&self.path);
    }

    /// Writes what waits, seals the end block and closes the file.
    fn close(&self) -> Result<(), Lost> {
        let mut writing = self.writing.lock().unwrap();
        for at in 0..2 {
            if let Some((start, samples)) = writing.pending[at].take() {
                self.seal(&mut writing, at as u8, start, &samples);
            }
        }
        // The end block: a file cut at a block boundary has none, and reads as cut.
        let blocks = writing.blocks;
        self.seal_block(&mut writing, END, blocks, &[]);
        let flushed = writing.file.take().map(|mut file| file.flush());
        match flushed {
            _ if writing.full => Err(Lost::DiskFull),
            _ if writing.gone => Err(Lost::Gone),
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => {
                let full = error.kind() == std::io::ErrorKind::StorageFull;
                drop(writing);
                self.delete();
                Err(if full { Lost::DiskFull } else { Lost::Gone })
            }
            None => Err(Lost::Gone),
        }
    }

    fn seal(&self, writing: &mut Writing, channel: u8, start_ms: u64, samples: &[i16]) {
        if !samples.is_empty() {
            self.seal_block(writing, channel, start_ms, samples);
        }
    }

    fn seal_block(&self, writing: &mut Writing, channel: u8, start_ms: u64, samples: &[i16]) {
        if writing.gone {
            return;
        }
        let mut plain = Zeroizing::new(Vec::with_capacity(13 + samples.len() * 2));
        plain.push(channel);
        plain.extend_from_slice(&start_ms.to_le_bytes());
        plain.extend_from_slice(&(samples.len() as u32).to_le_bytes());
        for sample in samples {
            plain.extend_from_slice(&sample.to_le_bytes());
        }
        let sealed = crypto::seal(&self.key, &aad(writing.blocks), &plain);
        let written = match writing.file.as_mut() {
            Some(file) => file.write_all(&(sealed.len() as u32).to_le_bytes()).and_then(|()| file.write_all(&sealed)),
            None => Err(std::io::ErrorKind::NotFound.into()),
        };
        match written {
            Ok(()) => writing.blocks += 1,
            Err(error) => {
                // A disk that refuses the audio ends the keeping: the pass will say it has none, and why.
                writing.full = error.kind() == std::io::ErrorKind::StorageFull;
                writing.gone = true;
                writing.file = None;
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

/// What the reader of a recording writes through.
pub struct Recording(Arc<Retained>);

impl Recording {
    /// Adds a frame of a channel at `start_ms` of the meeting clock.
    pub fn frame(&self, speaker: Speaker, start_ms: u64, samples: &[f32]) {
        let retained = &self.0;
        let mut writing = retained.writing.lock().unwrap();
        if writing.gone {
            return;
        }
        let at = usize::from(channel(speaker));
        // A frame that does not follow the ones that wait (a pause of the recording) closes their block first.
        let follows = writing.pending[at].as_ref().is_none_or(|(start, held)| {
            let end = start + held.len() as u64 / SAMPLES_PER_MS;
            start_ms >= end.saturating_sub(FOLLOW_MS) && start_ms <= end + FOLLOW_MS
        });
        if !follows {
            if let Some((start, held)) = writing.pending[at].take() {
                retained.seal(&mut writing, at as u8, start, &held);
            }
        }
        let pending = writing.pending[at].get_or_insert_with(|| (start_ms, Vec::with_capacity(BLOCK_SAMPLES)));
        pending.1.extend(samples.iter().map(|sample| (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16));
        if pending.1.len() >= BLOCK_SAMPLES {
            if let Some((start, held)) = writing.pending[at].take() {
                retained.seal(&mut writing, at as u8, start, &held);
            }
        }
    }
}

/// One block of audio as it was recorded.
#[derive(Debug, PartialEq)]
pub struct Block {
    pub speaker: Speaker,
    pub start_ms: u64,
    pub samples: Vec<f32>,
}

/// The audio of a recording that ended, for the end pass.
pub struct Audio(Arc<Retained>);

impl Audio {
    /// The audio was discarded (the meeting was deleted, or kept only its summary): the pass stops and writes nothing.
    pub fn discarded(&self) -> bool {
        self.0.writing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).gone
    }

    /// Every block of one channel, in the order it was recorded. A block that does not open (a changed byte, a cut file)
    /// ends the reading with an error: the pass then keeps the live text.
    #[cfg(test)]
    pub fn blocks(&self, speaker: Speaker) -> Result<Vec<Block>, Code> {
        let mut out = Vec::new();
        self.read(|block| {
            if block.speaker == speaker {
                out.push(block);
            }
        })?;
        Ok(out)
    }

    /// Reads every block in order and hands each one over, so a long meeting is never all in memory at once. The file must
    /// end with its end block, right after the blocks it counts: a file cut anywhere reads as an error.
    pub fn read(&self, mut each: impl FnMut(Block)) -> Result<(), Code> {
        let retained = &self.0;
        let file = File::open(&retained.path).map_err(|_| NO_AUDIO)?;
        let mut reader = BufReader::new(file);
        let mut index = 0u64;
        loop {
            let mut length = [0u8; 4];
            match reader.read_exact(&mut length) {
                Ok(()) => {}
                Err(_) => return Err(NO_AUDIO),
            }
            let length = u32::from_le_bytes(length) as usize;
            if !(crypto::SEAL_OVERHEAD..=MAX_SEALED).contains(&length) {
                return Err(NO_AUDIO);
            }
            let mut sealed = vec![0u8; length];
            reader.read_exact(&mut sealed).map_err(|_| NO_AUDIO)?;
            let plain = crypto::open(&retained.key, &aad(index), &sealed).map_err(|_| NO_AUDIO)?;
            index += 1;
            let (head, body) = plain.split_at_checked(13).ok_or(NO_AUDIO)?;
            let start_ms = u64::from_le_bytes(head[1..9].try_into().map_err(|_| NO_AUDIO)?);
            let speaker = match head[0] {
                0 => Speaker::You,
                1 => Speaker::Others,
                // The end: it counts the blocks before it, and nothing may follow it.
                END if start_ms + 1 == index && body.is_empty() => {
                    let mut more = [0u8; 1];
                    return match reader.read(&mut more) {
                        Ok(0) => Ok(()),
                        _ => Err(NO_AUDIO),
                    };
                }
                _ => return Err(NO_AUDIO),
            };
            let count = u32::from_le_bytes(head[9..13].try_into().map_err(|_| NO_AUDIO)?) as usize;
            if body.len() != count * 2 {
                return Err(NO_AUDIO);
            }
            let samples = body.chunks_exact(2).map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / f32::from(i16::MAX)).collect();
            each(Block { speaker, start_ms, samples });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(name: &str) -> (Arc<AudioStore>, PathBuf) {
        let folder = crate::test_support::temp_root().join(format!("lw-audio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        (AudioStore::open(folder.clone()), folder)
    }

    #[test]
    fn the_audio_reads_back_sealed_on_disk_and_private() {
        let (store, folder) = store("round");
        let recording = store.begin("m1").unwrap();
        let tone: Vec<f32> = (0..16_000 * 3).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        for (i, frame) in tone.chunks(320).enumerate() {
            recording.frame(Speaker::Others, 1000 + i as u64 * 20, frame);
            recording.frame(Speaker::You, 1000 + i as u64 * 20, &vec![0.25; frame.len()]);
        }
        // A pause of the recording: the next frames start a block of their own.
        recording.frame(Speaker::Others, 60_000, &tone[..320]);
        let audio = store.finish("m1").expect("the audio is there");
        let others = audio.blocks(Speaker::Others).unwrap();
        assert_eq!(others.first().map(|block| block.start_ms), Some(1000));
        assert_eq!(others.last().map(|block| block.start_ms), Some(60_000));
        let heard: Vec<f32> = others.iter().filter(|block| block.start_ms < 60_000).flat_map(|block| block.samples.iter().copied()).collect();
        assert_eq!(heard.len(), tone.len());
        assert!(heard.iter().zip(&tone).all(|(a, b)| (a - b).abs() < 1e-4));
        assert_eq!(audio.blocks(Speaker::You).unwrap().iter().map(|block| block.samples.len()).sum::<usize>(), tone.len());
        // On disk: one file, 0600 in a 0700 folder, with a random name and no audio in the clear.
        let files: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().collect();
        assert_eq!(files.len(), 1);
        let name = files[0].file_name().into_string().unwrap();
        assert!(!name.contains("m1") && name.ends_with(".audio"));
        assert_eq!(crate::platform::file_mode(&files[0].path()).unwrap(), 0o600);
        assert_eq!(crate::platform::file_mode(&folder).unwrap(), 0o700);
        let bytes = std::fs::read(files[0].path()).unwrap();
        let quarter = (0.25f32 * f32::from(i16::MAX)).round() as i16;
        let plain = [quarter.to_le_bytes(), quarter.to_le_bytes(), quarter.to_le_bytes()].concat();
        assert!(!bytes.windows(plain.len()).any(|window| window == plain), "a constant tone would show in plain bytes");
        store.discard("m1");
        assert_eq!(store.files(), 0);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_changed_byte_or_another_key_reads_nothing() {
        let (store, folder) = store("tamper");
        let recording = store.begin("m1").unwrap();
        recording.frame(Speaker::You, 0, &vec![0.1; 32_000]);
        let audio = store.finish("m1").ok().unwrap();
        let path = std::fs::read_dir(&folder).unwrap().flatten().next().unwrap().path();
        let mut bytes = std::fs::read(&path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(audio.blocks(Speaker::You), Err(NO_AUDIO));
        store.discard("m1");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_file_cut_at_a_block_boundary_reads_as_cut() {
        let (store, folder) = store("cut");
        let recording = store.begin("m1").unwrap();
        for i in 0..150u64 {
            recording.frame(Speaker::You, i * 20, &[0.1; 320]);
        }
        let audio = store.finish("m1").ok().unwrap();
        assert_eq!(audio.blocks(Speaker::You).unwrap().len(), 3);
        // Drop whole records from the end: the end block first, then a block of audio too.
        let path = std::fs::read_dir(&folder).unwrap().flatten().next().unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        let mut ends = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            at += 4 + u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            ends.push(at);
        }
        assert_eq!(ends.len(), 4, "three blocks of audio and the end");
        for cut in [ends[2], ends[1]] {
            std::fs::write(&path, &bytes[..cut]).unwrap();
            assert_eq!(audio.blocks(Speaker::You), Err(NO_AUDIO));
        }
        // Something after the end block is not the file that was written either.
        let mut longer = bytes.clone();
        longer.extend_from_slice(&bytes[..ends[0]]);
        std::fs::write(&path, &longer).unwrap();
        assert_eq!(audio.blocks(Speaker::You), Err(NO_AUDIO));
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(audio.blocks(Speaker::You).unwrap().len(), 3);
        store.discard("m1");
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn launch_sweeps_what_a_dead_process_left_and_discard_deletes_the_file() {
        let (store, folder) = store("sweep");
        let recording = store.begin("m1").unwrap();
        recording.frame(Speaker::You, 0, &vec![0.1; 32_000]);
        assert!(store.holds("m1"));
        // The process is killed with the recording's file on disk (no destructor runs); its key is gone with it.
        drop(recording);
        std::mem::forget(store);
        assert_eq!(std::fs::read_dir(&folder).unwrap().flatten().count(), 1);
        let again = AudioStore::open(folder.clone());
        assert_eq!(again.files(), 0, "the next launch deletes it");
        // Discard: a deleted meeting, or a recording that never got its pass.
        let recording = again.begin("m2").unwrap();
        recording.frame(Speaker::Others, 0, &vec![0.1; 1000]);
        again.discard("m2");
        assert!(!again.holds("m2"));
        assert_eq!(again.files(), 0);
        // Frames after the discard go nowhere.
        recording.frame(Speaker::Others, 100, &vec![0.1; 1000]);
        assert_eq!(again.files(), 0);
        assert_eq!(again.finish("m2").err(), Some(Lost::Gone));
        let _ = std::fs::remove_dir_all(folder);
    }
}
