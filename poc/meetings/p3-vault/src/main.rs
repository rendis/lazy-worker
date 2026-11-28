//! P3 vault CLI. Content never reaches stdout: commands print counts and
//! times only. The passphrase comes from P3_PASS, the marker from P3_MARKER.

use p3_vault::{crypto, secure, spy, sqlc, Backend, Result, Sync, KIND_PICTURE, KIND_TEXT};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

struct Args {
    cmd: String,
    backend: Backend,
    dir: PathBuf,
    sync: Sync,
    seconds: f64,
    text_every: f64,
    pic_every: f64,
    n: usize,
    temp_store: String,
}

fn parse() -> Result<Args> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().ok_or("usage: p3-vault <meeting|verify|delete-test|harden|tempcheck|bench> [options]")?;
    let mut a = Args {
        cmd,
        backend: Backend::B,
        dir: PathBuf::new(),
        sync: Sync::Normal,
        seconds: 30.0,
        text_every: 2.0,
        pic_every: 10.0,
        n: 100,
        temp_store: "MEMORY".into(),
    };
    while let Some(flag) = it.next() {
        let val = it.next().ok_or(format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--backend" => a.backend = Backend::parse(&val)?,
            "--dir" => a.dir = PathBuf::from(val),
            "--sync" => a.sync = if val == "full" { Sync::Full } else { Sync::Normal },
            "--seconds" => a.seconds = val.parse()?,
            "--text-every" => a.text_every = val.parse()?,
            "--pic-every" => a.pic_every = val.parse()?,
            "--n" => a.n = val.parse()?,
            "--temp-store" => a.temp_store = val,
            _ => return Err(format!("unknown flag {flag}").into()),
        }
    }
    Ok(a)
}

fn passphrase() -> Zeroizing<Vec<u8>> {
    Zeroizing::new(std::env::var("P3_PASS").unwrap_or_else(|_| "p3 test passphrase".into()).into_bytes())
}

fn marker() -> Result<Zeroizing<String>> {
    Ok(Zeroizing::new(std::env::var("P3_MARKER").map_err(|_| "set P3_MARKER")?))
}

fn picture(marker: &str) -> Zeroizing<Vec<u8>> {
    let mut pic = Zeroizing::new(vec![0u8; 200 * 1024]);
    crypto::random(&mut pic);
    let tag = format!("PIC-{marker}");
    pic[..tag.len()].copy_from_slice(tag.as_bytes());
    pic
}

