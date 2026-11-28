#!/usr/bin/env python3
"""P7 leak check.

prepare <run dir> <host>   writes fresh random markers, the page and the picture for one run.
check <run dir> <bundle id> [--sweep]
                           searches the places of the bundle id, the per-user folders, the unified
                           log since the run started, and (with --sweep) every file under ~/Library,
                           /private/var/folders/<user> and /private/tmp changed since the stamp.
The markers are never printed. Each is searched as UTF-8 and as UTF-16 (WebKit keeps
localStorage values and some IndexedDB strings as UTF-16).
"""
import json, os, secrets, struct, subprocess, sys, zlib

HOME = os.path.expanduser("~")
USER_C = subprocess.run(["getconf", "DARWIN_USER_CACHE_DIR"], capture_output=True, text=True).stdout.strip()
USER_T = subprocess.run(["getconf", "DARWIN_USER_TEMP_DIR"], capture_output=True, text=True).stdout.strip()
USER_ROOT = os.path.dirname(USER_C.rstrip("/"))  # /private/var/folders/xx/yyyy
KINDS = ["text", "image", "title", "clipPlain", "clipConcealed"]


def png_with_text(marker: str) -> bytes:
    """A 32x32 picture whose pixels spell the marker bytes, with the marker in a tEXt chunk too."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    w = h = 32
    seed = marker.encode()
    rows = b"".join(b"\x00" + bytes((seed[(x * 3 + y + c) % len(seed)] for x in range(w) for c in range(3))) for y in range(h))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"tEXt", b"Comment\x00" + seed) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def prepare(run, host):
    os.makedirs(run, exist_ok=True)
    markers = {k: f"ZQP7{k[:3].upper()}{secrets.token_hex(10)}" for k in KINDS}
    lines = [f"<p>Speaker {i % 3 + 1}: line {i} of the meeting about the {markers['text']} plan.</p>" if i % 25 == 0
             else f"<p>Speaker {i % 3 + 1}: line {i}, ordinary words to make the page scroll.</p>" for i in range(300)]
    page = (open(os.path.join(os.path.dirname(__file__), "page.html")).read()
            .replace("{{HOST}}", host).replace("{{TRANSCRIPT}}", "\n".join(lines))
            .replace("{{CLIP_PLAIN}}", markers["clipPlain"]).replace("{{CLIP_CONCEALED}}", markers["clipConcealed"]))
    open(os.path.join(run, "page.html"), "w").write(page)
    open(os.path.join(run, "pic.png"), "wb").write(png_with_text(markers["image"]))
    json.dump(markers, open(os.path.join(run, "markers.json"), "w"))
    return markers


def needles(markers):
    return {k: [m.encode(), m.encode("utf-16-le")] for k, m in markers.items()}


def search_file(path, nd):
    try:
        if os.path.getsize(path) > 512 * 1024 * 1024:
            return set()
        data = open(path, "rb").read()
    except OSError:
        return set()
    return {k for k, ns in nd.items() if any(n in data for n in ns)}


def walk(root, newer=None, skip=()):
    for dirpath, dirs, files in os.walk(root, onerror=lambda e: None):
        dirs[:] = [d for d in dirs if os.path.join(dirpath, d) not in skip]
        for f in files:
            p = os.path.join(dirpath, f)
            try:
                st = os.lstat(p)
            except OSError:
                continue
            if not os.path.isfile(p) or os.path.islink(p):
                continue
            if newer is None or st.st_mtime >= newer or st.st_ctime >= newer:
                yield p


def check(run, bid, sweep):
    markers = json.load(open(os.path.join(run, "markers.json")))
    stamp = os.stat(os.path.join(run, "start.stamp")).st_mtime
    nd = needles(markers)
    places = {
        "Saved Application State": [f"{HOME}/Library/Saved Application State/{bid}.savedState"],
        "~/Library/Caches/<id>": [f"{HOME}/Library/Caches/{bid}"],
        "~/Library/WebKit/<id>": [f"{HOME}/Library/WebKit/{bid}"],
        "~/Library/HTTPStorages/<id>": [f"{HOME}/Library/HTTPStorages/{bid}", f"{HOME}/Library/HTTPStorages/{bid}.binarycookies"],
        "~/Library/Preferences/<id>.plist": [f"{HOME}/Library/Preferences/{bid}.plist"],
        "var/folders C/<id>": [os.path.join(USER_C, bid)],
        "var/folders T/<id>": [os.path.join(USER_T, bid)],
    }
    out = {"places": {}, "files": {}}
    for name, roots in places.items():
        hits, files = set(), []
        for r in roots:
            paths = [r] if os.path.isfile(r) else list(walk(r))
            for p in paths:
                files.append(p.replace(HOME, "~"))
                hits |= search_file(p, nd)
        out["places"][name] = sorted(hits)
        out["files"][name] = files
    # Everything under the per-user folders changed in the run (WebKit, GPU and network processes).
    hits, changed = set(), []
    for p in walk(USER_ROOT, stamp):
        changed.append(p)
        hits |= search_file(p, nd)
    out["places"]["var/folders (all changed)"] = sorted(hits)
    out["changedInUserFolders"] = len(changed)
    out["changedWebKitFiles"] = [p for p in changed if "WebKit" in p or bid in p]
    # Unified log since the stamp.
    since = subprocess.run(["date", "-r", str(int(stamp)), "+%Y-%m-%d %H:%M:%S"], capture_output=True, text=True).stdout.strip()
    log = subprocess.run(["log", "show", "--start", since, "--style", "compact", "--info", "--debug"],
                         capture_output=True).stdout
    out["places"]["unified log"] = sorted(k for k, ns in nd.items() if any(n in log for n in ns))
    if sweep:
        # A full walk of ~/Library takes over 15 minutes on this Mac. Skip the trees that hold other
        # apps' own data (WKWebView in a non-sandboxed app writes none of them), and keep the
        # rest, Daemon Containers and the shared Caches included.
        big = ["Developer", "Containers", "Group Containers", "Application Support", "Mail", "Messages",
               "Photos", "CloudStorage", "Mobile Documents", "Android", "Biome", "Metadata", "pnpm",
               "Python", "Google", "Safari", "IntelligencePlatform", "Trial", "UnifiedAssetFramework",
               "Assistant", "Suggestions", "DuetExpertCenter", "MediaAnalysis", "Spotlight"]
        skip = {f"{HOME}/Library/{b}" for b in big} | {os.path.abspath(run)}
        hits, n, where = set(), 0, {}
        for root in (f"{HOME}/Library", "/private/tmp"):
            for p in walk(root, stamp, skip):
                if p.startswith("/private/tmp/claude-"):
                    continue
                n += 1
                h = search_file(p, nd)
                if h:
                    where[p.replace(HOME, "~")] = sorted(h)
                hits |= h
        out["places"]["sweep ~/Library + /private/tmp (changed)"] = sorted(hits)
        out["sweepFiles"] = n
        out["sweepHits"] = where
    json.dump(out, open(os.path.join(run, "check.json"), "w"), indent=1)
    for name, h in out["places"].items():
        print(f"{name:42} {', '.join(h) if h else 'none'}")


if __name__ == "__main__":
    if sys.argv[1] == "prepare":
        prepare(sys.argv[2], sys.argv[3])
    else:
        check(sys.argv[2], sys.argv[3], "--sweep" in sys.argv)
