# P4 results: the model helper

Question from the [Meetings proposal](../../../docs/design/meetings/proposal.md#the-model-helper): can a local model run in a helper process with no listening port, no named socket and no network, and keep Metal speed?

Answer: yes. A helper that links llama.cpp runs LFM2.5-Audio-1.5B and Gemma 4 E2B inside the App Sandbox, over inherited pipes, with the model files passed as open descriptors. It cannot reach the network, cannot open files by name outside its own folder, offloads every layer to Metal, and is as fast as the unsandboxed helper and `llama-server`.

- Machine: Apple M2 Max, 64 GiB, macOS 26.6.2, arm64. Date: 2026-11-28.
- Runtime: Homebrew llama.cpp 0.9.0 (build 12110), ggml 0.29.0.
- Models: from `../p1-models/models.lock`. The parent checks SHA-256 and size of each file through the same descriptor it passes to the helper.

## Results

8 repeats of each request in one helper process. Median, and the best repeat in brackets. Greedy sampling, at most 256 tokens. "server" is P1's `llama-server` on a UNIX socket with the same raw prompts through `/completion`.

| Candidate | Variant | Load | Text gen tok/s, median (best) | Text prompt tok/s | Audio gen tok/s, median (best) | Audio request ms | Transcript (`say` clip of 7.4 s) |
| --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| lfm2.5-audio-1.5b | sandbox | 0.3 s | 75.8 (168.7) | 15552 | 88.5 (183.4) | 471 | Good morning everyone. The project code name is Brambluic. We ship the new version on Friday, … |
| lfm2.5-audio-1.5b | plain | 0.7 s | 73.2 (117.7) | 9812 | 85.1 (123.5) | 479 | same |
| lfm2.5-audio-1.5b | server | 1.0 s | 70.9 (121.8) | 1414 | 72.7 (178.6) | 550 | same |
| gemma-4-e2b | sandbox | 0.9 s | 37.2 (71.0) | 3328 | 36.9 (50.3) | 978 | Good morning everyone. The project code name is Bramblewick. We shipped the new version on Friday … |
| gemma-4-e2b | plain | 1.0 s | 39.3 (67.6) | 3281 | 33.3 (46.4) | 1113 | same |
| gemma-4-e2b | server | 1.9 s | 34.5 (72.9) | 909 | 34.6 (54.0) | 1044 | same |

Read the speed with care. Other work loaded the Mac during the runs (load average 28 to 78, a virtual machine and other sessions). The repeats vary by up to 2x in every variant. The three variants are within that noise of each other, so the sandbox costs no visible speed. The absolute numbers are not a benchmark. "Load" is the time to the ready frame with the files in the page cache and the Metal shaders cached. The server's prompt rate is lower because its timing has more work in it; it is not a fair comparison.

Each model gives the same text, character for character, in all repeats of all three variants. Request 1 (format a transcript as a list) keeps the marker in each variant. Gemma 4 E2B with no system turn and no thought channel answers directly, so reasoning off works with the raw template.

## Checks

| # | Check | LFM2.5 | Gemma 4 E2B | Evidence |
| --- | --- | --- | --- | --- |
| 1 | `lsof -p <helper>`: only the pipes and the models | pass | pass | Sampled when ready and during the audio request: fd 0, 1, 2 `PIPE`; fd 3r, 4r the two model files; fd 6u to 9u the Metal shader cache. No IPv4, IPv6, `unix`, `systm` or `NPOLICY` entry. The rest are `txt` (the mapped libraries and the mapped model). |
| 2 | Network attempt from inside fails | pass | pass (same binary) | `connect 1.1.1.1:443`: `EPERM` (Operation not permitted). DNS `getaddrinfo`: `EAI_NONAME` (rc 8). UDP `sendto 1.1.1.1:53`: `EPERM`. The unsandboxed build connects, resolves and sends. |
| 3 | Metal inside the sandbox, speed | pass | pass | Log: `GPU name: MTL0 (Apple M2 Max)`, `using embedded metal library`, `offloaded 17/17 layers to GPU` (LFM2.5), `offloaded 36/36 layers to GPU` (Gemma), `CLIP using MTL0 backend`. Speed: see the table. |
| 4 | The helper writes nothing to disk | pass, with one note | pass, with one note | The container holds only `.com.apple.containermanagerd.metadata.plist`. The only files written are the Metal shader cache in `$(getconf DARWIN_USER_CACHE_DIR)com.rendis.lazyworker.p4helper/…/com.apple.metal/`. A binary search for `ZQXMARKER7731` and `Brambl` in the container and in the per-app cache and temp folders finds nothing. |

Note on check 4: the sandbox still lets the helper write in its own container and its per-app cache and temp folders. Metal writes compiled shaders there. A compromised helper could also write there, but it could not send anything out, and the app can delete those folders.

More sandbox facts that this test found:

- Reading by name fails: the model in `~/.cache`, a file in the source folder and `~/.zshrc` all give `EPERM`. Writing to `/private/tmp` gives `EPERM`. So the inherited descriptors are needed, and they are enough.
- llama.cpp loads from a descriptor. The text model goes through `llama_model_load_from_file_ptr(fdopen(fd))`, and it is still memory-mapped (`MTL0_Mapped`). The mmproj has no descriptor API, but `mtmd_init_from_file("/dev/fd/4")` works inside the sandbox.
- A sandboxed binary with no Info.plist does not start: it stops with `SIGTRAP` in `secinit_appsandbox` before `main`. A plain executable starts when it has an Info.plist embedded in `__TEXT,__info_plist` (`-sectcreate`) and a code signing identifier equal to its `CFBundleIdentifier` (`codesign -i`). It needs no `.app` bundle. macOS then makes `~/Library/Containers/com.rendis.lazyworker.p4helper`.
- Homebrew's ggml loads its backends with `dlopen` from `/opt/homebrew/Cellar/ggml/…/libexec`. The sandbox refuses to list that folder, so no backend loads. The sandbox lets the helper read the folder that holds its own executable (observed; it refuses the parent folder). With the backends copied there (`build/sandbox/backends`) and `ggml_backend_load_all_from_path`, CPU and Metal load. The libraries linked at launch load from `/opt/homebrew` without trouble, because dyld maps them before the sandbox starts.

## What this means for the app

- Ship the helper as its own executable in `Contents/MacOS` of the app (Apple's recommended place for a helper tool). Tauri's `externalBin` puts a sidecar there.
- Give it its own sandbox: `com.apple.security.app-sandbox` only, and no `com.apple.security.inherit`. Apple's `inherit` pattern is for a helper of a sandboxed app, and Lazy Worker is not sandboxed. Embed an Info.plist with its own bundle id (for example `com.rendis.lazyworker.model`), and sign it with that identifier.
- Link llama.cpp and ggml statically, with the backends built in (`GGML_BACKEND_DL=OFF`) and the Metal library embedded (`GGML_METAL_EMBED_LIBRARY=ON`). Then the helper loads nothing after start and needs no file in its folder. Shipping the dynamic backends next to it also works, as this test shows.
- Spawn it from Rust with `std::process::Command`: stdin, stdout and stderr piped, and the two model files opened by the app and placed at fixed numbers (3, 4) in `pre_exec` with `dup2`. Tauri's shell plugin cannot pass descriptors. Rust opens every descriptor with `O_CLOEXEC`, so nothing else leaks into the helper; keep it so. Pass an empty environment.
- Check the model hashes in the app through the same descriptors before the helper gets them.
- Keep the frames simple: a length prefix and a JSON answer, as here. The helper keeps the model loaded between requests.
- Delete the helper's cache folder when the app removes a model, if we want no shader cache left.
- Untrusted text (speech, slides) must not be tokenized with special tokens on. This POC tokenizes the whole prompt with `parse_special` on, so text that holds `<|turn>` or `<__media__>` would act as markup. In the app, build the prompt with `mtmd_tokenize_from_parts` and turn special parsing off for untrusted parts.

## Not verified

- Developer ID signing, the hardened runtime and notarization. With the hardened runtime, library validation would refuse ad-hoc or Homebrew dylibs; static linking avoids that. Metal under the hardened runtime is expected to need no entitlement, but this was not run.
- Intel Macs and macOS versions before 26.
- A clean speed run on an idle Mac. The numbers above have a large spread from other load.
- Whether macOS keeps other data for the helper outside the folders searched (for example the unified log). The helper logs only llama.cpp load messages to stderr, which is a pipe.
- A Rust binding: this POC links the C API from C++, because `llama-cpp-2` builds its own copy of llama.cpp instead of the installed 0.9.0, and the C API has everything needed (`llama_model_load_from_file_ptr`, `mtmd_helper_bitmap_init_from_buf` for WAV in memory).

## Run it

Requirements: Homebrew `llama.cpp` 0.9.0 and `ggml`, the models from P1 (`../p1-models/p1.py fetch gemma-4-e2b lfm2.5-audio-1.5b`), Python 3 (standard library only), `say` and `afconvert` (macOS).

```sh
cd poc/meetings/p4-helper
sh build.sh                          # build/plain, build/bare, build/sandbox (with backends/)
export P4_OUT=/some/scratch/dir      # transcripts, logs and lsof output; default build/runs
python3 -I p4.py all                 # the clip, the probes, every candidate and variant, the table
sh check-disk.sh "$P4_OUT"           # check 4
python3 -I p4.py probe sandbox       # check 2 alone: network, DNS, UDP, read and write attempts
```

`P4_REPEATS` sets the repeats (default 8).

## Files

- `helper.cpp`: the helper. Reads frames from stdin, writes frames to stdout, logs to stderr. `--net-test` and `--read-test` are test only.
- `p4.py`: the parent. Checks hashes, opens the files, starts the helper with only the pipes and the two descriptors, runs the requests, samples `lsof`, and writes the table.
- `build.sh`: builds the three variants. `sandbox.entitlements`, `Info.plist`: the sandbox entitlement and the embedded Info.plist.
- `check-disk.sh`: check 4.
