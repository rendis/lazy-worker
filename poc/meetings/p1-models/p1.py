#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.10"
# dependencies = [
#   "numpy>=1.26",
#   "sherpa-onnx==2.0.3",
#   "num2words==0.5.14",
# ]
# ///
"""P1 harness for the Meetings tool: compare transcription models on one audio file.

Commands:
  fetch [candidate ...]           download the pinned models in models.lock and check them
  run <audio.wav> <reference.txt> [--only a,b] [--name NAME] [--lang en|es|mix] [--cpu]
                                  run every candidate whose models are present, write results/<name>.md
  smoke                           make two synthetic clips with `say` and run them

Nothing here sends audio anywhere. The llama.cpp server listens on a UNIX socket only.
"""

from __future__ import annotations

import argparse
import base64
import datetime as dt
import hashlib
import http.client
import io
import json
import os
import platform
import re
import shutil
import signal
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
import unicodedata
import wave
from pathlib import Path

import numpy as np

HERE = Path(__file__).resolve().parent
LOCK = HERE / "models.lock"
RESULTS = HERE / "results"
SAMPLE_RATE = 16000

# Gemma 4 takes 30 s of audio at most (google/gemma-4-E2B-it model card, "Audio and Video Length").
CHUNK_MAX_S = 28.0
CHUNK_MIN_S = 10.0

GEMMA_PROMPT = (
    "Transcribe the following speech segment in its original language. "
    "Follow these specific instructions for formatting the answer:\n"
    "* Only output the transcription, with no newlines.\n"
    "* When transcribing numbers, write the digits, i.e. write 1.7 and not one point seven, "
    "and write 3 instead of three."
)  # From the google/gemma-4-E2B-it model card.

INTEL_NOTE = {
    "whisper.cpp": "yes, CPU (AVX2); not verified on macOS 12",
    "sherpa-onnx": "yes, x86_64 wheel for macOS 10.15+; not verified",
    "llama.cpp": "yes, CPU; needs a llama.cpp build with Gemma 4 / LFM2 audio for macOS 12; not verified",
}

CANDIDATES = [
    {"name": "whisper-large-v3", "runtime": "whisper.cpp", "files": ["ggml-large-v3.bin"]},
    {"name": "whisper-large-v3-turbo", "runtime": "whisper.cpp", "files": ["ggml-large-v3-turbo.bin"]},
    {"name": "parakeet-tdt-0.6b-v3", "runtime": "sherpa-onnx",
     "files": ["sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8"]},
    # Variants for checks, run only when named in --only. Their models are the ones of the base candidate.
    {"name": "parakeet-tdt-0.6b-v3-whole", "runtime": "sherpa-onnx", "base": "parakeet-tdt-0.6b-v3",
     "files": ["sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8"], "whole": True, "extra": True},
    {"name": "whisper-large-v3-chunks", "runtime": "whisper.cpp", "base": "whisper-large-v3",
     "files": ["ggml-large-v3.bin"], "chunks": True, "extra": True},
    {"name": "whisper-large-v3-turbo-chunks", "runtime": "whisper.cpp", "base": "whisper-large-v3-turbo",
     "files": ["ggml-large-v3-turbo.bin"], "chunks": True, "extra": True},
    {"name": "gemma-4-e2b", "runtime": "llama.cpp",
     "files": ["gemma-4-E2B-it-Q8_0.gguf", "mmproj-gemma-4-E2B-it-Q8_0.gguf"],
     "system": None, "prompt": GEMMA_PROMPT},
    {"name": "gemma-4-e4b", "runtime": "llama.cpp",
     "files": ["gemma-4-E4B-it-Q8_0.gguf", "mmproj-gemma-4-E4B-it-Q8_0.gguf"],
     "system": None, "prompt": GEMMA_PROMPT},
    # The LFM2.5-Audio-1.5B-GGUF card asks for the system prompt "Perform ASR." and no user text.
    {"name": "lfm2.5-audio-1.5b", "runtime": "llama.cpp",
     "files": ["LFM2.5-Audio-1.5B-Q8_0.gguf", "mmproj-LFM2.5-Audio-1.5B-Q8_0.gguf"],
     "system": "Perform ASR.", "prompt": None},
]

