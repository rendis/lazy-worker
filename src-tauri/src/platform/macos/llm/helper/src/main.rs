//! The model helper of Meetings (llama.cpp, Metal), inside the App Sandbox with no network (`sandbox.entitlements`), as
//! `poc/meetings/p4-helper` proved for the model helper of S3. It writes no summaries: the engine the person chose does.
//!
//! - The model arrives as the open descriptor 3. The helper opens no file by name: `/dev/fd/3` is how llama.cpp reads a
//!   descriptor.
//! - Requests come on the standard input and answers go on the standard output, in the frames of `meetings-wire`
//!   (`llm`). Standard output is moved to a private descriptor first, so nothing a library prints can break a frame.
//! - The helper keeps nothing between requests but the loaded model, and writes nothing to the disk.
//!
//! - Started with the argument `embed`, the helper loads an embedding model (EmbeddingGemma): the context makes
//!   embeddings with the pooling that the model file names, one sequence for each text, each text tokenized as plain text
//!   (special tokens off, so markup in speech stays text) and cut to `EMBED_TOKENS`. It answers `Embed` requests only.
//!
//! This is not the binary of S3: llama.cpp and whisper.cpp each carry a copy of ggml, and two copies in one program clash.

use llama_cpp_2::{
    context::params::LlamaContextParams,
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{params::LlamaModelParams, LlamaModel},
    token::LlamaToken,
};
use meetings_wire::{
    llm::{read_request, write_answer, LlmAnswer, LlmRequest},
    FIRST_MODEL_FD,
};
use std::{
    fs::File,
    io::{self, BufReader},
    num::NonZeroU32,
    os::fd::FromRawFd,
};

/// Embedding: the tokens that one text keeps, the texts that share one decode, and the tokens of one decode.
const EMBED_TOKENS: usize = 512;
const EMBED_SEQUENCES: usize = 8;
const EMBED_BATCH: u32 = 4096;

fn failed(code: &str) -> LlmAnswer {
    LlmAnswer::Failed { code: code.into() }
}

/// The vectors of `texts`, each of length 1, in one flat list.
fn embed(model: &LlamaModel, context: &mut llama_cpp_2::context::LlamaContext, texts: &[String]) -> LlmAnswer {
    let vocab = model.vocab();
    let dim = model.n_embd_out().max(0) as usize;
    let mut flat = Vec::with_capacity(dim * texts.len());
    let mut batch = LlamaBatch::new(EMBED_BATCH as usize, EMBED_SEQUENCES as i32);
    let mut tokenized = texts
        .iter()
        .map(|text| {
            // The text is plain text, so special tokens in it stay text. The model's own start (and end) token is added.
            let mut tokens = vocab.tokenize(text.as_bytes(), true, false);
            if tokens.len() > EMBED_TOKENS {
                let last = tokens[tokens.len() - 1];
                tokens.truncate(EMBED_TOKENS - 1);
                tokens.push(last);
            }
            tokens
        })
        .peekable();
    while tokenized.peek().is_some() {
        // One decode takes whole texts, as many as fit.
        let mut group: Vec<Vec<LlamaToken>> = Vec::new();
        let mut used = 0;
        while let Some(tokens) = tokenized.next_if(|tokens| group.len() < EMBED_SEQUENCES && (group.is_empty() || used + tokens.len() <= EMBED_BATCH as usize)) {
            used += tokens.len();
            group.push(tokens);
        }
        context.clear_kv_cache();
        batch.clear();
        for (seq, tokens) in group.iter().enumerate() {
            if batch.add_sequence(tokens, seq as i32, true).is_err() {
                return failed("meetingsEngineFailed");
            }
        }
        if context.decode(&mut batch).is_err() {
            return failed("meetingsEngineFailed");
        }
        for seq in 0..group.len() {
            let Ok(vector) = context.embeddings_seq_ith(seq as i32) else { return failed("meetingsEngineFailed") };
            let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
            if vector.len() != dim || dim == 0 || !norm.is_finite() || norm == 0.0 {
                return failed("meetingsEngineFailed");
            }
            flat.extend(vector.iter().map(|x| x / norm));
        }
    }
    LlmAnswer::Embedded { dim: dim as u32, vectors: flat }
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
    if std::env::args().nth(1).as_deref() != Some("embed") {
        let _ = write_answer(&mut output, &failed("meetingsModelLoadFailed"));
        return;
    }
    let parameters = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(EMBED_BATCH))
        .with_n_batch(EMBED_BATCH)
        .with_n_ubatch(EMBED_BATCH)
        .with_n_seq_max(EMBED_SEQUENCES as u32)
        .with_embeddings(true);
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
            LlmRequest::Embed { texts } => embed(&model, &mut context, &texts),
        };
        if write_answer(&mut output, &reply).is_err() {
            break;
        }
    }
    // The context goes before the model and the backend: ggml aborts a program that exits with a context still open.
    drop(context);
}
