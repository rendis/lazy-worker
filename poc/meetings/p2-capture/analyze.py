# /// script
# requires-python = ">=3.10"
# dependencies = ["numpy", "soundfile"]
# ///
"""P2 analysis: how much of the meeting channel leaks into the microphone (echo without headphones).

Usage: uv run analyze.py <out dir>

Aligns mic.wav and system.wav by their first host times from report.json, then, for every
second where the meeting channel has sound, finds the highest normalized cross-correlation
between the two within 0..400 ms of delay. A high value means the microphone hears the
speakers, so the same words would be transcribed twice.
"""
import json
import sys
from pathlib import Path

import numpy as np
import soundfile as sf

SR = 16000
d = Path(sys.argv[1])
r = json.loads((d / "report.json").read_text())
mic, _ = sf.read(d / "mic.wav", dtype="float32")
sysa, _ = sf.read(d / "system.wav", dtype="float32")

# Put both on one clock: sample 0 = the later of the two starts.
off = r["system"]["firstHost"] - r["mic"]["firstHost"]  # > 0: system started later
shift = int(round(abs(off) * SR))
if off > 0:
    mic = mic[shift:]
else:
    sysa = sysa[shift:]
n = min(len(mic), len(sysa))
mic, sysa = mic[:n], sysa[:n]

max_lag = int(0.4 * SR)
rows = []
for s in range(0, n - SR - max_lag, SR):
    ref = sysa[s : s + SR]
    if np.sqrt(np.mean(ref**2)) < 0.005:
        continue  # nobody speaks on the meeting channel
    seg = mic[s : s + SR + max_lag]
    ref0 = ref - ref.mean()
    best, best_lag = 0.0, 0
    for lag in range(0, max_lag, 16):  # 1 ms steps
        m = seg[lag : lag + SR]
        m0 = m - m.mean()
        den = np.linalg.norm(ref0) * np.linalg.norm(m0)
        c = float(np.dot(ref0, m0) / den) if den > 0 else 0.0
        if c > best:
            best, best_lag = c, lag
    rows.append((s // SR, best, best_lag / SR * 1000))

mic_rms = float(np.sqrt(np.mean(mic**2))) if n else 0.0
print(f"aligned {n / SR:.1f} s (start offset {off * 1000:.0f} ms), mic rms {mic_rms:.4f}")
if mic_rms == 0:
    print("microphone is silent: no input (lid closed, muted, or no permission)")
for sec, c, lag in rows:
    print(f"  second {sec:3d}: correlation {c:.2f} at {lag:.0f} ms")
if rows:
    hi = [c for _, c, _ in rows if c >= 0.3]
    print(f"echo in {len(hi)} of {len(rows)} seconds with meeting speech (threshold 0.30)")
