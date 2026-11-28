//! Run with P3_DATA set to the folder for test data (see run.sh).

use p3_vault::container::FileVault;
use p3_vault::{crypto, open, secure, Backend, Sync, Vault, KIND_PICTURE, KIND_TEXT};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const PASS: &[u8] = b"p3 test passphrase";
const BIN: &str = env!("CARGO_BIN_EXE_p3-vault");

fn fresh(name: &str) -> PathBuf {
    let base = PathBuf::from(std::env::var("P3_DATA").expect("set P3_DATA to the test data folder"));
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let dir = base.join("cargo-test").join(format!("{name}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn both(f: impl Fn(Backend)) {
    f(Backend::A);
    f(Backend::B);
}

#[test]
fn roundtrip_and_reopen() {
    both(|b| {
        let dir = fresh(&format!("roundtrip-{b:?}"));
        let id = {
            let mut v = open(b, &dir, PASS, Sync::Normal).unwrap();
            let id = v.create_meeting().unwrap();
            v.append(id, KIND_TEXT, 1, b"hello").unwrap();
            v.append(id, KIND_PICTURE, 2, &vec![7u8; 5000]).unwrap();
            id
        };
        let mut v = open(b, &dir, PASS, Sync::Normal).unwrap();
        let recs = v.read(id).unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(&recs[0].data[..], b"hello");
        assert_eq!(recs[1].data.len(), 5000);
        assert_eq!(recs[1].t_ms, 2);
        v.append(id, KIND_TEXT, 3, b"after reopen").unwrap();
        assert_eq!(v.read(id).unwrap().len(), 3);
    });
}

#[test]
fn wrong_passphrase_fails() {
    both(|b| {
        let dir = fresh(&format!("wrongpass-{b:?}"));
        open(b, &dir, PASS, Sync::Normal).unwrap().create_meeting().unwrap();
        assert!(open(b, &dir, b"wrong", Sync::Normal).is_err());
    });
}

#[test]
fn delete_destroys_meeting_and_compaction_keeps_others() {
    both(|b| {
        let dir = fresh(&format!("delete-{b:?}"));
        let mut v = open(b, &dir, PASS, Sync::Normal).unwrap();
        let gone = v.create_meeting().unwrap();
        let keep = v.create_meeting().unwrap();
        for i in 0..5 {
            v.append(gone, KIND_TEXT, i, b"secret").unwrap();
            v.append(keep, KIND_TEXT, i, b"keep").unwrap();
        }
        let sealed = v.sealed_payloads(gone).unwrap();
        v.delete_meeting(gone).unwrap();
        drop(v);
        let mut v = open(b, &dir, PASS, Sync::Normal).unwrap();
        assert!(v.read(gone).is_err(), "deleted meeting still readable");
        assert!(!v.meetings().unwrap().contains(&gone));
        // No key the passphrase gives opens the old ciphertext.
        let salt: [u8; 16] = match b {
            Backend::A => std::fs::read(dir.join("vault.salt")).unwrap().try_into().unwrap(),
            Backend::B => std::fs::read(dir.join("vault.lwv")).unwrap()[24..40].try_into().unwrap(),
        };
        let (k1, k2) = crypto::derive(PASS, &salt).unwrap();
        for (i, s) in sealed.iter().enumerate() {
            let aad = crypto::record_aad(gone, i as u64);
            assert!(crypto::open(&k1, &aad, s).is_err() && crypto::open(&k2, &aad, s).is_err());
        }
        let before = v.disk_bytes().unwrap();
        v.compact().unwrap();
        assert!(v.disk_bytes().unwrap() <= before);
        assert!(v.sealed_payloads(gone).unwrap().is_empty());
        drop(v);
        let mut v = open(b, &dir, PASS, Sync::Normal).unwrap();
        assert_eq!(v.read(keep).unwrap().len(), 5);
        v.append(keep, KIND_TEXT, 9, b"after compact").unwrap();
        assert_eq!(v.read(keep).unwrap().len(), 6);
    });
}

#[test]
fn container_recovers_from_torn_tail() {
    let dir = fresh("torn");
    let id = {
        let mut v = FileVault::open(&dir, PASS, Sync::Normal).unwrap();
        let id = v.create_meeting().unwrap();
        for i in 0..3 {
            v.append(id, KIND_TEXT, i, b"line").unwrap();
        }
        v.write_torn_tail(1000).unwrap();
        id
    };
    let mut v = FileVault::open(&dir, PASS, Sync::Normal).unwrap();
    assert_eq!(v.torn_bytes, 1000);
    assert_eq!(v.read(id).unwrap().len(), 3);
    v.append(id, KIND_TEXT, 3, b"after recovery").unwrap();
    drop(v);
    let mut v = FileVault::open(&dir, PASS, Sync::Normal).unwrap();
    assert_eq!(v.torn_bytes, 0);
    assert_eq!(v.read(id).unwrap().len(), 4);
}

#[test]
fn records_are_padded() {
    let dir = fresh("padding");
    let mut v = FileVault::open(&dir, PASS, Sync::Normal).unwrap();
    let id = v.create_meeting().unwrap();
    let len = |v: &FileVault| std::fs::metadata(v.path()).unwrap().len();
    let a = len(&v);
    v.append(id, KIND_TEXT, 0, b"x").unwrap();
    let b = len(&v);
    v.append(id, KIND_TEXT, 0, &[1u8; 3000]).unwrap();
    let c = len(&v);
    assert_eq!(b - a, 4096);
    assert_eq!(c - b, 4096);
}

#[test]
fn kill_loses_seconds_only() {
    both(|b| {
        let dir = fresh(&format!("kill-{b:?}"));
        let backend = if b == Backend::A { "a" } else { "b" };
        let mut child = Command::new(BIN)
            .args(["meeting", "--backend", backend, "--dir", dir.to_str().unwrap()])
            .args(["--seconds", "30", "--text-every", "0.2", "--pic-every", "1"])
            .env("P3_MARKER", "killtestmarker")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        // Start the clock at the meeting start, not at spawn: a fresh binary
        // can take a second to launch while macOS checks it.
        let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut first = String::new();
        std::io::BufRead::read_line(&mut stdout, &mut first).unwrap();
        assert!(first.starts_with("pid"));
        std::thread::sleep(Duration::from_millis(3000));
        // SAFETY: plain kill of our own child.
        unsafe { libc::kill(child.id() as i32, libc::SIGKILL) };
        child.wait().unwrap();
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut rest).unwrap();
        let acked = rest.lines().filter(|l| l.starts_with("ack")).count();
        let mut v = open(b, &dir, PASS, Sync::Normal).unwrap();
        let id = v.meetings().unwrap()[0];
        let recs = v.read(id).unwrap();
        // Every acknowledged append survived; at most one more was in flight.
        assert!(recs.len() >= acked && recs.len() <= acked + 1, "{b:?}: acked {acked}, survived {}", recs.len());
        let last = recs.iter().map(|r| r.t_ms).max().unwrap();
        assert!(last >= 2600, "{b:?}: last record at {last} ms, killed at ~3000 ms");
    });
}

#[test]
fn sqlite_makes_no_temp_files_in_memory_mode() {
    let dir = fresh("tempcheck");
    let run = |mode: &str| {
        let out = Command::new(BIN)
            .args(["tempcheck", "--dir", dir.join(mode).to_str().unwrap(), "--temp-store", mode])
            .env("P3_MARKER", "tempmarker")
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.ends_with(" TEMP")).count()
    };
    assert_eq!(run("MEMORY"), 0);
    // Control: the check sees temp files when SQLite is allowed to make them.
    assert!(run("FILE") > 0);
}

#[test]
fn core_dumps_off_and_mlock_works() {
    let h = secure::harden();
    assert_eq!(h.core_after, (0, 0));
    let _k = secure::SecretKey::random();
    assert_eq!(secure::mlock_counts().1, 0, "mlock failed");
}
