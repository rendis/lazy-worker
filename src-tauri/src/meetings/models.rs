//! The models that transcription needs, downloaded on demand by the app (never by the helper) from the official
//! repositories, pinned by address and SHA-256, into the app's config folder. They are public files, not meeting data.
//!
//! - Speech: Whisper large-v3-turbo (ggml), from `ggerganov/whisper.cpp` at a pinned commit (`poc/meetings/p1-models`).
//!   Cohere Transcribe 2.0 Nano is an optional local model from Cohere Labs. Parakeet TDT 0.6B v3 keeps up with a meeting on
//!   the processor alone, so Linux starts with it.
//! - Search: EmbeddingGemma 300M (Q8_0), from `ggml-org/embeddinggemma-300M-GGUF` at a pinned commit. It comes when the
//!   person turns on search by meaning.
//! - Voices: the pyannote segmentation model and the WeSpeaker ResNet34 embedding model, from the official
//!   `k2-fsa/sherpa-onnx` releases (`poc/meetings/p8-speaker-names`). The segmentation model comes in a `tar.bz2`.
//! - Voice activity: the Silero VAD model that the same releases carry (`asr-models/silero_vad.onnx`), which tells speech
//!   from noise before the transcriber hears a chunk.
//!
//! - Shared screens: the YuNet face detector (`face_detection_yunet_2023mar.onnx` of OpenCV Zoo, MIT, at a pinned commit),
//!   the gate that drops a picture with a face. It comes when the person turns on shared screens, and loads only while a
//!   recording with shared screens runs. Whether a window shows shared content, and where, is the engine's job
//!   (`Role::Slides`).
//!
//! A download writes `<file>.part`, checks size and hash, then renames, so a half file never counts. A download that is
//! cut (a stall, a lost connection) leaves its `.part`, and the next try asks the host for the rest with `Range`; the
//! hash of the whole file decides at the end. Before a recording the app checks each file once more through the
//! descriptor that it hands to the helper (`open_for`), and a file that does not match is deleted.

use super::{model::{ModelKind, ModelState, ModelStatus, Models}, settings::TranscriptionEngine};
use crate::platform::{meeting_screen::ScreenModels, Code, Language, ModelFiles, SpeakerEngine, SpeakerModels, SpeechFiles};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, AtomicU8, Ordering},
        Arc, LazyLock, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

pub const MISSING: Code = "meetingsModelsMissing";
pub const CORRUPT: Code = "meetingsModelCorrupt";
pub const DOWNLOAD_FAILED: Code = "meetingsModelDownloadFailed";
pub const BUSY: Code = "meetingsModelBusy";

/// A read of the body that waits this long means the connection stalled.
const STALL: Duration = Duration::from_secs(30);
/// How many times one file asks again for the rest after a cut connection.
const RETRIES: u32 = 5;
/// What a running download is asked to do (the `AtomicU8` of its entry in `Shared::running`): go on, pause (keep the part), or cancel (delete it).
/// A failed download tries again by itself. A test never waits for one: there a failure ends the download.
const RETRY_ALONE: bool = !cfg!(test);

/// How long a failed download waits before try `attempt` (from 0): 10 s, 30 s, 2 min, 10 min, then every hour, so a
/// source that stays wrong costs one download an hour at most.
fn retry_after(attempt: u32) -> Duration {
    Duration::from_secs(match attempt {
        0 => 10,
        1 => 30,
        2 => 120,
        3 => 600,
        _ => 3600,
    })
}

/// The folder of the retired summary model (`ModelStore::remove_retired`).
/// The files and folders of models that the app no longer uses, relative to the models folder. `engine/` held only Gemma 4 E4B
/// (Q8_0 and Q4_0, with their `.part`), the summary model that Meetings shipped until it let the person choose the engine. The
/// two `screens/` files are Qwen3-VL 4B and its projector, which looked at shared screens until the engine did.
const RETIRED: &[&str] = &[
    "engine",
    "screens/Qwen3VL-4B-Instruct-Q4_K_M.gguf",
    "screens/Qwen3VL-4B-Instruct-Q4_K_M.part",
    "screens/mmproj-Qwen3VL-4B-Instruct-Q8_0.gguf",
    "screens/mmproj-Qwen3VL-4B-Instruct-Q8_0.part",
];

const GO: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

/// A file that the app needs, and where it comes from.
pub struct Item {
    /// Under the models folder.
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
    /// When the address serves an archive: its hash and size, and the member that is the file.
    pub archive: Option<Archive>,
}

pub struct Archive {
    pub sha256: &'static str,
    pub size: u64,
    pub member: &'static str,
}

pub const SPEECH: Item = Item {
    file: "speech/ggml-large-v3-turbo.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo.bin",
    sha256: "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69",
    size: 1_624_555_275,
    archive: None,
};

// Cohere Labs' Apache-2.0 Nano checkpoint, pinned to the revision used by cohere-asr.c.
pub const COHERE_WEIGHTS: Item = Item {
    file: "speech/cohere-nano/model.safetensors",
    url: "https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano/resolve/5c711e69110b7a9759876fe2e1ad4d831ab7bdc8/model.safetensors",
    sha256: "4b59b6cec716eb988ac7e2e519293d42c5ddd6c615f58914849508f6d2bedc14",
    size: 912_147_414,
    archive: None,
};
pub const COHERE_TOKENIZER: Item = Item {
    file: "speech/cohere-nano/tokenizer.json",
    url: "https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano/resolve/5c711e69110b7a9759876fe2e1ad4d831ab7bdc8/tokenizer.json",
    sha256: "e1d0e811976d86979b8d4320d26b52c626b45588b1d9bb39846613bdb054fee5",
    size: 1_816_684,
    archive: None,
};
pub const COHERE_ALIGNMENT: Item = Item {
    file: "speech/cohere-nano/alignment_tokenizer/tokenizer.json",
    url: "https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano/resolve/5c711e69110b7a9759876fe2e1ad4d831ab7bdc8/alignment_tokenizer/tokenizer.json",
    sha256: "f8cc0473d6eddf38289a2084c3a12bbf211911ff95819fe5f3ee43c113bb1587",
    size: 1_639_617,
    archive: None,
};

// NVIDIA's Parakeet TDT 0.6B v3 (CC-BY-4.0) as the maintainer of sherpa-onnx converted it, at a pinned commit.
pub const PARAKEET_ENCODER: Item = Item {
    file: "speech/parakeet/encoder.int8.onnx",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/47ae16ffe8296c615b38407145d645adf5f9e8c0/encoder.int8.onnx",
    sha256: "269c3819b33395c9a85b68afa6378d76cb52ccb2f38cb9e657285c23e0a1ebe8",
    size: 653_312_901,
    archive: None,
};
pub const PARAKEET_DECODER: Item = Item {
    file: "speech/parakeet/decoder.int8.onnx",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/47ae16ffe8296c615b38407145d645adf5f9e8c0/decoder.int8.onnx",
    sha256: "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5",
    size: 11_845_274,
    archive: None,
};
pub const PARAKEET_JOINER: Item = Item {
    file: "speech/parakeet/joiner.int8.onnx",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/47ae16ffe8296c615b38407145d645adf5f9e8c0/joiner.int8.onnx",
    sha256: "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98",
    size: 6_355_277,
    archive: None,
};
pub const PARAKEET_TOKENS: Item = Item {
    file: "speech/parakeet/tokens.txt",
    url: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/47ae16ffe8296c615b38407145d645adf5f9e8c0/tokens.txt",
    sha256: "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d",
    size: 93_939,
    archive: None,
};