SKIPPED = [
    ("embeddinggemma-2 + reader", "No reader layer from an allowed publisher. The runnable ones "
     "(tc3oliver/Embed2ASR-v1, mlboydaisuke/EmbeddingGemma-2-Transcribe-*) are personal accounts. "
     "English only."),
]


# ---------------------------------------------------------------- models

def lock() -> dict:
    return json.loads(LOCK.read_text())


def models_root() -> Path:
    return Path(os.path.expanduser(os.environ.get("P1_MODELS", lock()["root"])))


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 22), b""):
            h.update(block)
    return h.hexdigest()


def fetch(names: list[str]) -> None:
    data = lock()
    root = models_root()
    changed = False
    for entry in data["files"]:
        if names and entry["candidate"] not in names:
            continue
        dest = root / entry["file"]
        dest.parent.mkdir(parents=True, exist_ok=True)
        if dest.exists() and dest.stat().st_size == entry["size"]:
            print(f"have  {entry['file']}")
        else:
            print(f"fetch {entry['url']}")
            part = dest.with_name(dest.name + ".part")
            subprocess.run(["curl", "-fL", "--retry", "3", "-C", "-", "-o", str(part), entry["url"]], check=True)
            part.rename(dest)
        if dest.stat().st_size != entry["size"] or sha256(dest) != entry["sha256"]:
            dest.unlink()
            sys.exit(f"hash or size mismatch, file removed: {entry['file']}")
        if "extract" in entry:
            changed |= extract(entry, dest)
    if changed:
        LOCK.write_text(json.dumps(data, indent=2) + "\n")
        print("recorded extracted files in models.lock")


def extract(entry: dict, archive: Path) -> bool:
    """Unpack once. Record the unpacked files the first time, check them after that."""
    out = archive.parent
    with tarfile.open(archive) as tar:
        members = [m for m in tar.getmembers() if m.isfile()]
        missing = [m for m in members if not (out / m.name).exists()]
        if missing:
            tar.extractall(out, filter="data")
    found = [{"file": m.name, "sha256": sha256(out / m.name), "size": (out / m.name).stat().st_size}
             for m in sorted(members, key=lambda m: m.name)]
    if not entry["extract"]:
        entry["extract"] = found
        return True
    if found != entry["extract"]:
        sys.exit(f"unpacked files differ from models.lock: {archive}")
    return False


def candidate_paths(c: dict) -> list[Path] | None:
    folder = models_root() / c.get("base", c["name"])
    paths = [folder / f for f in c["files"]]
    return paths if all(p.exists() for p in paths) else None


def disk_size(paths: list[Path]) -> int:
    total = 0
    for p in paths:
        if p.is_dir():
            total += sum(f.stat().st_size for f in p.rglob("*") if f.is_file())
        else:
            total += p.stat().st_size
    return total


# ---------------------------------------------------------------- audio

def read_wav(path: Path) -> np.ndarray:
    with wave.open(str(path)) as w:
        if (w.getframerate(), w.getnchannels(), w.getsampwidth()) != (SAMPLE_RATE, 1, 2):
            sys.exit(f"{path}: need 16 kHz mono 16-bit WAV. Convert with: "
                     f"ffmpeg -i in -ar 16000 -ac 1 -c:a pcm_s16le out.wav")
        return np.frombuffer(w.readframes(w.getnframes()), dtype=np.int16)


def wav_bytes(samples: np.ndarray) -> bytes:
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(SAMPLE_RATE)
        w.writeframes(samples.astype(np.int16).tobytes())
    return buf.getvalue()


def chunks_at_pauses(samples: np.ndarray) -> list[tuple[int, int]]:
    """Cut at the quietest 300 ms between CHUNK_MIN_S and CHUNK_MAX_S, never at a fixed length."""
    hop = SAMPLE_RATE // 100  # 10 ms frames
    n = len(samples) // hop
    frames = samples[: n * hop].astype(np.float32).reshape(n, hop)
    energy = np.convolve((frames ** 2).mean(axis=1), np.ones(30) / 30, mode="same")
    cuts, start = [], 0
    while len(samples) - start > CHUNK_MAX_S * SAMPLE_RATE:
        lo = (start + int(CHUNK_MIN_S * SAMPLE_RATE)) // hop
        hi = (start + int(CHUNK_MAX_S * SAMPLE_RATE)) // hop
        cut = (lo + int(np.argmin(energy[lo:hi]))) * hop
        cuts.append((start, cut))
        start = cut
    cuts.append((start, len(samples)))
    return cuts


