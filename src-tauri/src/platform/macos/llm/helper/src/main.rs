//! The local engine of Meetings. It runs Gemma 4 E4B (llama.cpp, Metal) for the app inside the App Sandbox with no
//! network (`sandbox.entitlements`), as `poc/meetings/p4-helper` proved for the model helper of S3.
//!
//! - The model arrives as the open descriptor 3. The helper opens no file by name: `/dev/fd/3` is how llama.cpp reads a
//!   descriptor.
//! - Requests come on the standard input and answers go on the standard output, in the frames of `meetings-wire`
//!   (`llm`). Standard output is moved to a private descriptor first, so nothing a library prints can break a frame.
//! - A prompt is built from parts. Our own parts are trusted: their special tokens count. A part from the meeting is
//!   tokenized with special tokens off, so `<|turn>` in speech or on a slide stays plain text (p4 and p6 found that a
//!   prompt tokenized whole lets such text act as markup). The chat format is Gemma 4's with its reasoning off: no
//!   system turn and no thought channel (p4 and p6).
//! - The helper keeps nothing between requests but the loaded model, and writes nothing to the disk.
//!
//! This is not the binary of S3: llama.cpp and whisper.cpp each carry a copy of ggml, and two copies in one program clash.

use llama_cpp_2::{
    context::params::LlamaContextParams,
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{params::LlamaModelParams, LlamaModel},
    sampling::LlamaSampler,
    token::LlamaToken,
};
use meetings_wire::{
    llm::{read_request, write_answer, LlmAnswer, LlmRequest, Part},
    FIRST_MODEL_FD,
};
use std::{
    fs::File,
    io::{self, BufReader},
    num::NonZeroU32,
    os::fd::FromRawFd,
};

/// Room for the prompt and the answer together. The app cuts a long meeting into windows that fit.
const CONTEXT: u32 = 32768;
const BATCH: u32 = 2048;

const USER_TURN: &str = "<|turn>user\n";
const MODEL_TURN: &str = "<turn|>\n<|turn>model\n";

fn failed(code: &str) -> LlmAnswer {
    LlmAnswer::Failed { code: code.into() }
}

/// The prompt as tokens: the chat format is trusted, each part follows its own rule.
fn tokens(model: &LlamaModel, parts: &[Part]) -> Vec<LlamaToken> {
    let vocab = model.vocab();
    let mut all = Vec::new();
    // The first piece gets the start of text that the model asks for.
    all.extend(vocab.tokenize(USER_TURN.as_bytes(), true, true));
    for part in parts {
        all.extend(vocab.tokenize(part.text.as_bytes(), false, part.trusted));
    }
    all.extend(vocab.tokenize(MODEL_TURN.as_bytes(), false, true));
    all
}

fn complete(model: &LlamaModel, context: &mut llama_cpp_2::context::LlamaContext, parts: &[Part], max_tokens: u32) -> LlmAnswer {
    let prompt = tokens(model, parts);
    if prompt.len() as u32 + max_tokens > CONTEXT {
        return failed("meetingsEngineTooLong");
    }
    context.clear_kv_cache();
    let mut batch = LlamaBatch::new(BATCH as usize, 1);
    let last = prompt.len() - 1;
    for (start, chunk) in prompt.chunks(BATCH as usize).enumerate() {
        batch.clear();
        for (offset, token) in chunk.iter().enumerate() {
            let at = start * BATCH as usize + offset;
            if batch.add(*token, at as i32, &[0], at == last).is_err() {
                return failed("meetingsEngineFailed");
            }
        }
        if context.decode(&mut batch).is_err() {
            return failed("meetingsEngineFailed");
        }
    }
    let vocab = model.vocab();
    let mut sampler = LlamaSampler::greedy();
    let mut bytes = Vec::new();
    let mut position = prompt.len() as i32;
    let mut written = 0u32;
    while written < max_tokens {
        let token = sampler.sample(context, batch.n_tokens() - 1);
        sampler.accept(token);
        if vocab.is_eog(token) {
            break;
        }
        bytes.extend(vocab.token_to_piece(token, false, None));
        written += 1;
        batch.clear();
        if batch.add(token, position, &[0], true).is_err() || context.decode(&mut batch).is_err() {
            return failed("meetingsEngineFailed");
        }
        position += 1;
    }
    LlmAnswer::Done { text: String::from_utf8_lossy(&bytes).into_owned(), prompt_tokens: prompt.len() as u32, output_tokens: written }
}

/// Whether the system refuses this program a network socket, which the sandbox does.
fn sandboxed() -> bool {
    std::net::UdpSocket::bind(("127.0.0.1", 0)).is_err()
}

/// Gives the protocol a private copy of standard output and points descriptor 1 at nowhere.
fn take_output() -> File {
    // SAFETY: dup makes a new descriptor that this function owns; the others are plain calls on the standard ones.
    unsafe {
        let own = libc::dup(1);
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY);
        if null >= 0 {
            libc::dup2(null, 1);
            libc::close(null);
        }
        File::from_raw_fd(own)
    }
}

fn main() {
    let mut output = take_output();
    let mut input = BufReader::new(io::stdin().lock());
    let mut backend = match LlamaBackend::init() {
        Ok(backend) => backend,
        Err(_) => {
            let _ = write_answer(&mut output, &failed("meetingsModelLoadFailed"));
            return;
        }
    };
    backend.void_logs();
    let path = format!("/dev/fd/{FIRST_MODEL_FD}");
    let model = match LlamaModel::load_from_file(&backend, &path, &LlamaModelParams::default().with_n_gpu_layers(999)) {
        Ok(model) => model,
        Err(_) => {
            let _ = write_answer(&mut output, &failed("meetingsModelLoadFailed"));
            return;
        }
    };
    let parameters = LlamaContextParams::default().with_n_ctx(NonZeroU32::new(CONTEXT)).with_n_batch(BATCH);
    let mut context = match model.new_context(&backend, parameters) {
        Ok(context) => context,
        Err(_) => {
            let _ = write_answer(&mut output, &failed("meetingsModelLoadFailed"));
            return;
        }
    };
    if write_answer(&mut output, &LlmAnswer::Ready { sandboxed: sandboxed() }).is_err() {
        return;
    }
    // Any frame that breaks the rules, and the end of the input, end the helper.
    while let Ok(Some(request)) = read_request(&mut input) {
        let reply = match request {
            LlmRequest::Quit => break,
            LlmRequest::Complete { parts, max_tokens } => complete(&model, &mut context, &parts, max_tokens),
        };
        if write_answer(&mut output, &reply).is_err() {
            break;
        }
    }
    // The context goes before the model and the backend: ggml aborts a program that exits with a context still open.
    drop(context);
}