pub const VOICE_SEGMENTATION: Item = Item {
    file: "voices/segmentation.onnx",
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2",
    sha256: "220ad67ca923bef2fa91f2390c786097bf305bceb5e261d4af67b38e938e1079",
    size: 5_992_913,
    archive: Some(Archive {
        sha256: "24615ee884c897d9d2ba09bb4d30da6bb1b15e685065962db5b02e76e4996488",
        size: 6_958_444,
        member: "sherpa-onnx-pyannote-segmentation-3-0/model.onnx",
    }),
};

pub const VOICE_EMBEDDING: Item = Item {
    file: "voices/embedding.onnx",
    // The export that says how to normalize its input (`feature_normalize_type=global-mean`, k2-fsa/sherpa-onnx#4405). Without
    // that line, which the one before 2026-12-07 lacked, sherpa-onnx skips the step and strangers sound alike.
    url: "https://huggingface.co/csukuangfj/speaker-embedding-models/resolve/7829dca2f727a909e19d85983779c16db91a8f98/wespeaker_en_voxceleb_resnet34_LM.onnx",
    sha256: "ce2c5db3fb2c438f1d58de35577c951bc27ea0d41ef74968de4a480a1a59e39b",
    size: 26_530_589,
    archive: None,
};

/// The Silero voice activity model that sherpa-onnx documents (`silero_vad.onnx`, window of 512 samples at 16 kHz). The
/// release tag is mutable, so the hash is what pins it.
pub const VOICE_ACTIVITY: Item = Item {
    file: "voices/activity.onnx",
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx",
    sha256: "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6",
    size: 643_854,
    archive: None,
};

/// EmbeddingGemma 300M, which finds meetings by meaning (`meetings::search`). The official ggml-org repository at the
/// commit that the lock file pins. Ungated.
pub const EMBEDDING: Item = Item {
    file: "search/embeddinggemma-300M-Q8_0.gguf",
    url: "https://huggingface.co/ggml-org/embeddinggemma-300M-GGUF/resolve/0f741b5a6585bd53aeb15cd1372c56f2a0f65e12/embeddinggemma-300M-Q8_0.gguf",
    sha256: "b5ce9d77a3fc4b3b39ccb5643c36777911cc4eb46a66962eadfa3f5f60490d63",
    size: 333_590_944,
    archive: None,
};

pub const EMBEDDING_FILES: [&Item; 1] = [&EMBEDDING];

/// YuNet, the face detector of the gate, from OpenCV Zoo at commit `3cc26e7f`.
pub const SCREEN_FACES: Item = Item {
    file: "screens/face_detection_yunet_2023mar.onnx",
    url: "https://huggingface.co/opencv/face_detection_yunet/resolve/3cc26e7f1014a5ee5d74a42acee58bafc9d0a310/face_detection_yunet_2023mar.onnx",
    sha256: "8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4",
    size: 232_589,
    archive: None,
};