# ---------------------------------------------------------------- word error rate

# Hesitations only. Spanish "este", "pues" and "bueno" are real words too, so they stay.
FILLERS = {"uh", "um", "umm", "hmm", "hm", "mm", "mmm", "mhm", "huh", "er", "erm", "ah", "eh", "ehm", "em"}
ES_HINT = {"el", "la", "los", "las", "de", "del", "que", "y", "en", "por", "para", "con", "una", "un", "es",
           "se", "lo", "al", "más", "millones", "euros", "año", "años", "señor", "señora"}
EN_HINT = {"the", "and", "of", "to", "is", "that", "it", "we", "you", "in", "for", "this", "on", "be", "are",
           "million", "euros", "year", "years", "percent"}


def number_words(tok: str, lang: str) -> str:
    from num2words import num2words

    m = re.fullmatch(r"(\d+)(st|nd|rd|th)", tok)
    if m and lang == "en":
        return num2words(int(m.group(1)), lang="en", to="ordinal")
    m = re.fullmatch(r"(\d+)[.,](\d+)", tok)
    if m:  # a decimal; thousands separators are gone already
        point = "point" if lang == "en" else "coma"
        return f"{num2words(int(m.group(1)), lang=lang)} {point} " + \
            " ".join(num2words(int(d), lang=lang) for d in m.group(2))
    if tok.isdigit():
        return num2words(int(tok), lang=lang)
    return tok


def normalize(text: str, lang: str = "en", fillers: bool = True) -> list[str]:
    """Lowercase, no punctuation, no tags, numbers as words in the language of the reference.

    `lang` is "en", "es" or "mix"; for "mix", each number takes the language of the words around it.
    """
    text = unicodedata.normalize("NFC", text.lower())
    text = re.sub(r"\[[^\]]*\]|\([^)]*\)|\{[^}]*\}|<[^>]*>", " ", text)  # [blank_audio], (laughs), {vocalsound}
    text = re.sub(r"[\u2019\u2018'`]", "", text)  # it's -> its on both sides
    text = re.sub(r"(?<=\d)[,.](?=\d{3}\b)", "", text)  # 1,000 / 1.000 -> 1000
    text = re.sub(r"(?<=\d)\s*%", " %", text)
    text = re.sub(r"(?<=\d)(?=[a-z])", " ", text) if lang != "en" else text  # 20h -> 20 h
    toks = re.findall(r"\d+(?:[.,]\d+)?(?:st|nd|rd|th)?|%|[^\W\d_]+|\d+", text)
    out = []
    for i, tok in enumerate(toks):
        lg = lang
        if lang == "mix" and (tok[0].isdigit() or tok == "%"):
            near = toks[max(0, i - 4):i + 5]
            lg = "es" if sum(t in ES_HINT for t in near) > sum(t in EN_HINT for t in near) else "en"
        if tok == "%":
            out += ["percent"] if lg == "en" else ["por", "ciento"]
        elif tok[0].isdigit():
            words = number_words(tok, lg)
            out += "".join(ch if unicodedata.category(ch)[0] == "L" else " " for ch in words).split()
        else:
            out.append(tok)
    return out if fillers else [w for w in out if w not in FILLERS]


def wer(reference: str, hypothesis: str, lang: str = "en", fillers: bool = True) -> float:
    ref, hyp = normalize(reference, lang, fillers), normalize(hypothesis, lang, fillers)
    prev = list(range(len(hyp) + 1))
    for i, r in enumerate(ref, 1):
        cur = [i] + [0] * len(hyp)
        for j, h in enumerate(hyp, 1):
            cur[j] = min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (r != h))
        prev = cur
    return prev[-1] / max(len(ref), 1)


# ---------------------------------------------------------------- measurement

def parse_time_l(stderr: str) -> dict:
    """`/usr/bin/time -l` on macOS prints the peak resident size and the peak memory footprint in bytes."""
    out = {}
    m = re.search(r"(\d+)\s+maximum resident set size", stderr)
    if m:
        out["rss"] = int(m.group(1))
    m = re.search(r"(\d+)\s+peak memory footprint", stderr)
    if m:
        out["footprint"] = int(m.group(1))
    return out


class Failed(Exception):
    pass


