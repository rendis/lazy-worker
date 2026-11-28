#!/usr/bin/env python3
"""P4: run a model in a helper with no port, no named socket and no network.

  p4.py clip                         make the synthetic `say` clip
  p4.py run <candidate> <variant>    variant: plain | sandbox | server
  p4.py all                          every candidate and variant, then the results table

The parent opens the model files, checks their SHA-256 against ../p1-models/models.lock through
the same descriptors, and starts the helper with only stdin, stdout, stderr (pipes) and those two
descriptors. `server` runs P1's `llama-server` on a UNIX socket with the same raw prompts, as the
speed reference. Python standard library only.
"""
import base64, hashlib, http.client, json, os, shutil, socket, statistics, struct, subprocess, sys
import tempfile, threading, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
LOCK = HERE.parent / "p1-models" / "models.lock"
MODELS = Path(os.environ.get("P1_MODELS", Path.home() / ".cache/lazy-worker-poc/models"))
OUT = Path(os.environ.get("P4_OUT", HERE / "build" / "runs"))
BUNDLE_ID = "com.rendis.lazyworker.p4helper"
CONTAINER = Path.home() / "Library/Containers" / BUNDLE_ID
MARKER = "ZQXMARKER7731"          # rare string in the text prompt
AUDIO_MARKER = "Bramblewick"      # rare word spoken in the clip
MEDIA = "<__media__>"             # mtmd_default_marker()
REPEATS = int(os.environ.get("P4_REPEATS", "8"))

TRANSCRIPT = (
    f"Ana: Good morning. Reference {MARKER}. We move the launch to Friday. "
    "Luis: I will update the budget sheet today. "
    "Ana: And Marta writes the release notes by Thursday."
)
TEXT_TASK = ("Format this meeting transcript as a short bulleted list of decisions and tasks, "
             "one line each. Keep the reference code.\n\n" + TRANSCRIPT)
CLIP_TEXT = ("Good morning everyone. The project code name is Bramblewick. "
             "We ship the new version on Friday, and Marta writes the release notes.")
GEMMA_ASR = (  # From the google/gemma-4-E2B-it model card, as in P1.
    "Transcribe the following speech segment in its original language. "
    "Follow these specific instructions for formatting the answer:\n"
    "* Only output the transcription, with no newlines.\n"
    "* When transcribing numbers, write the digits, i.e. write 1.7 and not one point seven, "
    "and write 3 instead of three.")

# Raw prompts from each model's chat template (read from the GGUF). The tokenizer adds BOS.
# Gemma 4 with enable_thinking false: no system turn and no thought channel.
CANDIDATES = {
    "lfm2.5-audio-1.5b": {
        "files": ["lfm2.5-audio-1.5b/LFM2.5-Audio-1.5B-Q8_0.gguf",
                  "lfm2.5-audio-1.5b/mmproj-LFM2.5-Audio-1.5B-Q8_0.gguf"],
        "text": f"<|im_start|>user\n{TEXT_TASK}<|im_end|>\n<|im_start|>assistant\n",
        "audio": f"<|im_start|>system\nPerform ASR.<|im_end|>\n<|im_start|>user\n{MEDIA}<|im_end|>\n"
                 "<|im_start|>assistant\n",
    },
    "gemma-4-e2b": {
        "files": ["gemma-4-e2b/gemma-4-E2B-it-Q8_0.gguf", "gemma-4-e2b/mmproj-gemma-4-E2B-it-Q8_0.gguf"],
        "text": f"<|turn>user\n{TEXT_TASK}<turn|>\n<|turn>model\n",
        "audio": f"<|turn>user\n{GEMMA_ASR}{MEDIA}<turn|>\n<|turn>model\n",
    },
}
HELPERS = {"plain": HERE / "build/plain/p4-helper", "sandbox": HERE / "build/sandbox/p4-helper"}


def clip_path() -> Path:
    return OUT / "clip.wav"


def clip() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    aiff = OUT / "clip.aiff"
    subprocess.run(["say", "-v", "Samantha", "-o", str(aiff), CLIP_TEXT], check=True)
    subprocess.run(["afconvert", "-f", "WAVE", "-d", "LEI16@16000", "-c", "1", str(aiff), str(clip_path())],
                   check=True)
    aiff.unlink()
    print("wrote", clip_path())


