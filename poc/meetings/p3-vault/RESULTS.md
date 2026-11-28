# P3: the encrypted vault

Question: can a vault keep the hard rules (proposal, "Storage: the vault")?

Answer: yes, both ways. Both backends passed tests 1 to 5. Recommendation: **B, the own container**, see the end.

Run on 2026-11-28, arm64, macOS 26.6.2, release build. Data under the session scratchpad `p3/run-20261128-183730/`. Not run on the Intel Monterey Mac.

## How to run

```sh
cargo test --release            # needs P3_DATA=<test data folder>
./run.sh <test data folder>     # tests 1-5 for both backends, about 3 minutes
```

`run.sh` makes a random marker per backend and passes it in `P3_MARKER`. No command prints content or the marker.

## What was built

One cargo project, one `Vault` trait (`src/lib.rs`), two backends.

Shared (`src/crypto.rs`, `src/secure.rs`):

- Vault key: Argon2id from a passphrase. The `argon2` 0.6 defaults are m = 19 MiB, t = 2, p = 1 (the crate's recommended values), 14 to 30 ms. It gives two 32-byte keys.
- A random 32-byte key per meeting, sealed with the vault key (XChaCha20-Poly1305, `chacha20poly1305` 0.11, random 24-byte nonce, AAD = meeting id).
- Each record (kind, time, data) is padded and sealed with its meeting key. The AAD is the meeting id plus a sequence number.
- Keys live in `SecretKey`: on the heap, `mlock`ed, wiped and unlocked on drop. Plain buffers are `Zeroizing`. `setrlimit(RLIMIT_CORE, 0)` runs first in `main`.

A, SQLCipher (`src/sqlc.rs`): `rusqlite` 0.43 with `bundled-sqlcipher` (SQLCipher 4.20, SQLite 3.54.1, CommonCrypto on macOS). Settings: `PRAGMA key` (raw key), `cipher_memory_security = ON`, `temp_store = MEMORY`, `journal_mode = WAL`, `synchronous = FULL`, `secure_delete = ON`, `mmap_size = 0`. Tables `keys(meeting, wrapped)` and `records(meeting, seq, sealed)`. Delete removes the key row, then the records. Compaction runs `wal_checkpoint(TRUNCATE)`, then `VACUUM`.

B, own container (`src/container.rs`): one file, `vault.lwv`. It has a 128-byte header (magic, Argon2 parameters, salt, a passphrase check), then records:
`len u32 | header (kind, meeting, seq) sealed with the vault key, bound to its offset | body`.
The body of a data record is sealed with its meeting key. The body of a key record is the meeting key, sealed with the vault key. Every record is padded to a multiple of 4096 bytes, so key, text and tombstone records look the same. Each append is one `pwrite` plus `fsync`. Open scans the file and cuts a torn or bad last record. Delete overwrites the body of the key record in place with random bytes, syncs, then appends a tombstone. Compaction writes `vault.lwv.compact` (ciphertext only, the headers sealed again for their new offsets), syncs, renames it over the vault and syncs the folder.

`src/spy.rs` is a pass-through SQLite VFS that logs every file SQLite opens or deletes, with its flags. SQLite unlinks a temporary file right after it opens it, so a later search of the disk cannot find it. The log can.

## Results

### A: SQLCipher

| Check | Result |
| --- | --- |
| 1. 30 s meeting | 18 of 18 appends (15 text, 3 pictures). Every text record holds the marker after decryption. |
| 2. Survived after kill -9 at 17 s | 11 of 11 acknowledged appends. Last record at 16.0 s, so 1 s was lost. |
| 3. Leak check | Marker found nowhere: 0 hits in the vault files (also right after the kill, before reopen, with the WAL full), in 8,860 files changed during the run under `$TMPDIR` and `/var/folders/<user>`, and in the files the process opened (`lsof` every 0.2 s). The positive control finds a plain marker. |
| Temp files (spy VFS) | `temp_store = MEMORY`: 0 temp files for a sort, a DISTINCT, a temp table, CREATE INDEX, a statement journal and VACUUM. Control with `temp_store = FILE`: 4 temp files (temp-journal, temp-db). The only files SQLite opened in a meeting were `vault.db`, `vault.db-wal` and `vault.db-journal` (once, at creation, before the switch to WAL). |
| 4. Delete | Reading the meeting again with the vault key is refused ("meeting key not found"). 0 of the 18 captured ciphertexts open with either key from the passphrase. The rows are gone at once. Size went from 766 KB to 53 KB after compaction. |
| 5. Hardening | `RLIMIT_CORE` goes from 0/unlimited to 0/0. `RLIMIT_MEMLOCK` is unlimited. `mlock` succeeded for 4,097 keys, with 0 failures. |
| Write cost per append (fsync) | Text p50 0.22 ms, p95 0.52 ms. 200 KB picture p50 1.5 ms, p95 4.6 ms. |
| Write cost (F_FULLFSYNC) | Text p50 4.9 ms. Picture p50 6.0 ms. |
| File size overhead | 39 % while writing (the WAL grows 17 KB for each text record). 13.5 % after compaction. |
| Files on disk | 4: `vault.db`, `-wal`, `-shm`, plus the `vault.salt` sidecar for Argon2. |

### B: own container

| Check | Result |
| --- | --- |
| 1. 30 s meeting | 18 of 18 appends (15 text, 3 pictures). Every text record holds the marker. |
| 2. Survived after kill -9 at 17 s | 11 of 11 acknowledged appends. Last record at 16.0 s, so 1 s was lost. A torn last record is cut on open (`container_recovers_from_torn_tail`). |
| 3. Leak check | Marker found nowhere (same searches and control as A). The process opened only `vault.lwv`. |
| 4. Delete | Reading again is refused ("authentication failed": the key record is now random bytes). 0 of 18 captured ciphertexts open. **The old record ciphertext stays in the file until compaction**: the probe bytes were found after the delete and gone after compaction. Size went from 705 KB to 8 KB. The other meeting is intact. |
| 5. Hardening | Same process as A: core 0/0, memlock unlimited, mlock with 0 failures. |
| Write cost per append (fsync) | Text p50 0.05 ms, p95 0.06 ms. Picture p50 0.52 ms, p95 0.58 ms. |
| Write cost (F_FULLFSYNC) | Text p50 4.1 ms. Picture p50 4.2 ms. |
| File size overhead | 9.8 %: a 96-byte text record takes 4,096 bytes, and a 200 KB picture takes 208,896 bytes. No growth before compaction. |
| Files on disk | 1: `vault.lwv`. |

`cargo test --release`: 8 of 8 pass. The tests cover round trip and reopen, wrong passphrase, delete and compaction (both backends), torn tail, padding, kill -9 (both backends), no SQLite temp files (with a FILE control), and core dumps and mlock.

## Findings that change the design

1. **A delete does not erase data at once in either backend. Only the key is gone.** In B, the record ciphertext stays until compaction. In A, `secure_delete` zeroes the cells, but old page images stay in the WAL until a checkpoint. Then "delete" must mean: destroy the key now, and compact soon after. The meeting is unreadable from the first step on.
2. **Destroying a key overwrites a file in place.** On APFS, a local snapshot or Time Machine keeps the old block with the wrapped key. Together with the vault key, that block opens the meeting again. The proposal already states this limit. The test cannot show whether APFS overwrites the block in place or writes a new one.
3. **SQLCipher writes plain temporary files unless told not to.** Its design page says: "Other transient files are not encrypted". `bundled-sqlcipher` builds with `SQLITE_TEMP_STORE=2`, so `PRAGMA temp_store = FILE` can still turn temporary files back on. The app must set MEMORY on every connection, or build with `SQLITE_TEMP_STORE=3`, which ignores the pragma (SQLite pragma docs). The spy VFS shows that MEMORY is enough.
4. **SQLCipher encrypts the rollback journal and the WAL** (SQLCipher design page: "Pages in the rollback journal are encrypted…", "page data stored in the WAL file is encrypted"). The test agrees: no marker in the full WAL after the kill. The `-shm` file holds the WAL index, not page data (inference from the SQLite docs, not checked byte by byte).
5. In A, `vault.db` was created with mode 0644. B uses 0600. The app must set 0600, or rely on the container folder's mode.
6. A kill -9 needs only `write` plus `fsync`. Surviving a power loss on macOS needs `F_FULLFSYNC`, about 4 to 6 ms per append in both backends. That is still cheap at one append every 2 s.

## Recommendation: B, the own container

Evidence:

- **One file.** B keeps only `vault.lwv`. A needs 4 files, and the WAL grows and shrinks with each write burst, so write times and sizes show more.
- **Size leaks less.** Every B record is a multiple of 4 KiB, and key, text and delete records look the same. In A, the database grows by pages, and the WAL shows the size of each commit.
- **Cost.** B appends are 4 to 6 times faster at the median (0.05 vs 0.22 ms text, 0.52 vs 1.5 ms picture), and its p95 is steady. Its size overhead is 9.8 % against A's 39 % while writing (13.5 % after compaction).
- **Plain-write surface.** B writes plain data nowhere by construction. A is safe only because of settings (`temp_store`, `cipher_memory_security`), and a later change, a new pragma or a new SQLite feature can undo them.
- **Code.** B is about 350 lines of `container.rs` on two audited RustCrypto crates. A brings a C library and CommonCrypto.

Why A loses even though it gives SQL: the vault holds records that only append, plus a small index. Search and the index already have to be built in memory at unlock (proposal), so SQL on disk buys little. If queries on disk become needed later, A works. It passed every test, under the settings above.

What B still needs before it is the product: a compaction policy (after each delete, or while idle), protection against a crash in the middle of compaction (now: a leftover `.compact` file is dropped on open, and the old file stays whole until the rename), header AAD that binds the file identity, and a file size limit or roll-over.

## Not verified

- `fs_usage` needs root ("'fs_usage' must be run as root"). `lsof` polling every 0.2 s can miss a file that is open for a shorter time. The spy VFS closes that gap for SQLite. B opens no other file (code read).
- The leak check read only the files changed during the run under `/var/folders/<user>` (29 GB in all). It did not search the unified log or crash reports. No crash report is expected from kill -9.
- Whether APFS overwrites the key record block in place. Snapshots and Time Machine were not tested.
- Power loss: `F_FULLFSYNC` cost was measured, not a pulled cable.
- Memory: only the keys are mlocked. Decrypted records, the Argon2 work memory (19 MiB) and SQLite's page cache are wiped (`Zeroizing`, the `zeroize` features, `cipher_memory_security`) but can be swapped. No memory dump was searched.
- Intel and Monterey: not run there.