OPTS = {"cpu": False}  # --cpu: no GPU in whisper.cpp and llama.cpp (sherpa-onnx runs on the CPU anyway)


def run_whisper(c: dict, paths: list[Path], audio: Path, work: Path) -> dict:
    """The whole file, language detected once. The -chunks variant passes the pause chunks as files to one
    process, so the model loads once and each chunk detects its own language."""
    out = work / c["name"]
    cmd = ["/usr/bin/time", "-l", shutil.which("whisper-cli") or "whisper-cli",
           "-m", str(paths[0]), "-l", "auto", "-nt", "-otxt",
           "-t", str(min(8, os.cpu_count() or 4))] + (["-ng"] if OPTS["cpu"] else [])
    chunk_dir = None
    if c.get("chunks"):
        chunk_dir = Path(tempfile.mkdtemp(prefix="p1-chunks-", dir=work))
        samples = read_wav(audio)
        files = []
        for i, (a, b) in enumerate(chunks_at_pauses(samples)):
            f = chunk_dir / f"{i:05d}.wav"
            f.write_bytes(wav_bytes(samples[a:b]))
            files += ["-f", str(f)]
        cmd += files
    else:
        cmd += ["-f", str(audio), "-of", str(out)]
    t0 = time.monotonic()
    p = subprocess.run(cmd, capture_output=True, text=True)
    wall = time.monotonic() - t0
    if p.returncode != 0:
        raise Failed(tail(p.stderr))
    load = re.search(r"load time =\s*([\d.]+) ms", p.stderr)
    load_s = float(load.group(1)) / 1000 if load else 0.0
    if chunk_dir:
        texts = [f.with_name(f.name + ".txt").read_text().strip() for f in sorted(chunk_dir.glob("*.wav"))]
        langs = re.findall(r"auto-detected language: (\w+)", p.stderr)
        for f in chunk_dir.iterdir():
            f.unlink()
        chunk_dir.rmdir()
        return {"text": " ".join(texts), "load": load_s, "work": wall - load_s, **parse_time_l(p.stderr),
                "note": "languages " + ",".join(f"{l}:{langs.count(l)}" for l in sorted(set(langs)))}
    langs = re.findall(r"auto-detected language: (\w+)", p.stderr)
    return {"text": out.with_suffix(".txt").read_text(), "load": load_s, "work": wall - load_s,
            **parse_time_l(p.stderr), **({"note": f"language {langs[0]}"} if langs else {})}


def run_sherpa(c: dict, paths: list[Path], audio: Path, work: Path) -> dict:
    out = work / f"{c['name']}.json"
    cmd = ["/usr/bin/time", "-l", sys.executable, "-I", str(Path(__file__)), "_sherpa",
           str(paths[0]), str(audio), str(out), "whole" if c.get("whole") else "chunks"]
    p = subprocess.run(cmd, capture_output=True, text=True)
    if p.returncode != 0:
        errors = [l for l in p.stderr.splitlines() if "Error" in l]  # the usage lines of `time` come last
        raise Failed(errors[-1].strip() if errors else tail(p.stderr))
    res = json.loads(out.read_text())
    return {**res, **parse_time_l(p.stderr)}


def sherpa_worker(model_dir: str, audio: str, out: str, mode: str = "chunks") -> None:
    import sherpa_onnx

    d = Path(model_dir)
    t0 = time.monotonic()
    rec = sherpa_onnx.OfflineRecognizer.from_transducer(
        encoder=str(d / "encoder.int8.onnx"), decoder=str(d / "decoder.int8.onnx"),
        joiner=str(d / "joiner.int8.onnx"), tokens=str(d / "tokens.txt"),
        num_threads=min(8, os.cpu_count() or 4), model_type="nemo_transducer")
    load = time.monotonic() - t0
    samples = read_wav(Path(audio))
    t0 = time.monotonic()
    texts = []
    for a, b in chunks_at_pauses(samples) if mode == "chunks" else [(0, len(samples))]:
        s = rec.create_stream()
        s.accept_waveform(SAMPLE_RATE, samples[a:b].astype(np.float32) / 32768.0)
        rec.decode_stream(s)
        texts.append(s.result.text.strip())
    Path(out).write_text(json.dumps({"text": " ".join(texts), "load": load, "work": time.monotonic() - t0}))


