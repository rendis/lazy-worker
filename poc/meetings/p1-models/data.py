#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = [
#   "numpy>=1.26",
#   "pyarrow>=15",
# ]
# ///
"""Build the P1 real-speech test files from open corpora. See data.lock for sources and hashes.

  ./data.py fetch   download the pinned source files into $P1_DATA/<corpus>/download and check them
  ./data.py build   write en-ami.wav/.txt/.turns.json, es-voxpopuli.wav/.txt/.segments.json,
                    mix.wav/.txt/.pieces.json into $P1_DATA, and record their hashes in data.lock
  ./data.py voices  write voices/<speaker>.<day>.wav from the VoxPopuli split, as each person sounds through a call: up to
                    40 s of each day that a person spoke (for `naming::real_tests`)

All audio is 16 kHz mono 16-bit WAV. Nothing goes to any service; the only network use is `fetch`.
"""

from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
import sys
import wave
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
LOCK = HERE / "data.lock"
SR = 16000
NITE = "{http://nite.sourceforge.net/}"

MEETING = "ES2004a"
VOX_TARGET_S = 900.0  # about 15 minutes of Spanish
GAP_S = 0.5  # silence between VoxPopuli segments
# Mix: three English and three Spanish pieces of about 100 s, alternated, about 10 minutes.
MIX_AMI = [(120.0, 100.0), (420.0, 100.0), (720.0, 100.0)]  # (start, length) in the meeting, cut at pauses
MIX_VOX_S = 100.0


def lock() -> dict:
    return json.loads(LOCK.read_text())


def data_root() -> Path:
    return Path(os.path.expanduser(os.environ.get("P1_DATA", lock()["root"])))


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 22), b""):
            h.update(block)
    return h.hexdigest()


def fetch() -> None:
    root = data_root()
    for src in lock()["sources"]:
        for f in src["files"]:
            dest = root / f["file"]
            dest.parent.mkdir(parents=True, exist_ok=True)
            if not (dest.exists() and dest.stat().st_size == f["size"]):
                # The AMI server answers some requests with a random 403 ("unable to read htaccess"): retry.
                for _ in range(20):
                    if subprocess.run(["curl", "-fsS", "-C", "-", "-o", str(dest), f["url"]]).returncode == 0:
                        break
                else:
                    sys.exit(f"download failed: {f['url']}")
            if dest.stat().st_size != f["size"] or sha256(dest) != f["sha256"]:
                sys.exit(f"hash or size mismatch: {dest}")
            print(f"ok {f['file']}")


def write_wav(path: Path, samples: np.ndarray) -> None:
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SR)
        w.writeframes(samples.astype(np.int16).tobytes())


def to_pcm16(data: bytes) -> np.ndarray:
    """Any audio ffmpeg reads, as 16 kHz mono int16."""
    p = subprocess.run(["ffmpeg", "-loglevel", "error", "-i", "pipe:0", "-ar", str(SR), "-ac", "1",
                        "-f", "s16le", "pipe:1"], input=data, capture_output=True, check=True)
    return np.frombuffer(p.stdout, dtype=np.int16)


# ---------------------------------------------------------------- AMI

def ami_turns(zip_path: Path) -> list[dict]:
    """Speaker turns (AMI segments) with their words, from the word-level XML of the manual annotations."""
    turns = []
    with zipfile.ZipFile(zip_path) as z:
        for spk in "ABCD":
            words = ET.fromstring(z.read(f"words/{MEETING}.{spk}.words.xml"))
            order = [el for el in words if el.tag in ("w", "vocalsound", "disfmarker", "gap", "nonvocalsound",
                                                      "comment", "pause")]
            index = {el.get(f"{NITE}id"): i for i, el in enumerate(order)}
            segs = ET.fromstring(z.read(f"segments/{MEETING}.{spk}.segments.xml"))
            for seg in segs:
                ws = []
                for child in seg:
                    m = re.search(r"#id\(([^)]+)\)(?:\.\.id\(([^)]+)\))?", child.get("href", ""))
                    if not m or not m.group(1).startswith(f"{MEETING}.{spk}.words"):
                        continue
                    a = index[m.group(1)]
                    b = index[m.group(2)] if m.group(2) else a
                    for el in order[a:b + 1]:
                        if el.tag != "w":
                            continue  # vocal sounds, disfluency markers and gaps are not words
                        text = (el.text or "").strip()
                        if el.get("punc") == "true":
                            ws.append({"text": text, "punc": True})
                            continue
                        text = re.sub(r"(?<=[A-Za-z])_", "", text)  # spelled acronyms: L_C_D_ -> LCD
                        ws.append({"text": text, "start": float(el.get("starttime")),
                                   "end": float(el.get("endtime"))})
                timed = [w for w in ws if "start" in w]
                if not timed:
                    continue
                turns.append({"speaker": spk, "start": float(seg.get("transcriber_start")),
                              "end": float(seg.get("transcriber_end")), "words": ws})
    turns.sort(key=lambda t: (t["start"], t["speaker"]))
    return turns