pub const SCREEN_FILES: [&Item; 1] = [&SCREEN_FACES];
/// The models of who speaks when (`platform::Speakers`): FluidAudio's offline diarization as Core ML models, pyannote
/// community-1 segmentation, a filter bank, WeSpeaker ResNet34 and PLDA, from the commit that FluidAudio v0.18.5 reads.
/// They are files of the folders that Core ML compiled, in the order of `meetings_wire::speakers::MODEL_FILES`.
/// Read 2026-12-07.
const FLUIDAUDIO: [Item; 21] = [
    Item { file: "speakers/Segmentation.mlmodelc/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Segmentation.mlmodelc/coremldata.bin", sha256: "ea51481b8bd3e496ad3cf16f066ddaa37f20e8772eaac76b3393c28de20e06bc", size: 812, archive: None },
    Item { file: "speakers/Segmentation.mlmodelc/metadata.json", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Segmentation.mlmodelc/metadata.json", sha256: "88dbf0b07208fe142e1729c2b4c974ad3599fcb2ae5d5f18fce782b225384124", size: 3410, archive: None },
    Item { file: "speakers/Segmentation.mlmodelc/model.mil", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Segmentation.mlmodelc/model.mil", sha256: "d37e4ce30b406a6b34f765f769b9baed3178cc0c2b2e299c641daa43a052dd3f", size: 43063, archive: None },
    Item { file: "speakers/Segmentation.mlmodelc/weights/weight.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Segmentation.mlmodelc/weights/weight.bin", sha256: "c3189a64946c75bc24fcb98afe89ad78c52bdbadfdf65e857fb1b81e2cc9fbb2", size: 5959360, archive: None },
    Item { file: "speakers/Segmentation.mlmodelc/analytics/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Segmentation.mlmodelc/analytics/coremldata.bin", sha256: "64265f8e7ad41a5f68d630c15288c2499cca5892ad49e20096819cdeac004cdb", size: 243, archive: None },
    Item { file: "speakers/FBank.mlmodelc/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/FBank.mlmodelc/coremldata.bin", sha256: "57ac436bb0671cbb5527a339134d695f752eb77f7a18966b93c6835335595759", size: 853, archive: None },
    Item { file: "speakers/FBank.mlmodelc/metadata.json", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/FBank.mlmodelc/metadata.json", sha256: "2623785f5d186893b82d01e84aa33a7704ef763c3309e02055f22dc9d871ce9a", size: 3409, archive: None },
    Item { file: "speakers/FBank.mlmodelc/model.mil", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/FBank.mlmodelc/model.mil", sha256: "27aaeb21569e81bdbe2eef87789f50a37cfea800039bd134448a9417de2f30ed", size: 15667, archive: None },
    Item { file: "speakers/FBank.mlmodelc/weights/weight.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/FBank.mlmodelc/weights/weight.bin", sha256: "9e83fdd3ea78064b078069e4d9141603c61c47a27fd19e7e3142ff7476f8db36", size: 1776896, archive: None },
    Item { file: "speakers/FBank.mlmodelc/analytics/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/FBank.mlmodelc/analytics/coremldata.bin", sha256: "0e8bd3a8b82ac123580989f490e4d9245127c535857630b543311268accc3f0a", size: 243, archive: None },
    Item { file: "speakers/Embedding.mlmodelc/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Embedding.mlmodelc/coremldata.bin", sha256: "4a705bac27d151d9642f37609296042a15602a42253039e0921dc9e75da7e004", size: 704, archive: None },
    Item { file: "speakers/Embedding.mlmodelc/metadata.json", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Embedding.mlmodelc/metadata.json", sha256: "1854371eb6b438fb8aeac96afb45c999af7902581c06afdfcd7ff3cb1ce66be5", size: 2818, archive: None },
    Item { file: "speakers/Embedding.mlmodelc/model.mil", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Embedding.mlmodelc/model.mil", sha256: "22fa958aef72a561c21f874a07cbdcd30fdf40ee961c0bc2fb67c119273b46d3", size: 78432, archive: None },
    Item { file: "speakers/Embedding.mlmodelc/weights/weight.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Embedding.mlmodelc/weights/weight.bin", sha256: "99356b2985b8d43880a657024d941d450b38820451ccff903f76ed4e52d1868b", size: 13412288, archive: None },
    Item { file: "speakers/Embedding.mlmodelc/analytics/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/Embedding.mlmodelc/analytics/coremldata.bin", sha256: "8d6706436639b53830b4dbe8aaf9c9a843f7f582d63e16f3cb8bb7c6ccd58682", size: 243, archive: None },
    Item { file: "speakers/PldaRho.mlmodelc/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/PldaRho.mlmodelc/coremldata.bin", sha256: "4d9741477f721c79b09fcdfe455110c4b7d4272e2de3496bf1729d966d3ee418", size: 763, archive: None },
    Item { file: "speakers/PldaRho.mlmodelc/metadata.json", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/PldaRho.mlmodelc/metadata.json", sha256: "b314cf25a93e46b4076883a6f5a2f8848b73c3851bd9d36074d067f35a1c7945", size: 2749, archive: None },
    Item { file: "speakers/PldaRho.mlmodelc/model.mil", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/PldaRho.mlmodelc/model.mil", sha256: "83aee2e5310d19b5f202aea97d07a0e12102556d1b32ef3ed08b36f7f9725041", size: 7613, archive: None },
    Item { file: "speakers/PldaRho.mlmodelc/weights/weight.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/PldaRho.mlmodelc/weights/weight.bin", sha256: "80f7d229202636d372428c90596f11a91545f07da77259f07153aaf225914a36", size: 200192, archive: None },
    Item { file: "speakers/PldaRho.mlmodelc/analytics/coremldata.bin", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/PldaRho.mlmodelc/analytics/coremldata.bin", sha256: "8940ea6044dbcbefa22da8cc41e0b485e1fb5ed89aecaf37c6e0c483a97ddcd7", size: 243, archive: None },
    Item { file: "speakers/plda-parameters.json", url: "https://huggingface.co/FluidInference/speaker-diarization-coreml/resolve/df2625ac79a7ac6b65ad868fee6d80f320da4232/plda-parameters.json", sha256: "38ee28d4269c076cef254ee760bbd811f0738a92e0f01f9699ad372828c5de8f", size: 89416, archive: None },
];
/// The same models for speakrs, which reads who speaks when on Linux, in the order of
/// `meetings_wire::speakers::SPEAKRS_FILES`. Read 2026-12-23.
const SPEAKRS: [Item; 9] = [
    Item { file: "speakers/segmentation-3.0.safetensors", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/segmentation-3.0.safetensors", sha256: "88e7883cf56f679170e162419efddf970f929915281ebce80e351c42b5a7115d", size: 5897576, archive: None },
    Item { file: "speakers/wespeaker-multimask-tail.safetensors", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/wespeaker-multimask-tail.safetensors", sha256: "b97b090ceebcf10924732ad4552a2d867d76d38dcc1409a13687a6ba71ff1ef3", size: 26527656, archive: None },
    Item { file: "speakers/wespeaker-voxceleb-resnet34.min_num_samples.txt", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/wespeaker-voxceleb-resnet34.min_num_samples.txt", sha256: "e4df891c484d7abb985dadf539fa1883a646dab6337af5cae4159c587b7050cc", size: 4, archive: None },
    Item { file: "speakers/plda_mean1.npy", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/plda_mean1.npy", sha256: "e424c0c352182aa8e0f555dec1f3b30e29a20b9ed6b25d339f112af92e51e36f", size: 2176, archive: None },
    Item { file: "speakers/plda_mean2.npy", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/plda_mean2.npy", sha256: "6f6fb708a2037197b5b84ffeaa8f140cb878088fbecd6ab042ad26a7691bd2cf", size: 640, archive: None },
    Item { file: "speakers/plda_lda.npy", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/plda_lda.npy", sha256: "e20c9b012bebd1aabda5a38a127e63a43cf35debdc502715fc143e2fb6bc3c4b", size: 131200, archive: None },
    Item { file: "speakers/plda_mu.npy", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/plda_mu.npy", sha256: "d286d48acf99bbc1ed1502fed0a3e361ae5626ce1870c8be9f7397c5e47886c6", size: 1152, archive: None },
    Item { file: "speakers/plda_tr.npy", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/plda_tr.npy", sha256: "e700b68cb319de3fafb5fa093eb9222c23c447084741f8d3a533640d425510ee", size: 131200, archive: None },
    Item { file: "speakers/plda_psi.npy", url: "https://huggingface.co/avencera/speakrs-models/resolve/67f963b6a1d94fcd4678948237b3cc8bd69bf1d8/plda_psi.npy", sha256: "d7128c9ed2f28a9781971805131129f077c04f948e2df12e52dcdb99f2b4e5f5", size: 1152, archive: None },
];
pub const SPEAKERS: &[Item] = match crate::platform::SPEAKER_ENGINE {
    SpeakerEngine::FluidAudio => &FLUIDAUDIO,
    SpeakerEngine::Speakrs => &SPEAKRS,
};

/// The names of the models behind each row, one source for every place that shows them.
pub fn name(kind: ModelKind) -> &'static str {
    match kind {
        ModelKind::Transcription => "Whisper large-v3 turbo",
        ModelKind::CohereNano => "Cohere Transcribe 2.0 Nano",
        ModelKind::Parakeet => "Parakeet TDT 0.6B v3",
        ModelKind::Voices => "pyannote community-1 · WeSpeaker ResNet34 · Silero VAD",
        ModelKind::Embedding => "EmbeddingGemma 300M (Gemma 3)",
        ModelKind::Screens => "YuNet",
    }
}

fn items(kind: ModelKind) -> &'static [&'static Item] {
    match kind {
        ModelKind::Transcription => &TRANSCRIPTION,
        ModelKind::CohereNano => &COHERE,
        ModelKind::Parakeet => &PARAKEET,
        ModelKind::Voices => &VOICE_FILES,
        ModelKind::Embedding => &EMBEDDING_FILES,
        ModelKind::Screens => &SCREEN_FILES,
    }
}

/// The transcription engines share the same voice models.
pub const TRANSCRIPTION: [&Item; 1] = [&SPEECH];
const COHERE: [&Item; 3] = [&COHERE_WEIGHTS, &COHERE_TOKENIZER, &COHERE_ALIGNMENT];
const PARAKEET: [&Item; 4] = [&PARAKEET_ENCODER, &PARAKEET_DECODER, &PARAKEET_JOINER, &PARAKEET_TOKENS];
/// Every file of the Voices row: the voices of the transcriber, then the speakers of the meeting.
static VOICE_FILES: LazyLock<Vec<&'static Item>> = LazyLock::new(|| [&VOICE_SEGMENTATION, &VOICE_EMBEDDING, &VOICE_ACTIVITY].into_iter().chain(SPEAKERS).collect());

/// The models that `engine` reads a meeting in `language` with.
pub fn needed(engine: TranscriptionEngine, language: Language) -> &'static [ModelKind] {
    let allowed = language.allowed();
    match engine {
        TranscriptionEngine::Whisper => &[ModelKind::Transcription],
        TranscriptionEngine::Parakeet => &[ModelKind::Parakeet],
        // Cohere accepts one fixed language or unrestricted auto. Whisper keeps our allowed-language guard.
        TranscriptionEngine::CohereNano if allowed.len() != 1 || matches!(allowed[0].as_str(), "ca" | "ru") => &[ModelKind::CohereNano, ModelKind::Transcription],
        TranscriptionEngine::CohereNano => &[ModelKind::CohereNano],
    }
}

/// What a download moves over the network: the archive when there is one.
fn transfer_size(item: &Item) -> u64 {
    item.archive.as_ref().map_or(item.size, |archive| archive.size)
}

#[cfg(test)]
fn total(kind: ModelKind) -> u64 {
    items(kind).iter().map(|item| transfer_size(item)).sum()
}

#[derive(Default)]
struct Shared {
    /// The downloads that run now, each with the bytes it has moved and what it is asked to do. Each model downloads on
    /// its own, several at once: their files never overlap.
    running: HashMap<ModelKind, (Arc<AtomicU64>, Arc<AtomicU8>)>,
    /// Downloads that the person paused: their `.part` files stay, and Resume asks the host for the rest.
    paused: HashSet<ModelKind>,
    failed: HashMap<ModelKind, Code>,
    /// Files that passed the hash check, with the size and time they had then. A change makes the check run again.
    verified: HashMap<PathBuf, (u64, SystemTime)>,
}

/// What the app hears when a download ends by itself: the model, how it ended, and how many downloads still run. A pause or
/// a cancel is the person's own act, so it says nothing.
pub type OnFinished = Arc<dyn Fn(ModelKind, Result<(), Code>, usize) + Send + Sync>;

pub struct ModelStore {
    dir: PathBuf,
    shared: Mutex<Shared>,
    finished: Mutex<Option<OnFinished>>,
    /// Where the downloads leave: the way the setting of Meetings names. Unset, they leave this device's own network.
    exit: Mutex<Option<crate::meetings::engine::Exit>>,
}

impl ModelStore {
    pub fn new(dir: PathBuf) -> Arc<Self> {
        Arc::new(Self { dir, shared: Mutex::default(), finished: Mutex::default(), exit: Mutex::default() })
    }

    pub fn set_exit(&self, exit: crate::meetings::engine::Exit) {
        *self.exit.lock().unwrap() = Some(exit);
    }

    /// Deletes the files of models that the app no longer uses (`RETIRED`), so they do not keep the space of the device.
    pub fn remove_retired(&self) {
        // What cannot be removed now is tried again at the next start.
        for path in RETIRED.iter().map(|path| self.dir.join(path)) {
            let _ = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        }
    }

    /// The files of `kind` on this device.
    fn items(&self, kind: ModelKind) -> &'static [&'static Item] {
        items(kind)
    }

    /// Every file that `kind` may hold, which a deletion removes.
    fn every_item(&self, kind: ModelKind) -> &'static [&'static Item] {
        items(kind)
    }

    fn total(&self, kind: ModelKind) -> u64 {
        self.items(kind).iter().map(|item| transfer_size(item)).sum()
    }

    fn path(&self, item: &Item) -> PathBuf {
        self.dir.join(item.file)
    }

    /// Tells `finished` how each download ends, such as to put it in the bell.
    pub fn set_finished(&self, finished: OnFinished) {
        *self.finished.lock().unwrap() = Some(finished);
    }

    fn present(&self, item: &Item) -> bool {
        fs::metadata(self.path(item)).is_ok_and(|meta| meta.is_file() && meta.len() == item.size)
    }

    /// Whether the model of search is on this device.
    pub fn embedding_ready(&self) -> bool {
        self.has(ModelKind::Embedding)
    }

    fn has(&self, kind: ModelKind) -> bool {
        self.items(kind).iter().all(|item| self.present(item))
    }

    fn model_state(&self, shared: &Shared, kind: ModelKind) -> ModelState {
        let bytes = self.total(kind);
        let (status, done) = match shared.running.get(&kind) {
            Some((done, _)) => (ModelStatus::Downloading, done.load(Ordering::Relaxed).min(bytes)),
            _ if self.has(kind) => (ModelStatus::Ready, bytes),
            _ if shared.paused.contains(&kind) => (ModelStatus::Paused, self.parts(kind).min(bytes)),
            _ => (ModelStatus::Missing, 0),
        };
        let disk = self.items(kind).iter().map(|item| fs::metadata(self.path(item)).map_or(0, |meta| meta.len())).sum::<u64>() + self.parts(kind);
        ModelState { name: name(kind), status, bytes, done, disk, error: if status == ModelStatus::Missing { shared.failed.get(&kind).copied() } else { None } }
    }

    pub fn status(&self, kind: ModelKind) -> ModelStatus {
        self.model_state(&self.shared.lock().unwrap(), kind).status
    }

    pub fn state(&self) -> Models {
        let shared = self.shared.lock().unwrap();
        Models {
            transcription: self.model_state(&shared, ModelKind::Transcription),
            cohere_nano: self.model_state(&shared, ModelKind::CohereNano),
            parakeet: self.model_state(&shared, ModelKind::Parakeet),
            voices: self.model_state(&shared, ModelKind::Voices),
            embedding: self.model_state(&shared, ModelKind::Embedding),
            screens: self.model_state(&shared, ModelKind::Screens),
        }
    }

    /// The bytes that unfinished downloads of `kind` hold on disk.
    fn parts(&self, kind: ModelKind) -> u64 {
        self.items(kind).iter().map(|item| fs::metadata(self.path(item).with_extension("part")).map_or(0, |meta| meta.len())).sum()
    }

    /// Asks the running download of `kind` to stop and keep what it has, so Resume goes on from there.
    pub fn pause(&self, kind: ModelKind) {
        if let Some((_, stop)) = self.shared.lock().unwrap().running.get(&kind) {
            stop.store(PAUSE, Ordering::Relaxed);
        }
    }

    /// Stops the download of `kind`, running or paused, and deletes what it had written.
    pub fn cancel(&self, kind: ModelKind) {
        let mut shared = self.shared.lock().unwrap();
        if let Some((_, stop)) = shared.running.get(&kind) {
            stop.store(CANCEL, Ordering::Relaxed);
            return;
        }
        shared.paused.remove(&kind);
        shared.failed.remove(&kind);
        self.remove_parts(kind);
    }

    fn remove_parts(&self, kind: ModelKind) {
        for item in self.every_item(kind) {
            let _ = fs::remove_file(self.path(item).with_extension("part"));
        }
    }

    /// Deletes the files of a model to free the space. A model that downloads is cancelled first.
    pub fn delete(&self, kind: ModelKind) -> Result<(), Code> {
        let mut shared = self.shared.lock().unwrap();
        if shared.running.contains_key(&kind) {
            return Err(BUSY);
        }
        shared.paused.remove(&kind);
        self.remove_parts(kind);
        for item in self.every_item(kind) {
            let path = self.path(item);
            match fs::remove_file(&path) {
                Ok(()) => {
                    shared.verified.remove(&path);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Err(DOWNLOAD_FAILED),
            }
        }
        Ok(())
    }

    /// Starts the download of the models of `kind` in the background. The state shows its progress. A download
    /// that fails leaves its code in the state until the next one starts.
    pub fn download(self: &Arc<Self>, kind: ModelKind) -> Result<(), Code> {
        let missing: Vec<&'static Item> = self.items(kind).iter().copied().filter(|item| !self.present(item)).collect();
        let (done, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU8::new(GO)));
        {
            let mut shared = self.shared.lock().unwrap();
            if shared.running.contains_key(&kind) {
                return Err(BUSY);
            }
            shared.failed.remove(&kind);
            shared.paused.remove(&kind);
            shared.running.insert(kind, (done.clone(), stop.clone()));
        }
        let this = self.clone();
        thread::spawn(move || {
            // A download that fails tries again by itself, later each time, until it is done or the person stops it:
            // the state stays "downloading", and nobody has to press anything.
            let mut attempt = 0;
            let result = loop {
                let result = missing.iter().filter(|item| !this.present(item)).try_for_each(|item| this.fetch(item, &done, &stop));
                if result.is_ok() || stop.load(Ordering::Relaxed) != GO || !RETRY_ALONE {
                    break result;
                }
                let until = Instant::now() + retry_after(attempt);
                attempt += 1;
                while Instant::now() < until && stop.load(Ordering::Relaxed) == GO {
                    thread::sleep(Duration::from_millis(250));
                }
                if stop.load(Ordering::Relaxed) != GO {
                    break result;
                }
                // What is here counts as done; `fetch` adds each unfinished part again.
                done.store(missing.iter().filter(|item| this.present(item)).map(|item| item.size).sum(), Ordering::Relaxed);
            };
            let (ended, remaining) = {
                let mut shared = this.shared.lock().unwrap();
                shared.running.remove(&kind);
                let ended = match (stop.load(Ordering::Relaxed), result) {
                    (PAUSE, Err(_)) => {
                        shared.paused.insert(kind);
                        None
                    }
                    (CANCEL, _) => {
                        this.remove_parts(kind);
                        None
                    }
                    (_, Err(code)) => {
                        shared.failed.insert(kind, code);
                        Some(Err(code))
                    }
                    _ => Some(Ok(())),
                };
                (ended, shared.running.len())
            };
            // The app hears it with no lock of the store held, so it may read the state again.
            let finished = this.finished.lock().unwrap().clone();
            if let (Some(ended), Some(finished)) = (ended, finished) {
                finished(kind, ended, remaining);
            }
        });
        Ok(())
    }

    fn fetch(&self, item: &Item, done: &AtomicU64, stop: &AtomicU8) -> Result<(), Code> {
        crate::preferences::prepare(&self.dir).map_err(|_| DOWNLOAD_FAILED)?;
        let target = self.path(item);
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder).map_err(|_| DOWNLOAD_FAILED)?;
        }
        let part = target.with_extension("part");
        // The way out stays open for the whole download.
        let exit = self.exit.lock().unwrap().clone();
        let route = exit.map_or(Ok(None), |exit| exit())?;
        let client = client(route.as_ref().map(crate::providers::EngineRoute::proxy))?;
        match &item.archive {
            None => {
                // A cut connection leaves the part, and the next try asks for the rest. A try that moves no byte ends it.
                // What an earlier download left counts as done.
                done.fetch_add(fs::metadata(&part).map_or(0, |meta| meta.len()).min(item.size), Ordering::Relaxed);
                let mut retries = 0;
                loop {
                    let before = fs::metadata(&part).map_or(0, |meta| meta.len());
                    match download_to(&client, item.url, &part, item.size, item.sha256, done, stop) {
                        Ok(()) => break,
                        Err(code) if stop.load(Ordering::Relaxed) != GO => return Err(code),
                        Err(code) if retries < RETRIES => {
                            retries += 1;
                            if fs::metadata(&part).map_or(0, |meta| meta.len()) <= before && retries > 1 {
                                return Err(code);
                            }
                            thread::sleep(Duration::from_secs(retries.into()));
                        }
                        Err(code) => return Err(code),
                    }
                }
            }
            Some(archive) => {
                // The archive is small: it is read whole, checked, and the member written.
                let mut response = client.get(item.url).send().and_then(|response| response.error_for_status()).map_err(|_| DOWNLOAD_FAILED)?;
                let mut bytes = Vec::with_capacity(archive.size as usize);
                (&mut Counting { inner: &mut response, done, stop }).take(archive.size + 1).read_to_end(&mut bytes).map_err(|_| DOWNLOAD_FAILED)?;
                check(&bytes, archive.size, archive.sha256)?;
                let member = extract(&bytes, archive.member)?;
                write_checked(&mut member.as_slice(), &part, item.size, item.sha256, false)?;
            }
        }
        fs::rename(&part, &target).map_err(|_| DOWNLOAD_FAILED)
    }

    /// Opens the Whisper files for the real-model tests.
    #[cfg(test)]
    pub fn open(&self) -> Result<ModelFiles, Code> {
        self.open_for(TranscriptionEngine::default(), Language::Auto)
    }

    /// Checks each file through the descriptor it sends to the helper. An invalid file is removed.
    pub fn open_for(&self, engine: TranscriptionEngine, language: Language) -> Result<ModelFiles, Code> {
        let speech = match engine {
            TranscriptionEngine::Whisper => SpeechFiles::Whisper(self.open_checked(&SPEECH)?),
            TranscriptionEngine::Parakeet => SpeechFiles::Parakeet {
                encoder: self.open_checked(&PARAKEET_ENCODER)?,
                decoder: self.open_checked(&PARAKEET_DECODER)?,
                joiner: self.open_checked(&PARAKEET_JOINER)?,
                tokens: self.open_checked(&PARAKEET_TOKENS)?,
            },
            TranscriptionEngine::CohereNano => {
                let detect = needed(engine, language).contains(&ModelKind::Transcription);
                SpeechFiles::CohereNano {
                    weights: self.open_checked(&COHERE_WEIGHTS)?,
                    tokenizer: self.open_checked(&COHERE_TOKENIZER)?,
                    alignment: self.open_checked(&COHERE_ALIGNMENT)?,
                    whisper: detect.then(|| self.open_checked(&SPEECH)).transpose()?,
                }
            }
        };
        Ok(ModelFiles {
            speech,
            voice_segmentation: self.open_checked(&VOICE_SEGMENTATION)?,
            voice_embedding: self.open_checked(&VOICE_EMBEDDING)?,
            voice_activity: self.open_checked(&VOICE_ACTIVITY)?,
        })
    }

    /// Opens the files of who speaks when for their helper, each checked against its hash through the same descriptor. A
    /// wrong file is deleted. `MISSING` when a file is not there: the meeting then keeps the voices of the transcriber.
    pub fn open_speakers(&self) -> Result<SpeakerModels, Code> {
        Ok(SpeakerModels { files: SPEAKERS.iter().map(|item| self.open_checked(item)).collect::<Result<_, _>>()? })
    }

    /// Opens the model of search for the helper, after checking it against its hash through the same descriptor. A
    /// wrong file is deleted.
    pub fn open_embedding(&self) -> Result<File, Code> {
        self.open_checked(&EMBEDDING)
    }

    /// Opens the face gate of shared screens for its helper, checked against its hash through the same descriptor. A wrong
    /// file is deleted. `MISSING` when the person has not downloaded it: pictures then stay off.
    pub fn open_screens(&self) -> Result<ScreenModels, Code> {
        Ok(ScreenModels { faces: self.open_checked(&SCREEN_FACES)? })
    }

    /// A test double of the model of search: a sparse file of the pinned size that counts as checked.
    #[cfg(test)]
    pub fn pretend_embedding(&self) {
        let path = self.path(&EMBEDDING);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = File::create(&path).unwrap();
        file.set_len(EMBEDDING.size).unwrap();
        let meta = file.metadata().unwrap();
        self.shared.lock().unwrap().verified.insert(path, (meta.len(), meta.modified().unwrap()));
    }

    fn open_checked(&self, item: &Item) -> Result<File, Code> {
        let path = self.path(item);
        let mut file = File::open(&path).map_err(|_| MISSING)?;
        let meta = file.metadata().map_err(|_| MISSING)?;
        if !meta.is_file() || meta.len() != item.size {
            return Err(MISSING);
        }
        let stamp = (meta.len(), meta.modified().map_err(|_| MISSING)?);
        let known = self.shared.lock().unwrap().verified.get(&path) == Some(&stamp);
        if !known {
            if hash(&mut file).map_err(|_| MISSING)? != item.sha256 {
                let _ = fs::remove_file(&path);
                return Err(CORRUPT);
            }
            file.rewind().map_err(|_| MISSING)?;
            self.shared.lock().unwrap().verified.insert(path, stamp);
        }
        Ok(file)
    }
}

/// `proxy` is the way out through another device (`Engines::exit`), or `None` for this device's own network. The proxy of the
/// environment is never used.
fn client(proxy: Option<&str>) -> Result<reqwest::blocking::Client, Code> {
    crate::providers::install_crypto();
    let builder = reqwest::blocking::Client::builder().no_proxy();
    let builder = match proxy {
        Some(address) => builder.proxy(reqwest::Proxy::all(format!("http://{address}")).map_err(|_| DOWNLOAD_FAILED)?),
        None => builder,
    };
    builder
        // Public files from the official hosts. A redirect (to their CDN) may only stay on HTTPS.
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.url().scheme() == "https" && attempt.previous().len() < 5 {
                attempt.follow()
            } else {
                attempt.error("the download left HTTPS")
            }
        }))
        .connect_timeout(Duration::from_secs(20))
        // In the blocking client this timeout applies to each read of the body (`Read for Response` in reqwest's
        // `blocking/response.rs`), so it is a stall timeout: a slow download of any length runs on, a stalled one stops.
        .timeout(STALL)
        .https_only(true)
        .build()
        .map_err(|_| DOWNLOAD_FAILED)
}

/// Adds what passes through to a counter that the state reads.
struct Counting<'a, R> {
    inner: R,
    done: &'a AtomicU64,
    stop: &'a AtomicU8,
}

impl<R: Read> Read for Counting<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // Not `Interrupted`: `read_to_end` would read on.
        if self.stop.load(Ordering::Relaxed) != GO {
            return Err(io::Error::other("the download was stopped"));
        }
        let read = self.inner.read(buffer)?;
        self.done.fetch_add(read as u64, Ordering::Relaxed);
        Ok(read)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash(reader: &mut impl Read) -> io::Result<String> {
    let mut sha = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        match reader.read(&mut buffer)? {
            0 => return Ok(hex(&sha.finalize())),
            read => sha.update(&buffer[..read]),
        }
    }
}

fn check(bytes: &[u8], size: u64, sha256: &str) -> Result<(), Code> {
    if bytes.len() as u64 == size && hex(&Sha256::digest(bytes)) == sha256 { Ok(()) } else { Err(DOWNLOAD_FAILED) }
}

/// Writes what `reader` gives to `part` (private), after what is there when `resume` is set, and keeps the file only when
/// its size and hash are the pinned ones. A whole file that is wrong, or a longer one, is deleted. A body that ends
/// short or fails leaves the part, to be resumed.
fn write_checked(reader: &mut impl Read, part: &Path, size: u64, sha256: &str, resume: bool) -> Result<(), Code> {
    if !resume {
        let _ = fs::remove_file(part);
    }
    let mut file = crate::platform::open_private(part, !resume).map_err(|_| DOWNLOAD_FAILED)?;
    let mut sha = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut total = 0u64;
    // What a resume keeps is part of the hash.
    loop {
        let read = file.read(&mut buffer).map_err(|_| DOWNLOAD_FAILED)?;
        if read == 0 {
            break;
        }
        total += read as u64;
        sha.update(&buffer[..read]);
    }
    if total > size {
        let _ = fs::remove_file(part);
        return Err(DOWNLOAD_FAILED);
    }
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(read) => read,
            Err(_) => {
                let _ = file.sync_all();
                return Err(DOWNLOAD_FAILED);
            }
        };
        if read == 0 {
            break;
        }
        total += read as u64;
        if total > size {
            let _ = fs::remove_file(part);
            return Err(DOWNLOAD_FAILED);
        }
        sha.update(&buffer[..read]);
        file.write_all(&buffer[..read]).map_err(|_| DOWNLOAD_FAILED)?;
    }
    file.sync_all().map_err(|_| DOWNLOAD_FAILED)?;
    if total == size && hex(&sha.finalize()) == sha256 {
        Ok(())
    } else {
        if total >= size {
            let _ = fs::remove_file(part);
        }
        Err(DOWNLOAD_FAILED)
    }
}

/// One attempt to bring `url` into `part`: from the byte where the part ends, when the host honors `Range`. Counts the
/// bytes that arrive in `done`.
fn download_to(client: &reqwest::blocking::Client, url: &str, part: &Path, size: u64, sha256: &str, done: &AtomicU64, stop: &AtomicU8) -> Result<(), Code> {
    let mut have = fs::metadata(part).map_or(0, |meta| meta.len());
    if have > size {
        let _ = fs::remove_file(part);
        have = 0;
    }
    // Everything is there already (the check was cut): no request.
    if have == size {
        return write_checked(&mut io::empty(), part, size, sha256, true);
    }
    let mut request = client.get(url);
    if have > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let mut response = request.send().map_err(|_| DOWNLOAD_FAILED)?;
    let resumed = match response.status().as_u16() {
        206 if have > 0 && content_range_start(&response) == Some(have) => true,
        200 => false,
        // The host does not know that range (the file changed): the next try starts again.
        416 => {
            let _ = fs::remove_file(part);
            return Err(DOWNLOAD_FAILED);
        }
        _ => return Err(DOWNLOAD_FAILED),
    };
    write_checked(&mut Counting { inner: &mut response, done, stop }, part, size, sha256, resumed)
}

/// The first byte that a `206` answer holds (`Content-Range: bytes 100-199/200`).
fn content_range_start(response: &reqwest::blocking::Response) -> Option<u64> {
    let value = response.headers().get(reqwest::header::CONTENT_RANGE)?.to_str().ok()?;
    value.strip_prefix("bytes ")?.split('-').next()?.parse().ok()
}

/// The bytes of one member of a `tar.bz2`.
fn extract(archive: &[u8], member: &str) -> Result<Vec<u8>, Code> {
    let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(archive));
    for entry in tar.entries().map_err(|_| DOWNLOAD_FAILED)? {
        let mut entry = entry.map_err(|_| DOWNLOAD_FAILED)?;
        if entry.path().map_err(|_| DOWNLOAD_FAILED)?.as_ref() == Path::new(member) {
            let mut bytes = Vec::new();
            (&mut entry).take(1 << 30).read_to_end(&mut bytes).map_err(|_| DOWNLOAD_FAILED)?;
            return Ok(bytes);
        }
    }
    Err(DOWNLOAD_FAILED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::io::Cursor;

    fn lock(path: &str) -> Value {
        let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// The addresses and hashes of the catalog are the ones that the proofs of concept pinned.
    #[test]
    fn the_catalog_is_what_the_lock_files_pin() {
        let p1 = lock("poc/meetings/p1-models/models.lock");
        let whisper = p1["files"].as_array().unwrap().iter().find(|f| f["candidate"] == "whisper-large-v3-turbo").unwrap();
        assert_eq!((whisper["url"].as_str(), whisper["sha256"].as_str(), whisper["size"].as_u64()), (Some(SPEECH.url), Some(SPEECH.sha256), Some(SPEECH.size)));
        let p8 = lock("poc/meetings/p8-speaker-names/models.lock");
        let files = p8["files"].as_array().unwrap();
        let by_file = |name: &str| files.iter().find(|f| f["file"].as_str().is_some_and(|file| file.ends_with(name))).unwrap();
        let archive = by_file("sherpa-onnx-pyannote-segmentation-3-0.tar.bz2");
        let segmentation = VOICE_SEGMENTATION.archive.as_ref().unwrap();
        assert_eq!((archive["url"].as_str(), archive["sha256"].as_str(), archive["size"].as_u64()), (Some(VOICE_SEGMENTATION.url), Some(segmentation.sha256), Some(segmentation.size)));
        let member = by_file("sherpa-onnx-pyannote-segmentation-3-0/model.onnx");
        assert_eq!((member["sha256"].as_str(), member["size"].as_u64()), (Some(VOICE_SEGMENTATION.sha256), Some(VOICE_SEGMENTATION.size)));
        // The embedding model is the one of pyannote's `speaker-diarization-3.1` (WeSpeaker ResNet34 VoxCeleb LM), as
        // sherpa-onnx ships it since 2026-12-07 with the normalization of its input. The address is the same file at a fixed
        // commit of the publisher's repository, which cannot be replaced.
        assert!(VOICE_EMBEDDING.url.ends_with("/speaker-embedding-models/resolve/7829dca2f727a909e19d85983779c16db91a8f98/wespeaker_en_voxceleb_resnet34_LM.onnx"));
        assert_eq!(VOICE_EMBEDDING.sha256, "ce2c5db3fb2c438f1d58de35577c951bc27ea0d41ef74968de4a480a1a59e39b");
        let activity = by_file("silero_vad.onnx");
        assert_eq!((activity["url"].as_str(), activity["sha256"].as_str(), activity["size"].as_u64()), (Some(VOICE_ACTIVITY.url), Some(VOICE_ACTIVITY.sha256), Some(VOICE_ACTIVITY.size)));
        for item in TRANSCRIPTION.iter().chain(&COHERE).chain(&PARAKEET).chain(VOICE_FILES.iter()) {
            assert!(item.url.starts_with("https://"));
        }
        assert_eq!(total(ModelKind::Transcription), 1_624_555_275);
        assert_eq!(total(ModelKind::Voices), 6_958_444 + 26_530_589 + 643_854 + SPEAKERS.iter().map(|item| item.size).sum::<u64>());
        use meetings_wire::speakers::{MODEL_FILES, SPEAKRS_FILES};
        assert_eq!((FLUIDAUDIO.len(), SPEAKRS.len()), (MODEL_FILES.len(), SPEAKRS_FILES.len()));
        for (item, file) in FLUIDAUDIO.iter().zip(MODEL_FILES).chain(SPEAKRS.iter().zip(SPEAKRS_FILES)) {
            assert_eq!(item.file.strip_prefix("speakers/"), Some(file), "the helper takes the files in this order");
            assert!(item.url.ends_with(file));
        }
    }

    fn folder(name: &str) -> PathBuf {
        let dir = crate::test_support::temp_root().join(format!("lw-models-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_file_is_kept_only_when_its_size_and_hash_are_the_pinned_ones() {
        let dir = folder("write");
        let part = dir.join("model.part");
        let sha = hex(&Sha256::digest(b"model bytes"));
        assert_eq!(write_checked(&mut Cursor::new(b"model bytes"), &part, 11, &sha, false), Ok(()));
        assert_eq!(fs::read(&part).unwrap(), b"model bytes");
        assert!(write_checked(&mut Cursor::new(b"model bytez"), &part, 11, &sha, false).is_err(), "another hash");
        assert!(!part.exists(), "a whole file with another hash is deleted");
        assert!(write_checked(&mut Cursor::new(b"model bytes!"), &part, 11, &sha, false).is_err(), "longer than pinned");
        assert!(!part.exists());
        assert!(write_checked(&mut Cursor::new(b"model byte"), &part, 11, &sha, false).is_err(), "shorter than pinned");
        assert_eq!(fs::read(&part).unwrap(), b"model byte", "a short body stays, to be resumed");
        assert_eq!(write_checked(&mut Cursor::new(b"s"), &part, 11, &sha, true), Ok(()), "the rest completes it");
        assert_eq!(fs::read(&part).unwrap(), b"model bytes");
        let _ = fs::remove_dir_all(dir);
    }

    /// A host on this device that serves `body`. `ranges` says whether it honors `Range`; `cut` ends the first answer after
    /// that many bytes of the body. It answers `connections` requests and returns the first byte each one asked for.
    fn serve(body: Vec<u8>, ranges: bool, cut: Option<usize>, connections: usize) -> (String, thread::JoinHandle<Vec<Option<u64>>>) {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/model", listener.local_addr().unwrap());
        let handle = thread::spawn(move || {
            let mut asked = Vec::new();
            for index in 0..connections {
                let (mut stream, _) = listener.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    head.push(byte[0]);
                }
                let head = String::from_utf8_lossy(&head).to_lowercase();
                let from = head.lines().find_map(|line| line.strip_prefix("range: bytes=")).and_then(|rest| rest.trim_end_matches('-').parse::<u64>().ok());
                asked.push(from);
                let (status, extra, start) = match from.filter(|_| ranges) {
                    Some(from) => ("206 Partial Content", format!("Content-Range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len()), from as usize),
                    None => ("200 OK", String::new(), 0),
                };
                let rest = &body[start..];
                let header = format!("HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n", rest.len());
                let sent = if index == 0 { cut.map_or(rest.len(), |cut| cut.min(rest.len())) } else { rest.len() };
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&rest[..sent]);
            }
            asked
        });
        (address, handle)
    }

    fn test_client() -> reqwest::blocking::Client {
        crate::providers::install_crypto();
        reqwest::blocking::Client::builder().timeout(Duration::from_secs(10)).build().unwrap()
    }

    fn pseudo_random(length: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        (0..length)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 32) as u8
            })
            .collect()
    }

    #[test]
    fn a_cut_download_asks_for_the_rest_and_the_hash_of_the_whole_file_decides() {
        let dir = folder("resume");
        let part = dir.join("model.part");
        let body = pseudo_random(3_000_000);
        let sha = hex(&Sha256::digest(&body));
        let (address, host) = serve(body.clone(), true, Some(1_200_000), 2);
        let (client, done) = (test_client(), AtomicU64::new(0));
        assert!(download_to(&client, &address, &part, body.len() as u64, &sha, &done, &AtomicU8::new(GO)).is_err(), "the connection was cut");
        let kept = fs::metadata(&part).unwrap().len();
        assert!(kept > 0 && kept < body.len() as u64, "the part stays: {kept}");
        assert_eq!(download_to(&client, &address, &part, body.len() as u64, &sha, &done, &AtomicU8::new(GO)), Ok(()));
        assert_eq!(fs::read(&part).unwrap(), body);
        assert_eq!(host.join().unwrap(), vec![None, Some(kept)], "the second request asks from where the part ends");
        assert_eq!(done.load(Ordering::Relaxed), body.len() as u64, "the counter holds each byte once");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_host_that_ignores_range_starts_the_file_again_and_a_wrong_resume_is_deleted() {
        let dir = folder("resume-plain");
        let part = dir.join("model.part");
        let body = pseudo_random(1_500_000);
        let sha = hex(&Sha256::digest(&body));
        let (address, host) = serve(body.clone(), false, Some(400_000), 2);
        let (client, done) = (test_client(), AtomicU64::new(0));
        assert!(download_to(&client, &address, &part, body.len() as u64, &sha, &done, &AtomicU8::new(GO)).is_err());
        assert_eq!(download_to(&client, &address, &part, body.len() as u64, &sha, &done, &AtomicU8::new(GO)), Ok(()));
        assert_eq!(fs::read(&part).unwrap(), body, "the whole file, not the old bytes and the new ones");
        host.join().unwrap();
        // A part that came from another file: the end hash refuses the whole and deletes it.
        fs::write(&part, vec![7u8; 1_000]).unwrap();
        let (address, host) = serve(body.clone(), true, None, 1);
        assert!(download_to(&client, &address, &part, body.len() as u64, &sha, &AtomicU64::new(0), &AtomicU8::new(GO)).is_err());
        assert!(!part.exists());
        host.join().unwrap();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_member_comes_out_of_the_archive_and_other_names_do_not() {
        let mut tar = tar::Builder::new(Vec::new());
        for (name, body) in [("pkg/README.md", &b"read me"[..]), ("pkg/model.onnx", &b"onnx bytes"[..])] {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, name, body).unwrap();
        }
        let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        encoder.write_all(&tar.into_inner().unwrap()).unwrap();
        let archive = encoder.finish().unwrap();
        assert_eq!(extract(&archive, "pkg/model.onnx").unwrap(), b"onnx bytes");
        assert!(extract(&archive, "model.onnx").is_err());
        assert!(extract(b"not an archive", "pkg/model.onnx").is_err());
    }

    #[test]
    fn the_retired_models_are_removed_and_the_models_in_use_stay() {
        let dir = folder("retired");
        fs::create_dir_all(dir.join("engine")).unwrap();
        fs::write(dir.join("engine/gemma-4-E4B-it-Q8_0.gguf"), b"old").unwrap();
        fs::write(dir.join("engine/gemma-4-E4B-it-Q4_0.part"), b"old").unwrap();
        fs::create_dir_all(dir.join("search")).unwrap();
        fs::write(dir.join(EMBEDDING.file), b"in use").unwrap();
        fs::create_dir_all(dir.join("screens")).unwrap();
        fs::write(dir.join("screens/Qwen3VL-4B-Instruct-Q4_K_M.gguf"), b"old").unwrap();
        fs::write(dir.join("screens/mmproj-Qwen3VL-4B-Instruct-Q8_0.part"), b"old").unwrap();
        fs::write(dir.join(SCREEN_FACES.file), b"in use").unwrap();
        let store = ModelStore::new(dir.clone());
        store.remove_retired();
        assert!(!dir.join("engine").exists());
        assert!(!dir.join("screens/Qwen3VL-4B-Instruct-Q4_K_M.gguf").exists());
        assert!(!dir.join("screens/mmproj-Qwen3VL-4B-Instruct-Q8_0.part").exists());
        assert!(dir.join(SCREEN_FACES.file).exists());
        assert!(dir.join(EMBEDDING.file).exists());
        store.remove_retired();
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_wrong_file_is_deleted_and_a_missing_one_is_reported() {
        let dir = folder("open");
        let store = ModelStore::new(dir.clone());
        assert_eq!(store.state().transcription.status, ModelStatus::Missing);
        assert_eq!(store.open().err(), Some(MISSING));
        // A file of the right size and the wrong bytes.
        let path = store.path(&VOICE_EMBEDDING);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![0u8; VOICE_EMBEDDING.size as usize]).unwrap();
        assert!(store.present(&VOICE_EMBEDDING));
        assert_eq!(store.open_checked(&VOICE_EMBEDDING).err(), Some(CORRUPT));
        assert!(!path.exists(), "the wrong file is gone");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_search_model_is_the_one_the_lock_file_pins_and_is_missing_until_it_is_there() {
        let p1 = lock("poc/meetings/p1-models/models.lock");
        let gemma = p1["files"].as_array().unwrap().iter().find(|f| f["file"] == "embeddinggemma-300m/embeddinggemma-300M-Q8_0.gguf").unwrap();
        assert_eq!((gemma["url"].as_str(), gemma["sha256"].as_str(), gemma["size"].as_u64()), (Some(EMBEDDING.url), Some(EMBEDDING.sha256), Some(EMBEDDING.size)));
        let dir = folder("embedding");
        let store = ModelStore::new(dir.clone());
        assert_eq!(store.state().embedding.status, ModelStatus::Missing);
        assert_eq!(store.state().embedding.bytes, EMBEDDING.size);
        assert!(!store.embedding_ready());
        assert_eq!(store.open_embedding().err(), Some(MISSING));
        store.pretend_embedding();
        assert!(store.embedding_ready());
        assert_eq!(store.state().embedding.status, ModelStatus::Ready);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_paused_download_keeps_its_part_and_cancel_deletes_it() {
        let dir = folder("pause");
        let store = ModelStore::new(dir.clone());
        let part = store.path(&EMBEDDING).with_extension("part");
        fs::create_dir_all(part.parent().unwrap()).unwrap();
        fs::write(&part, b"0123456789").unwrap();
        store.shared.lock().unwrap().paused.insert(ModelKind::Embedding);
        let state = store.state().embedding;
        assert_eq!((state.status, state.done, state.disk), (ModelStatus::Paused, 10, 10));
        store.cancel(ModelKind::Embedding);
        assert!(!part.exists());
        let state = store.state().embedding;
        assert_eq!((state.status, state.done, state.disk), (ModelStatus::Missing, 0, 0));
        // A model that is not there deletes without error; the part of another model stays.
        fs::create_dir_all(store.path(&SPEECH).parent().unwrap()).unwrap();
        fs::write(store.path(&SPEECH).with_extension("part"), b"x").unwrap();
        assert_eq!(store.delete(ModelKind::Embedding), Ok(()));
        assert!(store.path(&SPEECH).with_extension("part").exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn two_models_download_at_once_and_a_pause_stops_only_its_own() {
        let dir = folder("parallel");
        let store = ModelStore::new(dir.clone());
        let entry = |moved: u64| (Arc::new(AtomicU64::new(moved)), Arc::new(AtomicU8::new(GO)));
        let (speech, voices) = (entry(100), entry(7));
        {
            let mut shared = store.shared.lock().unwrap();
            shared.running.insert(ModelKind::Transcription, speech.clone());
            shared.running.insert(ModelKind::Voices, voices.clone());
        }
        let state = store.state();
        assert_eq!((state.transcription.status, state.transcription.done), (ModelStatus::Downloading, 100));
        assert_eq!((state.voices.status, state.voices.done), (ModelStatus::Downloading, 7));
        // Asking for a model that downloads is refused; that is the only refusal.
        assert_eq!(store.download(ModelKind::Voices), Err(BUSY));
        store.pause(ModelKind::Voices);
        assert_eq!(voices.1.load(Ordering::Relaxed), PAUSE);
        assert_eq!(speech.1.load(Ordering::Relaxed), GO, "the other download goes on");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_app_hears_a_download_that_ends_by_itself() {
        let dir = folder("finished");
        let store = ModelStore::new(dir.clone());
        // Every file of the voices is there with its pinned size, so the download fetches nothing and ends at once.
        for item in VOICE_FILES.iter() {
            let path = store.path(item);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            File::create(&path).unwrap().set_len(item.size).unwrap();
        }
        let (told, heard) = std::sync::mpsc::channel();
        store.set_finished(Arc::new(move |kind, ended, remaining| {
            let _ = told.send((kind, ended, remaining));
        }));
        store.download(ModelKind::Voices).unwrap();
        assert_eq!(heard.recv_timeout(crate::test_support::WAIT_BOUND), Ok((ModelKind::Voices, Ok(()), 0)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_download_waits_when_its_way_out_cannot_open_and_never_leaves_this_device() {
        let dir = folder("exit");
        let store = ModelStore::new(dir.clone());
        store.set_exit(Arc::new(|| Err(crate::meetings::engine::EXIT_OFFLINE)));
        let (told, heard) = std::sync::mpsc::channel();
        store.set_finished(Arc::new(move |kind, ended, _| {
            let _ = told.send((kind, ended));
        }));
        store.download(ModelKind::Screens).unwrap();
        assert_eq!(heard.recv_timeout(crate::test_support::WAIT_BOUND), Ok((ModelKind::Screens, Err(crate::meetings::engine::EXIT_OFFLINE))));
        assert!(!store.path(&SCREEN_FACES).with_extension("part").exists(), "nothing was asked of any host");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_download_that_is_asked_to_stop_reads_no_more() {
        let (done, stop) = (AtomicU64::new(0), AtomicU8::new(GO));
        let mut reader = Counting { inner: Cursor::new(vec![1u8; 100]), done: &done, stop: &stop };
        let mut buffer = [0u8; 10];
        assert_eq!(reader.read(&mut buffer).unwrap(), 10);
        stop.store(PAUSE, Ordering::Relaxed);
        let mut reader = Counting { inner: Cursor::new(vec![1u8; 100]), done: &done, stop: &stop };
        assert!(reader.read(&mut buffer).is_err());
        assert_eq!(done.load(Ordering::Relaxed), 10);
    }
}
