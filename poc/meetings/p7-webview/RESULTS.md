# P7 results: does the webview leak meeting content to disk?

Question from the [Meetings proposal](../../../docs/design/meetings/proposal.md#windows-and-the-screen): can a Tauri 2 webview window on macOS show a transcript and pictures and leave no trace of them on disk?

Answer: yes, with `incognito(true)`. A window on the non-persistent WebKit store, with the page and the picture served from memory through an own scheme, left no marker in any place we could read, both in plain WKWebView and in Tauri 2.12.7. The same page on the default store left the transcript and the picture in `~/Library/WebKit/<bundle id>`, so the search works.

- Machine: Apple M2 Max, macOS 26.6.2 (25G83), arm64. Xcode 27.2, Swift 6.4.2. Date: 2026-11-28.
- Tauri 2.12.7, tauri-runtime-wry 2.12.5, wry 0.57.3, tao 0.37.2: the versions of `src-tauri/Cargo.lock` (copied to `tauri/Cargo.lock`).
- Test bundle ids: `com.rendis.lazyworker.p7webview` (Swift), `com.rendis.lazyworker.p7tauri` (Tauri). Both ad-hoc signed.

## What the test does

- `p7.py prepare` writes new random markers for each run: the transcript text, the picture, the window title, and two copied lines. The markers are never printed, and never in a binary.
- The page (`page.html`) shows 300 transcript lines (the text marker on 12 of them) and a 32 x 32 PNG whose `tEXt` chunk holds the picture marker. It then writes the transcript on purpose into `localStorage`, `sessionStorage`, IndexedDB (text plus the PNG as a blob), Cache API, a cookie and `history.state`, and scrolls the whole page. The app will never do this. It is the worst case for the store.
- The app reads the page and the PNG once into memory and serves them through `lwmeet://` with `Cache-Control: max-age=3600` (cacheable on purpose).
- Swift app (`swift/main.swift`): `WKWebsiteDataStore.nonPersistent()` or `.default()`, a `WKURLSchemeHandler`, a restorable window with a `restorationClass`, launched with `-NSQuitAlwaysKeepsWindows YES`. It tests copy, then closes the window or not, and quits through `NSApp.terminate`.
- Tauri app (`tauri/src/main.rs`): `WebviewWindowBuilder::new(…, WebviewUrl::CustomProtocol("lwmeet://localhost/index.html"))` with `.incognito(…)`, and `Builder::register_asynchronous_uri_scheme_protocol("lwmeet", …)`. It reads `isPersistent` from the real `WKWebView` and sets `NSWindow.restorable` through `with_webview`.
- `p7.py check`, 10 s after the app quit: each marker as UTF-8 and UTF-16LE (WebKit keeps `localStorage` values as UTF-16) in the places below. `--sweep` adds every file under `~/Library` and `/private/tmp` changed since the run started (the `start.stamp` file), apart from the big trees of other apps' data (listed in `p7.py`). A full walk of `~/Library` took over 15 minutes, so it is pruned.

Run it: `sh build.sh`, `sh build-tauri.sh <target dir>`, then `sh run.sh <runs dir> <name> <app> <bundle id> <host> <persistent|ephemeral> <restorable> <close> [--sweep]` (`host` is `meeting` for Swift and `localhost` for Tauri).

## Results

Runs: **A** Swift, default store, window left open at quit, with sweep (positive control; runs A1 to A4 without sweep gave the same). **T1** Tauri, default store, window closed (positive control). **B** Swift, `nonPersistent()`, restorable, window open at quit, with sweep. **C** Swift, `nonPersistent()`, not restorable, window closed. **T2** Tauri, `incognito(true)`, not restorable, window open at quit, with sweep.

"text, image" means those markers were found. "-" means no marker was found.

| Place searched | A Swift default | T1 Tauri default | B Swift nonPersistent | C Swift nonPersistent | T2 Tauri incognito |
| --- | --- | --- | --- | --- | --- |
| `~/Library/WebKit/<id>` (LocalStorage, IndexedDB) | **text, image** | **text, image** | - | - | - |
| `~/Library/Caches/<id>` (NetworkCache, CacheStorage) | - (salt files only) | - | - | - | - |
| `~/Library/HTTPStorages/<id>` (cookies) | - (no files) | - | - | - | - |
| `~/Library/Saved Application State/<id>.savedState` | - (never created) | - | - | - | - |
| `~/Library/Preferences/<id>.plist` | - (no file) | - | - | - | - |
| `/private/var/folders/…/C/<id>` and `…/T/<id>` | - (no files) | - | - | - | - |
| `/private/var/folders/…` every changed file (GPU and network process caches) | - | - | - | - | - |
| Unified log since the run started (`log show --info --debug`) | - | - | - | - | - |
| Sweep: changed files in `~/Library` and `/private/tmp` | **text, image** (72 files; hits only in the WebKit store above) | not run | - (71 files) | not run | - (28 files) |
| Title marker, both copied-line markers, anywhere | - | - | - | - | - |

Positive control in detail (run A5): the text marker was in `LocalStorage/localstorage.sqlite3-wal` and `IndexedDB/…/IndexedDB.sqlite3`, the picture marker in `IndexedDB/…/1.blob`. The WebKit GPU process wrote only Metal shader caches in `/private/var/folders/…/C/com.apple.WebKit.GPU/com.apple.metal/`, in every mode.

What the page could do in each store (from its own report):

| Store | `localStorage` | `sessionStorage` | IndexedDB | Cache API | Cookie | Origin |
| --- | --- | --- | --- | --- | --- | --- |
| default | ok, written to disk | ok | ok, written to disk | refused: "Request url is not HTTP/HTTPS" | not kept | `lwmeet://meeting`, `lwmeet://localhost` (Tauri), secure context |
| non-persistent | ok, memory only | ok | fails (`error: null`) | refused | not kept | same |

## Tauri 2 options and how they map to WKWebView

From the sources of the pinned versions (`~/.cargo/registry/src/…`), confirmed by the runs (`isPersistent` read from the live `WKWebView`).

| Tauri 2.12.7 | wry 0.57.3 | WKWebView on macOS | Use for Meetings |
| --- | --- | --- | --- |
| [`WebviewWindowBuilder::incognito(true)`](https://docs.rs/tauri/2.12.7/tauri/webview/struct.WebviewWindowBuilder.html#method.incognito) | [`with_incognito`](https://docs.rs/wry/0.57.3/wry/struct.WebViewBuilder.html#method.with_incognito) | `WKWebsiteDataStore.nonPersistentDataStore()`; it wins over the options below (`wkwebview/mod.rs:274-288`) | **yes** |
| [`data_store_identifier([u8; 16])`](https://docs.rs/tauri/2.12.7/tauri/webview/struct.WebviewWindowBuilder.html#method.data_store_identifier) | `with_data_store_identifier` | `WKWebsiteDataStore(forIdentifier:)`, macOS 14+: a separate store that **does persist** | no |
| `data_directory(PathBuf)` | `WebContext` | not used by WKWebView (Tauri's doc for `data_store_identifier` calls it "not being available in WKWebView") | no |
| [`Builder::register_asynchronous_uri_scheme_protocol`](https://docs.rs/tauri/2.12.7/tauri/struct.Builder.html#method.register_asynchronous_uri_scheme_protocol) | `with_asynchronous_custom_protocol` | `WKWebViewConfiguration.setURLSchemeHandler(_:forURLScheme:)` (`wkwebview/mod.rs:294-330`); the origin is `<scheme>://localhost` | **yes**, for pictures |
| none | none | `NSWindow.isRestorable` | set it to `false` through `WebviewWindow::with_webview` and `ns_window()` (tao leaves it `true`: T1 read `isRestorable: true`) |

Apple: [`nonPersistent()`](https://developer.apple.com/documentation/webkit/wkwebsitedatastore/nonpersistent()) "stores website data in memory, and doesn't write that data to disk". [`isRestorable`](https://developer.apple.com/documentation/appkit/nswindow/isrestorable).

## Clipboard

| Copy path | Types on the pasteboard | Concealed |
| --- | --- | --- |
| WebKit's own copy of a selection (`copy:`, as Cmd-C) | `com.apple.webarchive`, `public.rtf`, `public.html`, `public.utf8-plain-text`, `public.utf16-external-plain-text`, `com.apple.WebKit.custom-pasteboard-data`, and legacy names | no |
| Page `copy` listener calls `preventDefault()` and sends the selection to native code, which writes one item with `public.utf8-plain-text` plus `org.nspasteboard.ConcealedType` | `public.utf8-plain-text`, `NSStringPboardType`, `org.nspasteboard.ConcealedType` | yes |

- WebKit offers no way to add a type to its own copy. The Meetings window must catch the `copy` event (and the Copy buttons) and write through the native `CopyText` path with `org.nspasteboard.ConcealedType`. This keeps the rich types (webarchive, HTML, RTF) off the pasteboard too.
- [nspasteboard.org](https://nspasteboard.org/): `ConcealedType` asks history apps to hide the item and not to save it as plain text. `TransientType` asks them not to record it at all. Both are a convention that clipboard managers honor, not a macOS control.
- Neither copied-line marker was found on disk after the runs (the clipboard was put back afterwards). Whether macOS 26 clipboard history in Spotlight was on is not known, so this does not prove that the system honors the type.

## What the app must set

1. Show meeting content only in a window built with `.incognito(true)`. Never in `main` or a remote window: they use the default store, which wrote the transcript and the picture to `~/Library/WebKit/com.rendis.lazyworker` in run A.
2. Serve pictures through `register_asynchronous_uri_scheme_protocol` from decrypted bytes in memory, with `Cache-Control: no-store`. Add that scheme to `img-src` in the content policy of the Meetings page. Tauri adds its policy header only in its own `tauri://` handler (`tauri-2.12.7/src/protocol/tauri.rs:183`) and passes a registered scheme's response through as it is (`src/manager/webview.rs:232-243`). So a page served from the own scheme must send its own `Content-Security-Policy`. Serving the page from `tauri://localhost` and only the pictures from the own scheme keeps the app's policy.
3. Keep content out of web storage anyway. In the incognito store `localStorage` still works (in memory) and IndexedDB fails, so code must not depend on either.
4. Set `NSWindow.restorable = false` on each meeting window through `with_webview` and `ns_window()`, and give it a title with no content.
5. Copy through native code with `org.nspasteboard.ConcealedType`, from a `copy` listener that calls `preventDefault()`.

## Not verified

- The saved window state. No `~/Library/Saved Application State` folder exists on this Mac for any app that is not sandboxed, and AppKit created none for the test app, even with a `restorationClass`, `-NSQuitAlwaysKeepsWindows YES` and the window open at quit. So the title in the saved state was not tested here. Rule 4 is a defense that costs nothing. Test it on a Mac that has the folder, such as the Intel Monterey test Mac.
- `/private/var/folders/…/C/com.apple.WebKit.{WebContent,Networking,GPU}.Sandbox` gave "Operation not permitted" even to `stat`, so they were not searched. Their names suggest compiled sandbox profiles (the readable `…Sandbox.OpenSource/CompiledSandbox` files changed in every run).
- Rendered pixels. A string search cannot find a picture as pixels, such as a window snapshot. No image file was written in any searched place.
- Swap and memory. The non-persistent store keeps content in memory. Memory pages can go to the encrypted swap.
- Tauri IPC from a page on the incognito store, a page from `tauri://localhost` with pictures from `lwmeet://`, and macOS 12 to 15.
- The sweep skips `~/Library/Containers`, `Group Containers`, `Application Support` and other trees of other apps' data (list in `p7.py`). WKWebView in an app that is not sandboxed did not write to them in the control runs, but they were not searched.

Leftovers: the control runs left test data (random markers only) in `~/Library/WebKit/com.rendis.lazyworker.p7webview`, `~/Library/WebKit/com.rendis.lazyworker.p7tauri` and the same names under `~/Library/Caches`. They can be deleted.