def turn_text(t: dict, punct: bool) -> str:
    out = ""
    for w in t["words"]:
        if w.get("punc"):
            out += w["text"] if punct else ""
        else:
            out += (" " if out else "") + w["text"]
    return out


def words_between(turns: list[dict], a: float, b: float) -> str:
    """Reference words whose middle falls in [a, b), in turn order."""
    out = []
    for t in turns:
        out += [w["text"] for w in t["words"] if "start" in w and a <= (w["start"] + w["end"]) / 2 < b]
    return " ".join(out)


def quiet_cut(turns: list[dict], target: float, window: float = 8.0) -> float:
    """The middle of the longest stretch near `target` with no word of any speaker."""
    spans = sorted((w["start"], w["end"]) for t in turns for w in t["words"] if "start" in w)
    best, best_len = target, -1.0
    end = 0.0
    for s, e in spans:
        if s > end and target - window < (s + end) / 2 < target + window and s - end > best_len:
            best, best_len = (s + end) / 2, s - end
        end = max(end, e)
    return best


# ---------------------------------------------------------------- VoxPopuli

def vox_segments(parquet: Path, target_s: float, skip: int = 0) -> list[dict]:
    """Gold-transcript segments in file order, until `target_s` of audio."""
    import pyarrow.parquet as pq

    f = pq.ParquetFile(parquet)
    out, total, seen = [], 0.0, 0
    for g in range(f.metadata.num_row_groups):
        for r in f.read_row_group(g).to_pylist():
            if not r["is_gold_transcript"]:
                continue
            seen += 1
            if seen <= skip:
                continue
            pcm = to_pcm16(r["audio"]["bytes"])
            out.append({"id": r["audio_id"], "speaker": r["speaker_id"], "gender": r["gender"],
                        "text": r["normalized_text"], "raw_text": r["raw_text"], "pcm": pcm})
            total += len(pcm) / SR
            if total >= target_s:
                return out
    return out


def join_segments(segs: list[dict]) -> tuple[np.ndarray, list[dict]]:
    gap = np.zeros(int(GAP_S * SR), dtype=np.int16)
    parts, meta, t = [], [], 0.0
    for i, s in enumerate(segs):
        if i:
            parts.append(gap)
            t += GAP_S
        parts.append(s["pcm"])
        d = len(s["pcm"]) / SR
        meta.append({"id": s["id"], "speaker": s["speaker"], "start": round(t, 3), "end": round(t + d, 3),
                     "text": s["text"]})
        t += d
    return np.concatenate(parts), meta


# ---------------------------------------------------------------- build