/// Fake meeting: text every `text_every` s, a 200 KB picture every `pic_every` s.
/// Prints one "ack" line per durable append.
fn meeting(a: &Args) -> Result<()> {
    let marker = marker()?;
    let mut vault = p3_vault::open(a.backend, &a.dir, &passphrase(), a.sync)?;
    let id = vault.create_meeting()?;
    let out = std::io::stdout();
    writeln!(out.lock(), "pid {} meeting {id}", std::process::id())?;
    let start = Instant::now();
    let (mut next_text, mut next_pic, mut n) = (0.0, 0.0, 0u64);
    while start.elapsed().as_secs_f64() <= a.seconds {
        let now = start.elapsed().as_secs_f64();
        if now >= next_text {
            let t_ms = (now * 1000.0) as u64;
            let text = Zeroizing::new(format!("[{t_ms}] Speaker {}: line {n} says {} and more words.", n % 3, &*marker));
            let t0 = Instant::now();
            vault.append(id, KIND_TEXT, t_ms, text.as_bytes())?;
            writeln!(out.lock(), "ack text {t_ms} {}us", t0.elapsed().as_micros())?;
            next_text += a.text_every;
            n += 1;
        }
        if now >= next_pic {
            let t_ms = (now * 1000.0) as u64;
            let pic = picture(&marker);
            let t0 = Instant::now();
            vault.append(id, KIND_PICTURE, t_ms, &pic)?;
            writeln!(out.lock(), "ack picture {t_ms} {}us", t0.elapsed().as_micros())?;
            next_pic += a.pic_every;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    writeln!(out.lock(), "done")?;
    print_spy();
    Ok(())
}

fn print_spy() {
    for (name, flags) in spy::take() {
        println!("sqlite-open {} {}{}", spy::describe(flags), name, if spy::is_temp(flags) { " TEMP" } else { "" });
    }
}

fn verify(a: &Args) -> Result<()> {
    let marker = marker().ok();
    let mut vault = p3_vault::open(a.backend, &a.dir, &passphrase(), a.sync)?;
    for id in vault.meetings()? {
        let recs = vault.read(id)?;
        let text = recs.iter().filter(|r| r.kind == KIND_TEXT).count();
        let pics = recs.iter().filter(|r| r.kind == KIND_PICTURE).count();
        let last = recs.iter().map(|r| r.t_ms).max().unwrap_or(0);
        let with_marker = marker.as_ref().map(|m| {
            recs.iter().filter(|r| r.data.windows(m.len()).any(|w| w == m.as_bytes())).count()
        });
        println!("meeting {id} text {text} pictures {pics} last_ms {last} records_with_marker {with_marker:?}");
    }
    println!("disk_bytes {}", vault.disk_bytes()?);
    Ok(())
}

fn find(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn files_contain(dir: &std::path::Path, needle: &[u8]) -> Result<usize> {
    let mut hits = 0;
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_file() && find(&std::fs::read(&path)?, needle) {
            hits += 1;
        }
    }
    Ok(hits)
}

/// Test 4: delete the first meeting, try to read it, check what stays on disk,
/// compact, check again.
fn delete_test(a: &Args) -> Result<()> {
    let pass = passphrase();
    let mut vault = p3_vault::open(a.backend, &a.dir, &pass, a.sync)?;
    // A second meeting that must survive the delete and the compaction.
    let keep = vault.create_meeting()?;
    vault.append(keep, KIND_TEXT, 0, b"kept meeting")?;
    let target = *vault.meetings()?.first().ok_or("no meeting")?;
    let sealed = vault.sealed_payloads(target)?;
    println!("target {target} records {} before_bytes {}", sealed.len(), vault.disk_bytes()?);
    let probe: Vec<u8> = sealed.last().ok_or("no records")?[..64].to_vec();
    println!("sealed_bytes_in_files_before {}", files_contain(&a.dir, &probe)?);
    vault.delete_meeting(target)?;
    drop(vault);
    // Reopen from disk with the vault key, as an attacker with the passphrase would.
    let mut vault = p3_vault::open(a.backend, &a.dir, &pass, a.sync)?;
    println!("listed_after_delete {}", vault.meetings()?.contains(&target));
    match vault.read(target) {
        Ok(r) => println!("read_after_delete OK {} records  <-- FAIL", r.len()),
        Err(e) => println!("read_after_delete refused: {e}"),
    }
    let left = vault.sealed_payloads(target)?;
    println!("sealed_records_left_in_vault {}", left.len());
    // Try the vault-key-derived keys on every captured ciphertext.
    let (k1, k2) = derive_for(a, &pass)?;
    let opened = sealed
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            let aad = crypto::record_aad(target, *i as u64);
            crypto::open(&k1, &aad, s).is_ok() || crypto::open(&k2, &aad, s).is_ok()
        })
        .count();
    println!("captured_ciphertexts_opened_with_vault_keys {opened} of {}", sealed.len());
    println!("sealed_bytes_in_files_after_delete {} bytes {}", files_contain(&a.dir, &probe)?, vault.disk_bytes()?);
    vault.compact()?;
    println!("sealed_bytes_in_files_after_compact {} bytes {}", files_contain(&a.dir, &probe)?, vault.disk_bytes()?);
    drop(vault);
    let mut vault = p3_vault::open(a.backend, &a.dir, &pass, a.sync)?;
    let kept = vault.read(keep)?;
    println!("kept_meeting_after_compact records {} ok {}", kept.len(), &kept[0].data[..] == b"kept meeting");
    print_spy();
    Ok(())
}

fn derive_for(a: &Args, pass: &[u8]) -> Result<(secure::SecretKey, secure::SecretKey)> {
    let salt: [u8; crypto::SALT_LEN] = match a.backend {
        Backend::A => std::fs::read(a.dir.join(sqlc::SALT_NAME))?.as_slice().try_into()?,
        Backend::B => std::fs::read(a.dir.join(p3_vault::container::FILE_NAME))?[24..40].try_into()?,
    };
    crypto::derive(pass, &salt)
}

fn harden_report(h: &secure::Hardening) {
    let key = secure::SecretKey::random();
    let (ok, failed) = secure::mlock_counts();
    let fmt = |v: u64| if v == libc::RLIM_INFINITY { "unlimited".to_string() } else { v.to_string() };
    println!("RLIMIT_CORE before cur={} max={}", fmt(h.core_before.0), fmt(h.core_before.1));
    println!("RLIMIT_CORE after  cur={} max={}", fmt(h.core_after.0), fmt(h.core_after.1));
    println!("RLIMIT_MEMLOCK cur={} max={}", fmt(h.memlock.0), fmt(h.memlock.1));
    println!("mlock ok={ok} failed={failed}");
    // Lock many keys to find where mlock stops (each key locks one page).
    let mut keys = Vec::new();
    for _ in 0..4096 {
        keys.push(secure::SecretKey::random());
    }
    let (ok2, failed2) = secure::mlock_counts();
    println!("mlock of 4096 more keys ok={} failed={}", ok2 - ok, failed2 - failed);
    let (m, t, p) = crypto::argon2_params();
    let t0 = Instant::now();
    let _ = crypto::derive(b"x", &[0u8; 16]);
    println!("argon2id m={m}KiB t={t} p={p} derive_ms={}", t0.elapsed().as_millis());
    drop(key);
}

