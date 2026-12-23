//! The speakers helper of Meetings on Linux: who speaks when in the meeting channel, with speakrs (pyannote segmentation,
//! WeSpeaker embeddings, PLDA and VBx clustering), on the processor alone. It confines itself before it reads anything
//! (`src/platform/unix/helpers/confined`), gets the files of the models as descriptors 3 and up, and talks in the frames of
//! `meetings_wire::speakers`, as the helper of macOS does (`src/platform/macos/speakers/helper`).
//!
//! The slow part looks at the audio in windows of 10 s, and a window depends on nothing else. So a thread of its own
//! measures each window once, as soon as its audio is in, while the meeting goes on. A `refresh` only groups the voices of
//! what is measured, and measures the last seconds. Nobody waits for a whole meeting at its end.

mod stream;
mod voices;
mod worker;

use confined::{enter, take_output};
use meetings_wire::{
    read_frame,
    speakers::{read_speakers_request, write_speakers_answer, SpeakersAnswer, SpeakersRequest},
    FIRST_MODEL_FD, REQUEST,
};
use std::{fs::File, io::BufReader, process::ExitCode, sync::Arc};
use stream::Stream;
use voices::{Models, Voices};
use worker::Worker;

/// Meetings runs next to the program of the call, which goes first.
const PATIENCE: i32 = 10;

fn failed(code: &str) -> SpeakersAnswer {
    SpeakersAnswer::Failed { code: code.to_owned() }
}

fn main() -> ExitCode {
    let sandboxed = enter(FIRST_MODEL_FD);
    let mut output = take_output();
    // SAFETY: a plain call that changes only the priority of this program.
    unsafe { libc::nice(PATIENCE) };
    match serve(&mut output, sandboxed) {
        Some(()) => ExitCode::SUCCESS,
        None => ExitCode::FAILURE,
    }
}

/// Answers the app until it says `quit`. `None` when the app went away or broke the protocol.
fn serve(output: &mut File, sandboxed: bool) -> Option<()> {
    let stream = Arc::new(Stream::default());
    let loaded = Models::stage().and_then(|models| Ok((Worker::start(&models, stream.clone())?, Voices::load(&models)?)));
    let Ok((worker, mut voices)) = loaded else {
        let _ = write_speakers_answer(output, &failed("meetingsModelLoadFailed"));
        return None;
    };
    write_speakers_answer(output, &SpeakersAnswer::Ready { sandboxed }).ok()?;
    let mut input = BufReader::new(std::io::stdin().lock());
    loop {
        let (kind, payload) = read_frame(&mut input).ok().flatten()?;
        if kind != REQUEST {
            return None;
        }
        let (request, samples) = read_speakers_request(&payload).ok()?;
        let answer = match request {
            SpeakersRequest::Listen => match stream.append(&samples) {
                Some(heard_ms) => {
                    worker.heard();
                    SpeakersAnswer::Kept { heard_ms }
                }
                None => failed("meetingsSpeakersFull"),
            },
            SpeakersRequest::Refresh => match worker.refresh() {
                Ok(found) => {
                    voices.known = found.voices;
                    SpeakersAnswer::Turns { turns: found.turns }
                }
                Err(_) => failed("meetingsSpeakersFailed"),
            },
            SpeakersRequest::Who { spans } => match voices.who(&stream, &spans) {
                Ok(found) => {
                    let (speakers, scores) = found.into_iter().map(Option::unzip).unzip();
                    SpeakersAnswer::Speakers { speakers, scores }
                }
                Err(_) => failed("meetingsSpeakersFailed"),
            },
            SpeakersRequest::Quit => return Some(()),
        };
        write_speakers_answer(output, &answer).ok()?;
    }
}