def build() -> None:
    data = lock()
    root = data_root()
    src = {f["file"]: root / f["file"] for s in data["sources"] for f in s["files"]}
    made = {}

    # 1. English meeting
    turns = ami_turns(src[f"ami/download/ami_public_manual_1.6.2.zip"])
    ami = to_pcm16(src[f"ami/download/{MEETING}.Mix-Headset.wav"].read_bytes())
    en = root / "en-ami"
    write_wav(en.with_suffix(".wav"), ami)
    en.with_suffix(".txt").write_text("\n".join(turn_text(t, False) for t in turns) + "\n")
    en.with_name("en-ami.turns.json").write_text(json.dumps(
        [{"speaker": t["speaker"], "start": t["start"], "end": t["end"], "text": turn_text(t, True),
          "words": [[w["text"], w["start"], w["end"]] for w in t["words"] if "start" in w]} for t in turns],
        ensure_ascii=False, indent=1) + "\n")
    made["en-ami"] = (len(ami) / SR, f"{MEETING} Mix-Headset, {len(turns)} speaker turns, 4 speakers")

    # 2. Spanish
    vox = vox_segments(src["voxpopuli/download/test-00000-of-00001.parquet"], VOX_TARGET_S)
    es_pcm, es_meta = join_segments(vox)
    es = root / "es-voxpopuli"
    write_wav(es.with_suffix(".wav"), es_pcm)
    es.with_suffix(".txt").write_text("\n".join(m["text"] for m in es_meta) + "\n")
    es.with_name("es-voxpopuli.segments.json").write_text(json.dumps(es_meta, ensure_ascii=False, indent=1) + "\n")
    made["es-voxpopuli"] = (len(es_pcm) / SR, f"first {len(vox)} gold segments of the es test split, "
                                              f"{len({m['speaker'] for m in es_meta})} speakers")

    # 3. Mixed: AMI piece, VoxPopuli piece, alternated. VoxPopuli pieces are whole segments, in file order.
    gap = np.zeros(int(GAP_S * SR), dtype=np.int16)
    parts, texts, pieces, t, vi = [], [], [], 0.0, 0
    for start, length in MIX_AMI:
        a, b = quiet_cut(turns, start), quiet_cut(turns, start + length)
        group, d = [], 0.0
        while d < MIX_VOX_S:
            group.append(es_meta[vi])
            d += es_meta[vi]["end"] - es_meta[vi]["start"] + GAP_S
            vi += 1
        es_a, es_b = group[0]["start"], group[-1]["end"]
        for lang, pcm, text, what in (
                ("en", ami[int(a * SR):int(b * SR)], words_between(turns, a, b), f"{MEETING} {a:.2f}-{b:.2f} s"),
                ("es", es_pcm[int(round(es_a * SR)):int(round(es_b * SR))], " ".join(g["text"] for g in group),
                 f"es-voxpopuli {es_a:.2f}-{es_b:.2f} s, segments {group[0]['id']} .. {group[-1]['id']}")):
            if parts:
                parts.append(gap)
                t += GAP_S
            parts.append(pcm)
            texts.append(text)
            pieces.append({"lang": lang, "start": round(t, 3), "end": round(t + len(pcm) / SR, 3), "source": what})
            t += len(pcm) / SR
    mix_pcm = np.concatenate(parts)
    mix = root / "mix"
    write_wav(mix.with_suffix(".wav"), mix_pcm)
    mix.with_suffix(".txt").write_text("\n".join(texts) + "\n")
    mix.with_name("mix.pieces.json").write_text(json.dumps(pieces, ensure_ascii=False, indent=1) + "\n")
    made["mix"] = (len(mix_pcm) / SR, "3 English and 3 Spanish pieces of about 100 s, alternated, 0.5 s apart")

    data["built"] = []
    for name, (dur, what) in made.items():
        for ext in (".wav", ".txt", {"en-ami": ".turns.json", "es-voxpopuli": ".segments.json",
                                     "mix": ".pieces.json"}[name]):
            p = root / f"{name}{ext}"
            data["built"].append({"file": p.name, "sha256": sha256(p), "size": p.stat().st_size,
                                  **({"duration_s": round(dur, 2), "content": what} if ext == ".wav" else {})})
        print(f"{name}: {dur:.1f} s, {what}")
    LOCK.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n")


def call_wav(blobs: list[bytes], seconds: float) -> np.ndarray:
    """The audio as a call carries it: Opus for voice, 20 kbit/s."""
    codec = ["ffmpeg", "-v", "error", "-i", "pipe:0", "-ac", "1", "-ar", "16000"]
    parts, total = [], 0
    for blob in blobs:
        opus = subprocess.run([*codec, "-c:a", "libopus", "-b:a", "20k", "-application", "voip", "-f", "ogg", "pipe:1"], input=blob, capture_output=True, check=True).stdout
        parts.append(np.frombuffer(subprocess.run([*codec, "-f", "s16le", "pipe:1"], input=opus, capture_output=True, check=True).stdout, np.int16))
        total += len(parts[-1])
        if total >= seconds * SR:
            break
    return np.concatenate(parts)[: int(seconds * SR)]


def voices() -> None:
    import pyarrow.parquet as pq
    from concurrent.futures import ThreadPoolExecutor

    root = data_root()
    days: dict[tuple[str, str], list[bytes]] = {}
    for row in pq.read_table(root / "voxpopuli/download/test-00000-of-00001.parquet").to_pylist():
        if row["speaker_id"] and row["speaker_id"] != "None":
            days.setdefault((row["speaker_id"], row["audio_id"][:8]), []).append(row["audio"]["bytes"])
    out = root / "voices"
    out.mkdir(exist_ok=True)

    def one(item: tuple[tuple[str, str], list[bytes]]) -> None:
        (speaker, day), blobs = item
        write_wav(out / f"{speaker}.{day}.wav", call_wav(blobs, 40))

    with ThreadPoolExecutor(6) as pool:
        list(pool.map(one, days.items()))
    print(f"{len(days)} recordings of {len({speaker for speaker, _ in days})} people in {out}")


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "fetch":
        fetch()
    elif cmd == "build":
        build()
    elif cmd == "voices":
        voices()
    else:
        sys.exit(__doc__)