/// Runs SQLite work that needs temporary storage and lists every file SQLite
/// opened for it.
fn tempcheck(a: &Args) -> Result<()> {
    spy::install();
    std::fs::create_dir_all(&a.dir)?;
    // A fresh random key each run, so start from an empty database.
    for name in ["tempcheck.db", "tempcheck.db-wal", "tempcheck.db-shm"] {
        let _ = std::fs::remove_file(a.dir.join(name));
    }
    let conn = rusqlite::Connection::open(a.dir.join("tempcheck.db"))?;
    let key = secure::SecretKey::random();
    sqlc::configure(&conn, &key, &a.temp_store, a.sync)?;
    conn.execute_batch(
        "PRAGMA cache_size = -256;
         CREATE TABLE IF NOT EXISTS t(id INTEGER PRIMARY KEY, v TEXT);
         DELETE FROM t;",
    )?;
    let marker = marker()?;
    let tx = conn.unchecked_transaction()?;
    {
        let mut ins = conn.prepare("INSERT INTO t(v) VALUES (?1)")?;
        for i in 0..60_000 {
            ins.execute([format!("{i} {} {}", &*marker, "x".repeat(40))])?;
        }
    }
    tx.commit()?;
    let steps = [
        ("sort", "SELECT count(*) FROM (SELECT v FROM t ORDER BY v DESC)"),
        ("distinct", "SELECT count(*) FROM (SELECT DISTINCT substr(v, 3) FROM t)"),
        ("temp table", "CREATE TEMP TABLE tt AS SELECT * FROM t; SELECT count(*) FROM tt"),
        ("index", "CREATE INDEX IF NOT EXISTS t_v ON t(v); SELECT 1"),
        ("statement journal", "UPDATE t SET v = v || 'y' WHERE id > 10; SELECT 1"),
        ("vacuum", "VACUUM; SELECT 1"),
    ];
    for (name, sql) in steps {
        let (pre, last) = sql.rsplit_once(';').map(|(p, l)| (p, l)).unwrap_or(("", sql));
        if !pre.is_empty() {
            conn.execute_batch(pre)?;
        }
        let _: i64 = conn.query_row(last, [], |r| r.get(0))?;
        let opens = spy::take();
        let temp: Vec<_> = opens.iter().filter(|(_, f)| spy::is_temp(*f)).collect();
        println!("step {name}: sqlite_opens {} temp_files {}", opens.len(), temp.len());
        for (n, f) in &opens {
            println!("    {} {}{}", spy::describe(*f), n, if spy::is_temp(*f) { " TEMP" } else { "" });
        }
    }
    Ok(())
}

/// Write cost per append and file size overhead.
fn bench(a: &Args) -> Result<()> {
    let mut vault = p3_vault::open(a.backend, &a.dir, &passphrase(), a.sync)?;
    let id = vault.create_meeting()?;
    let base = vault.disk_bytes()?;
    let text = b"[12345] Speaker 1: a typical line of transcript, about a hundred bytes long, give or take a few.";
    let mut payload = 0u64;
    let mut times = Vec::new();
    for i in 0..a.n {
        let t0 = Instant::now();
        vault.append(id, KIND_TEXT, i as u64, text)?;
        times.push(t0.elapsed().as_micros() as u64);
        payload += text.len() as u64;
    }
    times.sort();
    let text_bytes = vault.disk_bytes()? - base;
    println!("text n={} p50_us={} p95_us={} disk_per_record={} payload={}", a.n, times[a.n / 2], times[a.n * 95 / 100], text_bytes / a.n as u64, text.len());
    let pic = picture("bench");
    let mut times = Vec::new();
    let before = vault.disk_bytes()?;
    let np = (a.n / 4).max(4);
    for i in 0..np {
        let t0 = Instant::now();
        vault.append(id, KIND_PICTURE, i as u64, &pic)?;
        times.push(t0.elapsed().as_micros() as u64);
        payload += pic.len() as u64;
    }
    times.sort();
    let pic_bytes = vault.disk_bytes()? - before;
    println!("picture n={np} p50_us={} p95_us={} disk_per_record={} payload={}", times[np / 2], times[np * 95 / 100], pic_bytes / np as u64, pic.len());
    let total = vault.disk_bytes()?;
    println!("total disk={total} payload={payload} overhead={:.1}%", (total as f64 / payload as f64 - 1.0) * 100.0);
    // SQLite's WAL grows until a checkpoint; compaction shows the settled size.
    vault.compact()?;
    let settled = vault.disk_bytes()?;
    println!("after compact disk={settled} overhead={:.1}%", (settled as f64 / payload as f64 - 1.0) * 100.0);
    Ok(())
}

fn main() -> Result<()> {
    let h = secure::harden();
    let a = parse()?;
    match a.cmd.as_str() {
        "meeting" => meeting(&a),
        "verify" => verify(&a),
        "delete-test" => delete_test(&a),
        "harden" => {
            harden_report(&h);
            Ok(())
        }
        "tempcheck" => tempcheck(&a),
        "bench" => bench(&a),
        other => Err(format!("unknown command {other}").into()),
    }
}