def lock_entry(rel: str) -> dict:
    for f in json.loads(LOCK.read_text())["files"]:
        if f["file"] == rel:
            return f
    raise SystemExit(f"{rel} is not in models.lock")


def open_checked(rel: str) -> int:
    """Open a model file and check it through the descriptor the helper will get."""
    want = lock_entry(rel)
    fd = os.open(MODELS / rel, os.O_RDONLY)
    h, size = hashlib.sha256(), 0
    while True:
        b = os.read(fd, 8 << 20)
        if not b:
            break
        h.update(b)
        size += len(b)
    if h.hexdigest() != want["sha256"] or size != want["size"]:
        raise SystemExit(f"{rel}: hash or size does not match models.lock")
    os.lseek(fd, 0, os.SEEK_SET)
    return fd


def lsof(pid: int) -> str:
    return subprocess.run(["lsof", "-n", "-P", "-p", str(pid)], capture_output=True, text=True).stdout


def frame_req(max_tokens: int, prompt: str, media: bytes) -> bytes:
    p = prompt.encode()
    body = struct.pack("<II", max_tokens, len(p)) + p + struct.pack("<I", len(media)) + media
    return struct.pack("<I", len(body)) + body


def read_frame(f) -> dict:
    n = struct.unpack("<I", f.read(4))[0]
    return json.loads(f.read(n))


def run_helper(name: str, variant: str, work: Path) -> dict:
    c = CANDIDATES[name]
    fds = [open_checked(rel) for rel in c["files"]]
    args = [str(HELPERS[variant]), "--model-fd", str(fds[0]), "--mmproj-fd", str(fds[1])]
    if variant == "sandbox":
        args += ["--backend-dir", str(HELPERS[variant].parent / "backends")]
    log = (work / "helper.log").open("wb")
    t0 = time.monotonic()
    proc = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            pass_fds=fds, close_fds=True, env={"PATH": "/usr/bin:/bin"})
    for fd in fds:
        os.close(fd)  # the parent keeps no copy
    pump = threading.Thread(target=lambda: shutil.copyfileobj(proc.stderr, log), daemon=True)
    pump.start()
    ready = read_frame(proc.stdout)
    load = time.monotonic() - t0
    assert ready.get("ready"), ready
    (work / "lsof-ready.txt").write_text(lsof(proc.pid))
    wav = clip_path().read_bytes()
    res = {"load": load, "text": [], "audio": []}
    for i in range(REPEATS):
        for kind, prompt, media in (("text", c["text"], b""), ("audio", c["audio"], wav)):
            proc.stdin.write(frame_req(256, prompt, media))
            proc.stdin.flush()
            if i == 0 and kind == "audio":  # sample the open files while the model works
                threading.Timer(0.3, lambda: (work / "lsof-busy.txt").write_text(lsof(proc.pid))).start()
            res[kind].append(read_frame(proc.stdout))
    proc.stdin.write(struct.pack("<I", 0))
    proc.stdin.close()
    proc.wait(timeout=60)
    pump.join(timeout=10)
    log.close()
    res["exit"] = proc.returncode
    return res


def http_json(sock: str, method: str, path: str, body=None):
    class Conn(http.client.HTTPConnection):
        def connect(self):
            self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            self.sock.connect(sock)
    conn = Conn("localhost", timeout=600)
    conn.request(method, path, body=json.dumps(body) if body is not None else None,
                 headers={"Content-Type": "application/json"})
    r = conn.getresponse()
    data = r.read()
    return r.status, (json.loads(data) if data else None)


