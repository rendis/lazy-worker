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
//! - Started with the argument `embed`, the helper loads an embedding model instead (EmbeddingGemma): the context makes
//!   embeddings with the pooling that the model file names, one sequence for each text, each text tokenized as plain text
//!   and cut to `EMBED_TOKENS`. It answers `Embed` requests only, and a writing helper answers `Complete` only.
//!
//! - Started with the argument `vision`, the helper loads Qwen3-VL (descriptor 3) with its projector (descriptor 4) through
//!   llama.cpp's `mtmd`, and answers `Look` requests only: one picture in, `Seen` out (`vision.rs`). It keeps no picture.
//!
//! This is not the binary of S3: llama.cpp and whisper.cpp each carry a copy of ggml, and two copies in one program clash.

mod vision;

use llama_cpp_2::{
    context::params::LlamaContextParams,
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{params::LlamaModelParams, LlamaModel},
    mtmd::{mtmd_default_marker, MtmdBitmap, MtmdContext, MtmdContextParams, MtmdInputText},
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

/// Embedding: the tokens that one text keeps, the texts that share one decode, and the tokens of one decode.
const EMBED_TOKENS: usize = 512;
const EMBED_SEQUENCES: usize = 8;
const EMBED_BATCH: u32 = 4096;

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

/// Room for the picture (up to 1024 by 768 pixels is 768 tokens), the question and the short answer.
const VISION_CONTEXT: u32 = 4096;
const VISION_ANSWER_TOKENS: u32 = 160;

/// Reads one picture: `Seen`, or a failure when the model did not give a clear answer.
fn look(model: &LlamaModel, projector: &mut MtmdContext, context: &mut llama_cpp_2::context::LlamaContext, width: u32, height: u32, rgb: &[u8]) -> LlmAnswer {
    let Ok(bitmap) = MtmdBitmap::from_image_data(width, height, rgb) else { return failed("meetingsEngineFailed") };
    context.clear_kv_cache();
    // Qwen's chat format. The picture takes the place of the marker, and mtmd adds the start and end of vision itself.
    let text = format!("<|im_start|>user\n{}{}<|im_end|>\n<|im_start|>assistant\n", mtmd_default_marker(), vision::PROMPT);
    let Ok(chunks) = projector.tokenize(MtmdInputText { text, add_special: true, parse_special: true }, &[&bitmap]) else { return failed("meetingsEngineFailed") };
    let Ok(mut position) = chunks.eval_chunks(projector, context, 0, 0, BATCH as i32, true) else { return failed("meetingsEngineFailed") };
    let vocab = model.vocab();
    let mut sampler = LlamaSampler::greedy();
    let mut batch = LlamaBatch::new(1, 1);
    let mut bytes = Vec::new();
    for _ in 0..VISION_ANSWER_TOKENS {
        let token = sampler.sample(context, -1);
        sampler.accept(token);
        if vocab.is_eog(token) {
            break;
        }
        bytes.extend(vocab.token_to_piece(token, false, None));
        batch.clear();
        if batch.add(token, position, &[0], true).is_err() || context.decode(&mut batch).is_err() {
            return failed("meetingsEngineFailed");
        }
        position += 1;
    }
    match vision::parse(&String::from_utf8_lossy(&bytes)) {
        Some(seen) => LlmAnswer::Seen { shared: seen.shared, people: seen.people, rect: seen.rect },
        None => failed("meetingsEngineFailed"),
    }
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
    let mode = std::env::args().nth(1);
    let embedding = mode.as_deref() == Some("embed");
    let seeing = mode.as_deref() == Some("vision");
    let parameters = if seeing {
        LlamaContextParams::default().with_n_ctx(NonZeroU32::new(VISION_CONTEXT)).with_n_batch(BATCH)
    } else if embedding {
        LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(EMBED_BATCH))
            .with_n_batch(EMBED_BATCH)
            .with_n_ubatch(EMBED_BATCH)
            .with_n_seq_max(EMBED_SEQUENCES as u32)
            .with_embeddings(true)
    } else {
        LlamaContextParams::default().with_n_ctx(NonZeroU32::new(CONTEXT)).with_n_batch(BATCH)
    };
    let mut context = match model.new_context(&backend, parameters) {
        Ok(context) => context,
        Err(_) => {
            let _ = write_answer(&mut output, &failed("meetingsModelLoadFailed"));
            return;
        }
    };
    let mut projector = if seeing {
        let params = MtmdContextParams { print_timings: false, n_threads: 4, ..MtmdContextParams::default() };
        match MtmdContext::init_from_file(&format!("/dev/fd/{}", FIRST_MODEL_FD + 1), &model, &params) {
            Ok(projector) if projector.support_vision() => Some(projector),
            _ => {
                let _ = write_answer(&mut output, &failed("meetingsModelLoadFailed"));
                return;
            }
        }
    } else {
        None
    };
    if write_answer(&mut output, &LlmAnswer::Ready { sandboxed: sandboxed() }).is_err() {
        return;
    }
    // Any frame that breaks the rules, and the end of the input, end the helper.
    while let Ok(Some(request)) = read_request(&mut input) {
        let reply = match request {
            LlmRequest::Quit => break,
            LlmRequest::Look { width, height, rgb } if seeing => match projector.as_mut() {
                Some(projector) => look(&model, projector, &mut context, width, height, &rgb),
                None => failed("meetingsEngineFailed"),
            },
            LlmRequest::Complete { parts, max_tokens } if !embedding && !seeing => complete(&model, &mut context, &parts, max_tokens),
            LlmRequest::Embed { texts } if embedding => embed(&model, &mut context, &texts),
            _ => failed("meetingsEngineFailed"),
        };
        if write_answer(&mut output, &reply).is_err() {
            break;
        }
    }
    // The projector, the context, the model, the backend: ggml aborts a program that exits with a context still open.
    drop(projector);
    // The context goes before the model and the backend: ggml aborts a program that exits with a context still open.
    drop(context);
}
