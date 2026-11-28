# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "soundfile"]
# ///
"""P2 echo: run echo cancellers over a real echo recording and measure them.

Usage: uv run run.py <capture dir> <out dir> <aec binary>

<capture dir> holds mic.wav, system.wav and report.json from the p2-capture tool.
Every output (aligned raw files, canceller output, the synthetic voice) goes to <out dir>.
Audio is private: keep <out dir> outside the repository.
"""
import json
import subprocess
import sys
from pathlib import Path

import numpy as np
import soundfile as sf

SR = 16000
cap, out, aec = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]
out.mkdir(parents=True, exist_ok=True)

# Align by first host times, the same way as p2-capture/analyze.py.
r = json.loads((cap / "report.json").read_text())
mic, _ = sf.read(cap / "mic.wav", dtype="float32")
ref, _ = sf.read(cap / "system.wav", dtype="float32")
off = r["system"]["firstHost"] - r["mic"]["firstHost"]
shift = int(round(abs(off) * SR))
mic, ref = (mic[shift:], ref) if off > 0 else (mic, ref[shift:])
n = min(len(mic), len(ref)) // 160 * 160
mic, ref = mic[:n].copy(), ref[:n].copy()

ECHO = int(0.125 * SR)  # measured acoustic delay: echo of second s lands 125 ms later
speech = [s for s in range(n // SR - 1) if np.sqrt(np.mean(ref[s * SR:(s + 1) * SR] ** 2)) >= 0.005]


def win(s):
    return slice(s * SR + ECHO, (s + 1) * SR + ECHO)


def corr(a, s):
    """analyze.py's metric: best normalized cross-correlation of second s within 0..400 ms."""
    r0 = ref[s * SR:(s + 1) * SR] - ref[s * SR:(s + 1) * SR].mean()
    best = 0.0
    for lag in range(0, int(0.4 * SR), 16):
        m = a[s * SR + lag:s * SR + lag + SR]
        m0 = m - m.mean()
        den = np.linalg.norm(r0) * np.linalg.norm(m0)
        best = max(best, float(np.dot(r0, m0) / den) if den > 0 else 0.0)
    return best


def rms(x):
    return float(np.sqrt(np.mean(x ** 2)))


# Synthetic double talk: a Spanish sentence added into the mic. This is not a real talker.
aiff, vwav = out / "voice.aiff", out / "voice16k.wav"
subprocess.run(["say", "-v", "Paulina", "-o", str(aiff),
                "Hola, esta es una prueba de doble conversación sobre el eco."], check=True)
subprocess.run(["afconvert", "-f", "WAVE", "-d", "LEF32@16000", "-c", "1", str(aiff), str(vwav)], check=True)
v, vsr = sf.read(vwav, dtype="float32")
assert vsr == SR
v = v / rms(v[np.abs(v) > 0.01])  # unit level over the voiced part

# (name, start second, voice level in rms). The echo in the mic is about 0.05 rms.
CASES = [("overlap, voice = echo level", 7.0, 0.05),
         ("overlap, voice +10 dB", 7.0, 0.16),
         ("control, no meeting speech", 2.5, 0.05)]
cases = []
for i, (cname, t0, lvl) in enumerate(CASES):
    voice = np.zeros(n, dtype=np.float32)
    a = int(t0 * SR)
    end = min(n, a + len(v))
    voice[a:end] = v[:end - a] * lvl
    (mic + voice).astype("<f4").tofile(out / f"mic_dt{i}.f32")
    cases.append((cname, voice, slice(a, end)))

for name, x in [("mic", mic), ("ref", ref)]:
    x.astype("<f4").tofile(out / f"{name}.f32")

CONFIGS = [
    ("WebRTC AEC3", "aec3-auto", ["webrtc"]),
    ("WebRTC AEC3", "aec3-shift120", ["webrtc", "--shift", "120"]),
    ("WebRTC AEC3", "aec3-delay125", ["webrtc", "--delay", "125"]),
    ("SpeexDSP", "speex-tail300", ["speex", "--tail", "300"]),
    ("SpeexDSP", "speex-shift120-tail150", ["speex", "--shift", "120", "--tail", "150"]),
    ("SpeexDSP", "speex-shift120-tail150-nopp", ["speex", "--shift", "120", "--tail", "150", "--no-pp"]),
    ("SpeexDSP", "speex-shift120-tail150-denoise", ["speex", "--shift", "120", "--tail", "150", "--denoise"]),
]


def run(args, src, dst):
    p = subprocess.run([aec, args[0], str(out / src), str(out / "ref.f32"), str(out / dst), *args[1:]],
                       check=True, capture_output=True, text=True)
    ms = float(p.stdout.split("per audio second")[0].split(",")[-1].strip().split()[0])
    return np.fromfile(out / dst, dtype="<f4"), ms


def voice_kept(y, voice, reg):
    """Correlation, level kept and share of cut 20 ms frames, at the best lag within 0..50 ms."""
    vv = voice[reg]
    best = (-1.0, 0)
    for lag in range(0, 801, 8):  # the canceller may add latency (Speex preprocessor)
        yv = y[reg.start + lag:reg.stop + lag]
        if len(yv) < len(vv):
            break
        c = float(np.dot(yv, vv) / (np.linalg.norm(yv) * np.linalg.norm(vv) + 1e-12))
        best = max(best, (c, lag))
    c, lag = best
    yv = y[reg.start + lag:reg.stop + lag]
    gain = float(np.dot(yv, vv) / np.dot(vv, vv))  # 1.0 = voice kept at full level
    F = 320
    fr = [(np.sum(vv[i:i + F] ** 2), np.sum(yv[i:i + F] ** 2)) for i in range(0, len(vv) - F, F)]
    peak = max(e for e, _ in fr)
    act = [(e, o) for e, o in fr if e > peak * 1e-3]
    cut = sum(1 for e, o in act if o < e * 0.1) / len(act)  # output 10 dB or more below the voice
    return round(c, 2), round(gain, 2), round(cut, 2), lag / SR * 1000


quiet = [s for s in range(n // SR - 1) if s not in speech and s - 1 not in speech]
noise = rms(np.concatenate([mic[s * SR:(s + 1) * SR] for s in quiet]))
print(f"aligned {n / SR:.1f} s, speech seconds {speech}, mic noise floor (quiet seconds) {noise:.4f} rms")
print(f"before: corr {[round(corr(mic, s), 2) for s in speech]}, "
      f"mic rms in speech {rms(np.concatenate([mic[win(s)] for s in speech])):.4f}")
for i, (cname, voice, reg) in enumerate(cases):
    print(f"double talk input {cname}: {(reg.stop - reg.start) / SR:.1f} s, "
          f"before canceller (corr, gain, cut, lag) {voice_kept(mic + voice, voice, reg)}")

results = []
for cand, label, args in CONFIGS:
    y, ms = run(args, "mic.f32", f"out-{label}.f32")
    erle_s = [10 * np.log10(np.sum(mic[win(s)] ** 2) / max(np.sum(y[win(s)] ** 2), 1e-12)) for s in speech]

    def erle(ss):
        return float(10 * np.log10(sum(np.sum(mic[win(s)] ** 2) for s in ss) /
                                   max(sum(np.sum(y[win(s)] ** 2) for s in ss), 1e-12)))

    row = dict(cand=cand, label=label, erle=round(erle(speech), 1),
               erle_after2s=round(erle([s for s in speech if s >= 2]), 1),
               erle_s=[round(float(x), 1) for x in erle_s], corr=[round(corr(y, s), 2) for s in speech],
               rms=round(rms(np.concatenate([y[win(s)] for s in speech])), 4), ms_per_s=ms, dt=[])
    for i, (cname, voice, reg) in enumerate(cases):
        yd, _ = run(args, f"mic_dt{i}.f32", f"out-dt{i}-{label}.f32")
        c, g, cut, lag = voice_kept(yd, voice, reg)
        row["dt"].append(dict(case=cname, corr_voice=c, gain=g, cut=cut, lag_ms=lag,
                              echo_corr_s8=round(corr(yd, 8), 2)))
    results.append(row)
    print(json.dumps(row, ensure_ascii=False))

(out / "results.json").write_text(json.dumps(results, indent=1, ensure_ascii=False))