def run_server(name: str, work: Path) -> dict:
    """P1's llama-server on a UNIX socket, the same raw prompts through /completion."""
    c = CANDIDATES[name]
    for rel in c["files"]:
        os.close(open_checked(rel))
    sock = str(Path(tempfile.mkdtemp(prefix="p4-", dir="/tmp")) / "llama.sock")
    log = (work / "server.log").open("wb")
    t0 = time.monotonic()
    proc = subprocess.Popen([shutil.which("llama-server"), "-m", str(MODELS / c["files"][0]),
                             "--mmproj", str(MODELS / c["files"][1]), "--host", sock, "--offline",
                             "--no-webui", "-c", "8192", "-np", "1", "--reasoning", "off"],
                            stdout=log, stderr=subprocess.STDOUT)
    try:
        while True:
            if proc.poll() is not None:
                raise SystemExit("llama-server exited")
            try:
                if http_json(sock, "GET", "/health")[0] == 200:
                    break
            except OSError:
                pass
            time.sleep(0.2)
        load = time.monotonic() - t0
        marker = http_json(sock, "GET", "/props")[1].get("media_marker", MEDIA)  # random per server
        wav = base64.b64encode(clip_path().read_bytes()).decode()
        res = {"load": load, "text": [], "audio": []}
        for _ in range(REPEATS):
            for kind, prompt, media in (("text", c["text"], None), ("audio", c["audio"], wav)):
                p = {"prompt_string": prompt.replace(MEDIA, marker), "multimodal_data": [media]} if media else prompt
                st, r = http_json(sock, "POST", "/completion", {"prompt": p, "n_predict": 256,
                                  "temperature": 0, "cache_prompt": False})
                assert st == 200, r
                t = r["timings"]
                res[kind].append({"text": r["content"], "n_prompt": t["prompt_n"], "n_gen": t["predicted_n"],
                                  "prompt_ms": t["prompt_ms"], "gen_ms": t["predicted_ms"]})
    finally:
        proc.terminate()
        proc.wait(timeout=30)
        log.close()
    res["exit"] = proc.returncode
    return res


def run(name: str, variant: str) -> dict:
    work = OUT / name / variant
    work.mkdir(parents=True, exist_ok=True)
    res = run_server(name, work) if variant == "server" else run_helper(name, variant, work)
    (work / "result.json").write_text(json.dumps(res, indent=1, ensure_ascii=False))
    return res


def probe(variant: str) -> str:
    """Test only: the network and file attempts from inside the helper (it then exits)."""
    model = MODELS / CANDIDATES["lfm2.5-audio-1.5b"]["files"][0]
    r = subprocess.run([str(HELPERS[variant]), "--net-test", "--read-test", str(model),
                        "--read-test", str(HERE / "p4.py"), "--read-test", str(Path.home() / ".zshrc")],
                       stdin=subprocess.DEVNULL, capture_output=True, text=True, env={"PATH": "/usr/bin:/bin"})
    return "\n".join(l for l in r.stderr.splitlines() if l.startswith(("NETTEST", "READTEST")))


def tps(rs: list, key: str) -> str:
    """Median and best of the repeats; the best is less sensitive to other load on the Mac."""
    if key == "gen":
        v = [r["n_gen"] / (r["gen_ms"] / 1000) for r in rs if r["n_gen"]]
        return f"{statistics.median(v):.1f} ({max(v):.1f})"
    return f"{statistics.median(r['n_prompt'] / (r['prompt_ms'] / 1000) for r in rs[1:]):.0f}"  # first warms up


def all_runs() -> None:
    if not clip_path().exists():
        clip()
    for variant in HELPERS:
        (OUT / f"probe-{variant}.txt").write_text(probe(variant) + "\n")
    rows = []
    for name in CANDIDATES:
        for variant in ("sandbox", "plain", "server"):
            print(f"== {name} {variant}", flush=True)
            r = run(name, variant)
            rows.append((name, variant, r))
    lines = ["| Candidate | Variant | Load | Text gen tok/s, median (best) | Text prompt tok/s | "
             "Audio gen tok/s, median (best) | Audio request ms | Transcript |",
             "| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |"]
    for name, variant, r in rows:
        audio_ms = statistics.median(a["prompt_ms"] + a["gen_ms"] for a in r["audio"][1:])
        lines.append(f"| {name} | {variant} | {r['load']:.1f} s | {tps(r['text'], 'gen')} | "
                     f"{tps(r['text'], 'prompt')} | {tps(r['audio'], 'gen')} | {audio_ms:.0f} | "
                     f"{r['audio'][0]['text'].strip()[:90]} |")
    table = "\n".join(lines)
    (OUT / "table.md").write_text(table + "\n")
    print(table)


if __name__ == "__main__":
    cmd = sys.argv[1:] or ["all"]
    if cmd[0] == "probe":
        print(probe(cmd[1]))
    elif cmd[0] == "clip":
        clip()
    elif cmd[0] == "run":
        print(json.dumps(run(cmd[1], cmd[2]), indent=1, ensure_ascii=False))
    else:
        all_runs()
