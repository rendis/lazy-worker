//! P2 echo proof of concept: run an echo canceller over a microphone file, using the
//! meeting channel as the far-end reference. Offline, 16 kHz mono, 10 ms frames.
//!
//! Usage: aec <webrtc|speex> <mic.f32> <ref.f32> <out.f32> [--shift ms] [--delay ms]
//!        [--tail ms] [--no-pp]
//!
//! Files are raw little-endian f32, already aligned by host time (prep.py).
//! --shift  delays the reference by that many ms before the canceller sees it.
//! --delay  WebRTC only: tells AEC3 the stream delay instead of letting it estimate.
//! --tail   Speex only: adaptive filter length (default 300 ms).
//! --no-pp  Speex only: skip the preprocessor.
//! --denoise Speex only: turn on the preprocessor's noise and residual echo suppression.

use std::ffi::c_int;
use std::time::Instant;

const SR: u32 = 16_000;
const FRAME: usize = 160;

fn read_f32(path: &str) -> Vec<f32> {
    let b = std::fs::read(path).expect("read input");
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

fn write_f32(path: &str, v: &[f32]) {
    let b: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
    std::fs::write(path, b).expect("write output");
}

fn arg(args: &[String], name: &str) -> Option<i64> {
    args.iter().position(|a| a == name).map(|i| args[i + 1].parse().expect("number"))
}

fn webrtc(mic: &[f32], refs: &[f32], delay: Option<u16>) -> Vec<f32> {
    use webrtc_audio_processing::Processor;
    use webrtc_audio_processing_config::{Config, EchoCanceller, HighPassFilter};
    let ap = Processor::new(SR).expect("processor");
    ap.set_config(Config {
        echo_canceller: Some(EchoCanceller::Full { stream_delay_ms: delay }),
        high_pass_filter: Some(HighPassFilter::default()),
        ..Default::default()
    });
    let mut out = Vec::with_capacity(mic.len());
    for (m, r) in mic.chunks_exact(FRAME).zip(refs.chunks_exact(FRAME)) {
        ap.analyze_render_frame([r]).expect("render");
        let mut cap = m.to_vec();
        ap.process_capture_frame([cap.as_mut_slice()]).expect("capture");
        out.extend_from_slice(&cap);
    }
    let s = ap.get_stats();
    eprintln!("aec3 stats: {s:?}");
    out
}

#[allow(non_camel_case_types)]
type spx = std::ffi::c_void;
extern "C" {
    fn speex_echo_state_init(frame_size: c_int, filter_length: c_int) -> *mut spx;
    fn speex_echo_state_destroy(st: *mut spx);
    fn speex_echo_cancellation(st: *mut spx, rec: *const i16, play: *const i16, out: *mut i16);
    fn speex_echo_ctl(st: *mut spx, request: c_int, ptr: *mut std::ffi::c_void) -> c_int;
    fn speex_preprocess_state_init(frame_size: c_int, sampling_rate: c_int) -> *mut spx;
    fn speex_preprocess_state_destroy(st: *mut spx);
    fn speex_preprocess_ctl(st: *mut spx, request: c_int, ptr: *mut std::ffi::c_void) -> c_int;
    fn speex_preprocess_run(st: *mut spx, x: *mut i16) -> c_int;
}
const SPEEX_ECHO_SET_SAMPLING_RATE: c_int = 24;
const SPEEX_PREPROCESS_SET_DENOISE: c_int = 0;
const SPEEX_PREPROCESS_SET_ECHO_STATE: c_int = 24;

fn to_i16(v: &[f32]) -> Vec<i16> {
    v.iter().map(|x| (x * 32767.0).clamp(-32768.0, 32767.0) as i16).collect()
}

fn speex(mic: &[f32], refs: &[f32], tail_ms: i64, pp: bool, denoise: bool) -> Vec<f32> {
    let (mic, refs) = (to_i16(mic), to_i16(refs));
    let tail = (tail_ms as usize * SR as usize / 1000) as c_int;
    let mut out = Vec::with_capacity(mic.len());
    unsafe {
        let st = speex_echo_state_init(FRAME as c_int, tail);
        let mut rate: c_int = SR as c_int;
        speex_echo_ctl(st, SPEEX_ECHO_SET_SAMPLING_RATE, &mut rate as *mut _ as *mut _);
        let pre = speex_preprocess_state_init(FRAME as c_int, SR as c_int);
        // The preprocessor applies its residual echo suppression only while denoise is on.
        let mut dn: c_int = denoise as c_int;
        speex_preprocess_ctl(pre, SPEEX_PREPROCESS_SET_DENOISE, &mut dn as *mut _ as *mut _);
        speex_preprocess_ctl(pre, SPEEX_PREPROCESS_SET_ECHO_STATE, st);
        let mut buf = [0i16; FRAME];
        for (m, r) in mic.chunks_exact(FRAME).zip(refs.chunks_exact(FRAME)) {
            speex_echo_cancellation(st, m.as_ptr(), r.as_ptr(), buf.as_mut_ptr());
            if pp {
                speex_preprocess_run(pre, buf.as_mut_ptr());
            }
            out.extend(buf.iter().map(|&x| x as f32 / 32768.0));
        }
        speex_preprocess_state_destroy(pre);
        speex_echo_state_destroy(st);
    }
    out
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (engine, mic, refs, outp) = (&a[1], read_f32(&a[2]), read_f32(&a[3]), &a[4]);
    let shift = arg(&a, "--shift").unwrap_or(0) as usize * SR as usize / 1000;
    let mut r = vec![0.0f32; shift];
    r.extend_from_slice(&refs);
    r.resize(mic.len(), 0.0);
    let t = Instant::now();
    let out = match engine.as_str() {
        "webrtc" => webrtc(&mic, &r, arg(&a, "--delay").map(|d| d as u16)),
        "speex" => speex(
            &mic,
            &r,
            arg(&a, "--tail").unwrap_or(300),
            !a.iter().any(|x| x == "--no-pp"),
            a.iter().any(|x| x == "--denoise"),
        ),
        _ => panic!("engine: webrtc or speex"),
    };
    let secs = mic.len() as f64 / SR as f64;
    let cpu = t.elapsed().as_secs_f64();
    println!("{engine}: {secs:.1} s audio in {:.1} ms, {:.3} ms per audio second", cpu * 1e3, cpu * 1e3 / secs);
    write_f32(outp, &out);
}