class UnixHTTP(http.client.HTTPConnection):
    def __init__(self, path: str, timeout: float = 600):
        super().__init__("localhost", timeout=timeout)
        self.unix_path = path

    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.settimeout(self.timeout)
        self.sock.connect(self.unix_path)


def http_json(sock: str, method: str, path: str, body: dict | None = None) -> tuple[int, dict]:
    conn = UnixHTTP(sock)
    try:
        conn.request(method, path, body=json.dumps(body) if body else None,
                     headers={"Content-Type": "application/json"})
        r = conn.getresponse()
        raw = r.read()
        return r.status, json.loads(raw or b"{}")
    finally:
        conn.close()


def run_llama(c: dict, paths: list[Path], audio: Path, work: Path) -> dict:
    sock = str(Path(tempfile.mkdtemp(prefix="p1-", dir="/tmp")) / "llama.sock")  # short path: sun_path limit
    log = work / f"{c['name']}.server.log"
    cmd = ["/usr/bin/time", "-l", shutil.which("llama-server") or "llama-server",
           "-m", str(paths[0]), "--mmproj", str(paths[1]), "--host", sock, "--offline", "--no-webui",
           "-c", "8192", "-np", "1", "--reasoning", "off"]  # Gemma 4 E4B thinks by default and runs out of tokens.
    if OPTS["cpu"]:
        cmd += ["--device", "none", "-ngl", "0", "--no-mmproj-offload"]
    with log.open("w") as logf:
        proc = subprocess.Popen(cmd, stdout=logf, stderr=subprocess.STDOUT)
    t0 = time.monotonic()
    try:
        while True:
            if proc.poll() is not None:
                raise Failed("server exited: " + tail(log.read_text()))
            if time.monotonic() - t0 > 600:
                raise Failed("server did not start in 600 s")
            try:
                if http_json(sock, "GET", "/health")[0] == 200:
                    break
            except OSError:
                pass
            time.sleep(0.2)
        load = time.monotonic() - t0
        samples = read_wav(audio)
        texts, truncated = [], 0
        t0 = time.monotonic()
        for a, b in chunks_at_pauses(samples):
            content = []
            if c["prompt"]:
                content.append({"type": "text", "text": c["prompt"]})  # Gemma: text first, then audio.
            content.append({"type": "input_audio", "input_audio": {
                "data": base64.b64encode(wav_bytes(samples[a:b])).decode(), "format": "wav"}})
            messages = ([{"role": "system", "content": c["system"]}] if c["system"] else []) + \
                [{"role": "user", "content": content}]
            status, res = http_json(sock, "POST", "/v1/chat/completions",
                                    {"messages": messages, "temperature": 0, "max_tokens": 512})
            if status != 200:
                raise Failed(f"HTTP {status}: {json.dumps(res)[:400]}")
            choice = res["choices"][0]
            if choice.get("finish_reason") == "length":
                truncated += 1
            texts.append((choice["message"].get("content") or "").strip())
        work_s = time.monotonic() - t0
    finally:
        stop_under_time(proc)
    return {"text": " ".join(texts), "load": load, "work": work_s, **parse_time_l(log.read_text()),
            **({"note": f"{truncated} chunk(s) hit max_tokens"} if truncated else {})}


def stop_under_time(proc: subprocess.Popen) -> None:
    """Stop the server that runs under /usr/bin/time, so time prints its usage."""
    kids = subprocess.run(["pgrep", "-P", str(proc.pid)], capture_output=True, text=True).stdout.split()
    for pid in kids:
        os.kill(int(pid), signal.SIGTERM)
    try:
        proc.wait(timeout=30)
    except subprocess.TimeoutExpired:
        for pid in kids:
            os.kill(int(pid), signal.SIGKILL)
        proc.wait()


RUNNERS = {"whisper.cpp": run_whisper, "sherpa-onnx": run_sherpa, "llama.cpp": run_llama}


def tail(text: str, n: int = 6) -> str:
    return " | ".join(line.strip() for line in text.strip().splitlines()[-n:])


# ---------------------------------------------------------------- report

def gb(n: int | None) -> str:
    return f"{n / 1e9:.2f} GB" if n else "-"


def versions() -> str:
    out = []
    for tool, args in (("whisper-cli", ["--version"]), ("llama-server", ["--version"])):
        try:
            p = subprocess.run([tool, *args], capture_output=True, text=True, timeout=30)
            line = next((l for l in (p.stdout + p.stderr).splitlines() if "version" in l.lower()), "?")
            out.append(f"{tool}: {line.strip()}")
        except (OSError, subprocess.TimeoutExpired):
            out.append(f"{tool}: not found")
    try:
        import sherpa_onnx
        out.append(f"sherpa-onnx: {sherpa_onnx.__version__}")
    except Exception:  # noqa: BLE001
        pass
    return "; ".join(out)


def machine() -> str:
    def sysctl(k):
        return subprocess.run(["sysctl", "-n", k], capture_output=True, text=True).stdout.strip()
    mem = int(sysctl("hw.memsize") or 0) / 2**30
    return f"{sysctl('machdep.cpu.brand_string')}, {mem:.0f} GiB, macOS {platform.mac_ver()[0]}, {platform.machine()}"


def run(audio: Path, reference: Path, only: list[str], name: str | None, lang: str = "en") -> Path:
    """Rows of candidates that this call does not run are kept from the last call with the same name,
    in results/<name>/rows.json, so one candidate can be run again alone."""
    samples = read_wav(audio)
    duration = len(samples) / SAMPLE_RATE
    ref_text = reference.read_text()
    name = name or audio.stem
    RESULTS.mkdir(exist_ok=True)
    work = RESULTS / name  # transcripts and logs, ignored by git
    work.mkdir(exist_ok=True)
    store = work / "rows.json"
    saved = json.loads(store.read_text()) if store.exists() else {}
    for c in CANDIDATES:
        if (only and c["name"] not in only) or (not only and c.get("extra")):
            continue
        paths = candidate_paths(c)
        row = {"device": "CPU only" if OPTS["cpu"] else "default (Metal GPU for whisper.cpp and llama.cpp)"}
        if not paths:
            row["status"] = "models missing (run `./p1.py fetch`)"
        else:
            row["size"] = disk_size(paths)
            print(f"run {c['name']} ...", flush=True)
            load_before = os.getloadavg()[0]
            try:
                res = RUNNERS[c["runtime"]](c, paths, audio, work)
                (work / f"{c['name']}.txt").write_text(res["text"] + "\n")
                row.update(res, status="ok" + (f" ({res['note']})" if "note" in res else ""),
                           wer=wer(ref_text, res["text"], lang), wer_nf=wer(ref_text, res["text"], lang, False),
                           rtf=res["work"] / duration)
                row.pop("text")
            except Failed as e:
                row["status"] = f"failed: {e}"[:300]
            row["loadavg"] = [round(load_before, 1), round(os.getloadavg()[0], 1)]
            row["date"] = dt.datetime.now().isoformat(timespec="minutes")
        print(f"  {row['status']}" + (f"  WER {row['wer']:.1%}  RTF {row['rtf']:.3f}" if "wer" in row else ""))
        saved[c["name"]] = row
    store.write_text(json.dumps(saved, indent=1) + "\n")

    ref_words = len(normalize(ref_text, lang))
    lines = [f"# P1 results: {name}", "",
             f"- Audio: `{audio.name}`, {duration:.1f} s, {len(chunks_at_pauses(samples))} chunks at pauses "
             f"(max {CHUNK_MAX_S:.0f} s; whisper.cpp takes the whole file unless the name ends in -chunks)",
             f"- Reference: `{reference.name}`, {ref_words} words after normalization ({lang})",
             f"- Machine: {machine()}",
             f"- Runtimes: {versions()}", "",
             "WER: lowercase, no punctuation, no tags such as `[BLANK_AUDIO]` or `{vocalsound}`, apostrophes "
             "dropped (it's = its), digits written as words in the reference language (num2words). "
             "WER-nf: the same without hesitations (" + ", ".join(sorted(FILLERS)) + ") on both sides. "
             "RTF: transcription time / audio length, model load excluded (shown apart). "
             "Memory: `/usr/bin/time -l` of the runtime process. Load avg: 1-minute load before and after "
             "the run (other work can share the machine).", "",
             "| Candidate | Runtime | Device | WER | WER-nf | RTF | Load | Peak RSS | Peak footprint | Size on disk "
             "| Load avg | Date | Status |",
             "| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- | --- | --- |"]
    for c in CANDIDATES:
        r = saved.get(c["name"])
        if not r:
            continue
        ok = r["status"].startswith("ok")
        lines.append("| " + " | ".join([
            c["name"], c["runtime"], "CPU" if r["device"] == "CPU only" else "default",
            f"{r['wer']:.1%}" if ok else "-", f"{r['wer_nf']:.1%}" if ok else "-", f"{r['rtf']:.3f}" if ok else "-",
            f"{r['load']:.1f} s" if ok else "-", gb(r.get("rss")), gb(r.get("footprint")), gb(r.get("size")),
            " / ".join(map(str, r.get("loadavg", []))) or "-", r.get("date", "-"),
            r["status"].replace("|", "/")]) + " |")
    lines += ["", "Intel Mac: " + "; ".join(f"{k}: {v}" for k, v in INTEL_NOTE.items()) + "."]
    for n, why in SKIPPED:
        lines.append(f"Skipped: {n}: {why}")
    out = RESULTS / f"{name}.md"
    out.write_text("\n".join(lines) + "\n")
    print(f"wrote {out}")
    return out


SMOKE = {
    "smoke-es": ("Paulina", "Buenos días a todos. Hoy revisamos el presupuesto del segundo trimestre. "
                 "Marta presentará los resultados de ventas y después decidiremos las prioridades "
                 "para el próximo mes. El equipo de soporte pidió más personas, porque las consultas "
                 "crecieron mucho desde enero. También tenemos que elegir la fecha de la reunión con "
                 "el cliente de Valparaíso. Si nadie tiene preguntas, empezamos con las ventas."),
    "smoke-en": ("Samantha", "Good morning everyone. Today we review the budget for the second quarter. "
                 "Mark will present the sales results and then we will decide the priorities "
                 "for next month. The support team asked for more people, because the questions "
                 "grew a lot since January. We also have to choose the date of the meeting with "
                 "the client in Seattle. If nobody has questions, we start with sales."),
}


def smoke() -> None:
    """Synthetic clips only: macOS `say`, never the microphone. smoke-mix is both, over 30 s, to test cuts."""
    audio_dir = HERE / "audio"
    audio_dir.mkdir(exist_ok=True)
    for name, (voice, text) in SMOKE.items():
        aiff, wav, ref = audio_dir / f"{name}.aiff", audio_dir / f"{name}.wav", audio_dir / f"{name}.txt"
        subprocess.run(["say", "-v", voice, "-o", str(aiff), text], check=True)
        subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", str(aiff), "-ar", "16000", "-ac", "1",
                        "-c:a", "pcm_s16le", str(wav)], check=True)
        aiff.unlink()
        ref.write_text(text + "\n")
    mix = audio_dir / "smoke-mix.wav"
    pause = np.zeros(SAMPLE_RATE // 2, dtype=np.int16)
    mix.write_bytes(wav_bytes(np.concatenate(
        [read_wav(audio_dir / "smoke-es.wav"), pause, read_wav(audio_dir / "smoke-en.wav")])))
    (audio_dir / "smoke-mix.txt").write_text(SMOKE["smoke-es"][1] + " " + SMOKE["smoke-en"][1] + "\n")
    for name in (*SMOKE, "smoke-mix"):
        run(audio_dir / f"{name}.wav", audio_dir / f"{name}.txt", [], name, {"smoke-es": "es", "smoke-en": "en"}.get(name, "mix"))


def main() -> None:
    if len(sys.argv) > 1 and sys.argv[1] == "_sherpa":
        sherpa_worker(*sys.argv[2:6])
        return
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    f = sub.add_parser("fetch")
    f.add_argument("candidates", nargs="*")
    r = sub.add_parser("run")
    r.add_argument("audio", type=Path)
    r.add_argument("reference", type=Path)
    r.add_argument("--only", default="", help="comma-separated candidate names")
    r.add_argument("--name", help="results/<name>.md (default: audio file name)")
    r.add_argument("--lang", default="en", choices=["en", "es", "mix"], help="language of the reference, for numbers")
    r.add_argument("--cpu", action="store_true", help="no GPU in whisper.cpp and llama.cpp")
    sub.add_parser("smoke")
    a = ap.parse_args()
    if a.cmd == "fetch":
        fetch(a.candidates)
    elif a.cmd == "run":
        OPTS["cpu"] = a.cpu
        run(a.audio, a.reference, [x for x in a.only.split(",") if x], a.name, a.lang)
    else:
        smoke()


if __name__ == "__main__":
    main()
