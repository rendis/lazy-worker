//! The check of whether the network of a paired device inspects encrypted traffic.
//!
//! Some networks put a proxy in the middle of every TLS connection (Netskope, Zscaler, and others).
//! That proxy signs each site with a certificate authority of its own, which the devices of that
//! network trust and this Mac does not. Through the Pass-through of such a device, an app on this
//! Mac then rejects every site, and what leaves there is readable by that network.
//!
//! The check opens a tunnel to a few hosts through the Pass-through of the device, on the same
//! stream path that a launch uses (`remote::stream`), and completes the TLS handshake only. It sends
//! no request, so no cookie, token, or other data of the user ever goes out. The certificate that
//! came back is checked against the trust store of this Mac, through the platform verifier, as an
//! app on this Mac checks it. The check only detects and explains: it never trusts the other
//! certificate authority, and it never goes around the controls of the network.

use super::pass_through::device_answer;
use super::relay::{DeviceStreams, StreamTarget};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::CryptoProvider,
    pki_types::{CertificateDer, ServerName, UnixTime},
    ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme,
};
use serde::Serialize;
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// The hosts that the check reaches: the services that the built-in tools need.
pub const HOSTS: [&str; 2] = ["api.anthropic.com", "chatgpt.com"];
/// How long one host may take, from the stream to the end of the handshake.
pub const HOST_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_LINE: usize = 256;
const MAX_HEAD: usize = 4096;
/// The longest issuer name that the check keeps. The name comes from the network of another device.
const MAX_NAME: usize = 120;

/// Who signed the certificate that a host presented, as text only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issuer {
    pub common_name: Option<String>,
    pub organization: Option<String>,
}

/// What one host answered through the Pass-through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum TlsState {
    /// This Mac trusts the certificate.
    Verified { issuer: Issuer },
    /// This Mac does not trust the certificate. The network of the device most likely inspects it.
    UntrustedIssuer { issuer: Issuer },
    /// The handshake did not finish, with the code of why.
    Unreachable { code: &'static str },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HostCheck {
    pub host: &'static str,
    #[serde(flatten)]
    pub state: TlsState,
}

/// The check of one device: each host, and when it ran, in seconds since 1970.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassThroughCheck {
    pub hosts: Vec<HostCheck>,
    pub checked_at: u64,
}

/// The verifier of the system trust store of this Mac, through the platform's own certificate check.
pub fn system_verifier(provider: Arc<CryptoProvider>) -> Result<Arc<dyn ServerCertVerifier>, &'static str> {
    rustls_platform_verifier::Verifier::new(provider)
        .map(|verifier| Arc::new(verifier) as Arc<dyn ServerCertVerifier>)
        .map_err(|_| "tlsCheckUnavailable")
}

/// Checks every host of `HOSTS` at once, through the Pass-through of `device`.
pub fn check(
    device: &str,
    streams: Arc<dyn DeviceStreams>,
    provider: Arc<CryptoProvider>,
    verifier: Arc<dyn ServerCertVerifier>,
    timeout: Duration,
) -> PassThroughCheck {
    let (sender, results) = mpsc::channel();
    for (index, host) in HOSTS.into_iter().enumerate() {
        let (sender, device, streams, provider, verifier) =
            (sender.clone(), device.to_owned(), streams.clone(), provider.clone(), verifier.clone());
        thread::spawn(move || {
            let state = check_host(&device, streams.as_ref(), host, provider, verifier, timeout);
            let _ = sender.send((index, state));
        });
    }
    drop(sender);
    let mut states: Vec<Option<TlsState>> = vec![None; HOSTS.len()];
    // The platform check may take its own time after the stream is cut, so the whole check has a bound too.
    let deadline = Instant::now() + timeout + Duration::from_secs(2);
    while states.iter().any(Option::is_none) {
        let Ok((index, state)) = results.recv_timeout(deadline.saturating_duration_since(Instant::now())) else {
            break;
        };
        states[index] = Some(state);
    }
    PassThroughCheck {
        hosts: HOSTS
            .into_iter()
            .zip(states)
            .map(|(host, state)| HostCheck { host, state: state.unwrap_or(TlsState::Unreachable { code: "tlsCheckTimeout" }) })
            .collect(),
        checked_at: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs()),
    }
}

/// One stream to the device as one byte stream for rustls.
struct Duplex {
    reader: Box<dyn Read + Send>,
    writer: Box<dyn Write + Send>,
}

impl Read for Duplex {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buffer)
    }
}

impl Write for Duplex {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.writer.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.writer.flush()
    }
}

/// Reads one byte at a time up to `end`, so nothing of the TLS stream after it is taken.
fn read_until(reader: &mut impl Read, end: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut byte = [0; 1];
    while !out.ends_with(end) {
        if out.len() >= limit || reader.read(&mut byte).ok()? == 0 {
            return None;
        }
        out.push(byte[0]);
    }
    Some(out)
}

/// The answer of the Pass-through to the tunnel: open, refused there, or not reached there.
fn tunnel_open(head: &[u8]) -> Result<(), &'static str> {
    let mut parts = head.split(|byte| *byte == b' ');
    match (parts.next(), parts.next()) {
        (Some(version), Some(b"200")) if version.starts_with(b"HTTP/1.") => Ok(()),
        (Some(version), Some(b"403")) if version.starts_with(b"HTTP/1.") => Err("passThroughBlocked"),
        _ => Err("hostUnreachable"),
    }
}

/// What the real verifier said, with the certificate it said it about.
type Outcome = Option<(Vec<u8>, bool)>;

/// Passes every decision to the verifier of this Mac, and keeps the end certificate with its outcome,
/// so the check can name who signed it. It never turns a refusal into a pass.
#[derive(Debug)]
struct Recording {
    inner: Arc<dyn ServerCertVerifier>,
    seen: Mutex<Outcome>,
}

impl ServerCertVerifier for Recording {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let result = self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now);
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some((end_entity.as_ref().to_vec(), result.is_ok()));
        }
        result
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// Opens a tunnel to `host:443` through the Pass-through of `device` and completes the handshake only.
pub fn check_host(
    device: &str,
    streams: &dyn DeviceStreams,
    host: &'static str,
    provider: Arc<CryptoProvider>,
    verifier: Arc<dyn ServerCertVerifier>,
    timeout: Duration,
) -> TlsState {
    let unreachable = |code| TlsState::Unreachable { code };
    let stream = match streams.open(device, StreamTarget::PassThrough) {
        Ok(stream) => stream,
        Err(code) => return unreachable(code),
    };
    let end = stream.end.clone();
    // A device or a host that never answers is cut at the bound, so the check never holds.
    let timed_out = Arc::new(AtomicBool::new(false));
    let (finished, waiting) = mpsc::channel::<()>();
    {
        let (end, timed_out) = (end.clone(), timed_out.clone());
        thread::spawn(move || {
            if waiting.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
                timed_out.store(true, Ordering::SeqCst);
                end.close();
            }
        });
    }
    let state = handshake(Duplex { reader: stream.reader, writer: stream.writer }, host, provider, verifier);
    let _ = finished.send(());
    let state = match state {
        Err(_) if timed_out.load(Ordering::SeqCst) => unreachable("tlsCheckTimeout"),
        // A stream that said nothing ended in ssh, which tells why.
        Err(None) => unreachable(end.reason()),
        Err(Some(code)) => unreachable(code),
        Ok(state) => state,
    };
    end.close();
    state
}

/// The tunnel and the handshake. `Err(None)` when the stream ended without a word.
fn handshake(
    mut io: Duplex,
    host: &'static str,
    provider: Arc<CryptoProvider>,
    verifier: Arc<dyn ServerCertVerifier>,
) -> Result<TlsState, Option<&'static str>> {
    // The head carries the host and nothing else: no cookie, no token, no user agent.
    let sent = write!(io, "CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n").and_then(|()| io.flush());
    if sent.is_err() {
        return Err(None);
    }
    let line = read_until(&mut io, b"\n", MAX_LINE).ok_or(None)?;
    device_answer(&line).map_err(|(_, _, code)| code)?;
    let head = read_until(&mut io, b"\r\n\r\n", MAX_HEAD).ok_or(None)?;
    tunnel_open(&head).map_err(Some)?;

    let recording = Arc::new(Recording { inner: verifier, seen: Mutex::default() });
    let mut config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| Some("tlsCheckUnavailable"))?
        // The recording verifier passes every decision to the verifier of this Mac.
        .dangerous()
        .with_custom_certificate_verifier(recording.clone())
        .with_no_client_auth();
    config.resumption = rustls::client::Resumption::disabled();
    let name = ServerName::try_from(host).map_err(|_| Some("tlsCheckUnavailable"))?;
    let mut connection = ClientConnection::new(Arc::new(config), name).map_err(|_| Some("tlsCheckUnavailable"))?;
    let mut finished = Ok(());
    while connection.is_handshaking() {
        match connection.complete_io(&mut io) {
            Ok((0, 0)) => {
                finished = Err(());
                break;
            }
            Ok(_) => {}
            Err(_) => {
                finished = Err(());
                break;
            }
        }
    }
    let seen = recording.seen.lock().ok().and_then(|mut seen| seen.take());
    match (finished, seen) {
        (_, Some((leaf, false))) => Ok(TlsState::UntrustedIssuer { issuer: issuer(&leaf) }),
        (Ok(()), Some((leaf, true))) => {
            // A polite end. Nothing else is sent: the handshake is all the check needs.
            connection.send_close_notify();
            while connection.wants_write() && connection.write_tls(&mut io).is_ok_and(|written| written > 0) {}
            let _ = io.flush();
            Ok(TlsState::Verified { issuer: issuer(&leaf) })
        }
        _ => Err(Some("tlsFailed")),
    }
}

/// One DER element: its tag, its content, and what follows it. `None` for anything malformed.
fn element(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let count = usize::from(first & 0x7f);
        if count == 0 || count > 4 || rest.len() < count {
            return None;
        }
        let (bytes, rest) = rest.split_at(count);
        (bytes.iter().fold(0usize, |length, byte| (length << 8) | usize::from(*byte)), rest)
    };
    (rest.len() >= length).then(|| (tag, &rest[..length], &rest[length..]))
}

/// The common name and the organization of the issuer of a certificate, as text only.
pub fn issuer(certificate: &[u8]) -> Issuer {
    issuer_of(certificate).unwrap_or_default()
}

fn issuer_of(certificate: &[u8]) -> Option<Issuer> {
    const COMMON_NAME: [u8; 3] = [0x55, 0x04, 0x03];
    const ORGANIZATION: [u8; 3] = [0x55, 0x04, 0x0a];
    let (0x30, certificate, _) = element(certificate)? else { return None };
    let (0x30, mut tbs, _) = element(certificate)? else { return None };
    // An explicit version comes first, then the serial number and the signature algorithm.
    if tbs.first() == Some(&0xa0) {
        tbs = element(tbs)?.2;
    }
    let (_, _, rest) = element(tbs)?;
    let (_, _, rest) = element(rest)?;
    let (0x30, mut names, _) = element(rest)? else { return None };
    let mut found = Issuer::default();
    while !names.is_empty() {
        let (tag, mut set, rest) = element(names)?;
        names = rest;
        if tag != 0x31 {
            continue;
        }
        while !set.is_empty() {
            let (_, pair, rest) = element(set)?;
            set = rest;
            let (0x06, oid, value) = element(pair)? else { continue };
            let (kind, text, _) = element(value)?;
            let slot = match oid {
                id if id == COMMON_NAME => &mut found.common_name,
                id if id == ORGANIZATION => &mut found.organization,
                _ => continue,
            };
            if slot.is_none() {
                *slot = clean(&decode(kind, text));
            }
        }
    }
    Some(found)
}

/// A directory string as text. A BMP string is UTF-16. The others are read as UTF-8.
fn decode(kind: u8, text: &[u8]) -> String {
    if kind == 0x1e {
        let units: Vec<u16> = text.as_chunks::<2>().0.iter().copied().map(u16::from_be_bytes).collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(text).into_owned()
}

fn clean(text: &str) -> Option<String> {
    let text: String = text.chars().filter(|c| !c.is_control()).take(MAX_NAME).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The checks of this session, by device. One check of a device runs at a time.
type Cached = Arc<Mutex<Option<(Instant, PassThroughCheck)>>>;

#[derive(Default)]
pub struct Checks {
    devices: Mutex<HashMap<String, Cached>>,
}

impl Checks {
    /// The kept check of `device`, or a new one when there is none or `again` asks for it. A caller
    /// that waited for a check that started after it asked takes that one.
    pub fn get(&self, device: &str, again: bool, run: impl FnOnce() -> PassThroughCheck) -> Result<PassThroughCheck, &'static str> {
        let asked = Instant::now();
        let slot = self.devices.lock().map_err(crate::journal::because("workerUnavailable"))?.entry(device.to_owned()).or_default().clone();
        let mut kept = slot.lock().map_err(crate::journal::because("workerUnavailable"))?;
        if let Some((at, check)) = kept.as_ref() {
            if !again || *at >= asked {
                return Ok(check.clone());
            }
        }
        let check = run();
        *kept = Some((Instant::now(), check.clone()));
        Ok(check)
    }
}

// The certificates come from the `openssl` of the system, which Windows does not have.
#[cfg(all(test, unix))]
mod tests {
    //! The certificates are made for each test run with the system `openssl`, so no private key is
    //! kept in the repository: a root `O=Lazy Worker Test, CN=Lazy Worker Test Root` that signs the
    //! trusted leaf, and a root `O=Inspector Test, CN=ca.inspector.test` that signs the inspector leaf.
    //! Both leaves name `api.anthropic.com` and `chatgpt.com` and use P-256. The tests trust the first
    //! root through a verifier of their own, never through the trust store of this Mac.
    use super::*;
    use crate::providers::relay::{DeviceStream, StreamEnd};
    use rustls::{
        client::WebPkiServerVerifier,
        pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
        RootCertStore, ServerConfig, ServerConnection,
    };
    use crate::platform::LocalStream;

    /// The certificates and leaf keys of the tests, in DER.
    struct Fixtures {
        trusted_root: &'static [u8],
        trusted_leaf: &'static [u8],
        trusted_key: &'static [u8],
        inspector_leaf: &'static [u8],
        inspector_key: &'static [u8],
    }

    /// An `openssl` configuration whose subject is `subject` (`key = value` lines), with the extensions
    /// of a root (`ca`) and of a leaf for both hosts (`leaf`).
    fn openssl_config(subject: &str) -> String {
        format!(
            "[req]\ndistinguished_name = dn\nprompt = no\n[dn]\n{subject}\n\
             [ca]\nbasicConstraints = critical,CA:TRUE\nkeyUsage = critical,keyCertSign,cRLSign\nsubjectKeyIdentifier = hash\n\
             [leaf]\nbasicConstraints = critical,CA:FALSE\nkeyUsage = critical,digitalSignature\nextendedKeyUsage = serverAuth\n\
             subjectAltName = DNS:api.anthropic.com,DNS:chatgpt.com\nsubjectKeyIdentifier = hash\nauthorityKeyIdentifier = keyid\n"
        )
    }

    /// Makes a root and a leaf that it signs, and answers the root, the leaf, and the leaf key.
    fn issue(dir: &std::path::Path, name: &str, organization: &str, common_name: &str) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let run = |args: &[&str]| {
            let done = crate::spawn::command("/usr/bin/openssl").args(args).current_dir(dir).output().unwrap();
            assert!(done.status.success(), "openssl {args:?}: {}", String::from_utf8_lossy(&done.stderr));
        };
        let file = |suffix: &str| format!("{name}-{suffix}");
        std::fs::write(dir.join(file("root.cnf")), openssl_config(&format!("O = {organization}\nCN = {common_name}"))).unwrap();
        std::fs::write(dir.join(file("leaf.cnf")), openssl_config("CN = api.anthropic.com")).unwrap();
        run(&["ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", &file("root.key")]);
        run(&["req", "-x509", "-new", "-config", &file("root.cnf"), "-extensions", "ca", "-key", &file("root.key"), "-sha256", "-days", "3650", "-out", &file("root.pem")]);
        // RSA, because the LibreSSL of macOS writes about one P-256 key in a hundred with a private
        // value of 31 bytes, which ring refuses.
        run(&["genrsa", "-out", &file("leaf.key"), "2048"]);
        run(&["req", "-new", "-config", &file("leaf.cnf"), "-key", &file("leaf.key"), "-out", &file("leaf.csr")]);
        run(&[
            "x509", "-req", "-in", &file("leaf.csr"), "-CA", &file("root.pem"), "-CAkey", &file("root.key"), "-CAcreateserial",
            "-days", "3650", "-sha256", "-extfile", &file("leaf.cnf"), "-extensions", "leaf", "-out", &file("leaf.pem"),
        ]);
        run(&["x509", "-in", &file("root.pem"), "-outform", "DER", "-out", &file("root.der")]);
        run(&["x509", "-in", &file("leaf.pem"), "-outform", "DER", "-out", &file("leaf.der")]);
        run(&["pkcs8", "-topk8", "-nocrypt", "-in", &file("leaf.key"), "-outform", "DER", "-out", &file("leaf.key.der")]);
        let read = |suffix: &str| std::fs::read(dir.join(file(suffix))).unwrap();
        (read("root.der"), read("leaf.der"), read("leaf.key.der"))
    }

    fn fixtures() -> &'static Fixtures {
        static MADE: std::sync::OnceLock<Fixtures> = std::sync::OnceLock::new();
        MADE.get_or_init(|| {
            let dir = crate::test_support::temp_root().join(format!("lw-tls-fixtures-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let leak = |bytes: Vec<u8>| -> &'static [u8] { Box::leak(bytes.into_boxed_slice()) };
            let (trusted_root, trusted_leaf, trusted_key) = issue(&dir, "trusted", "Lazy Worker Test", "Lazy Worker Test Root");
            let (_, inspector_leaf, inspector_key) = issue(&dir, "inspector", "Inspector Test", "ca.inspector.test");
            let _ = std::fs::remove_dir_all(&dir);
            Fixtures {
                trusted_root: leak(trusted_root),
                trusted_leaf: leak(trusted_leaf),
                trusted_key: leak(trusted_key),
                inspector_leaf: leak(inspector_leaf),
                inspector_key: leak(inspector_key),
            }
        })
    }

    fn provider() -> Arc<CryptoProvider> {
        Arc::new(rustls::crypto::ring::default_provider())
    }

    /// The test trust anchor: a verifier that trusts the test root alone.
    fn test_verifier() -> Arc<dyn ServerCertVerifier> {
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(fixtures().trusted_root.to_vec())).unwrap();
        WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider()).build().unwrap()
    }

    struct SocketEnd(LocalStream);

    impl StreamEnd for SocketEnd {
        fn close(&self) {
            let _ = self.0.shutdown(std::net::Shutdown::Both);
        }
    }

    /// What the fake device does with a stream.
    #[derive(Clone, Copy)]
    enum Upstream {
        /// Opens the tunnel and presents this certificate and key.
        Tls(&'static [u8], &'static [u8]),
        /// Answers this status line, then nothing.
        Answer(&'static [u8]),
        /// Says nothing at all.
        Silent,
    }

    /// A device whose Pass-through reaches a local fake upstream. It keeps the heads it received and
    /// the plain bytes that reached the upstream after the handshake.
    struct Device {
        upstream: Upstream,
        heads: Arc<Mutex<Vec<String>>>,
        plain: Arc<Mutex<Vec<u8>>>,
    }

    impl DeviceStreams for Device {
        fn open(&self, _device: &str, target: StreamTarget) -> Result<DeviceStream, &'static str> {
            assert_eq!(target, StreamTarget::PassThrough);
            let (ours, mut theirs) = LocalStream::pair().unwrap();
            let (upstream, heads, plain) = (self.upstream, self.heads.clone(), self.plain.clone());
            thread::spawn(move || {
                let head = read_until(&mut theirs, b"\r\n\r\n", MAX_HEAD).unwrap_or_default();
                heads.lock().unwrap().push(String::from_utf8_lossy(&head).into_owned());
                match upstream {
                    Upstream::Silent => thread::sleep(Duration::from_secs(5)),
                    Upstream::Answer(answer) => {
                        let _ = theirs.write_all(answer);
                        thread::sleep(Duration::from_secs(1));
                    }
                    Upstream::Tls(certificate, key) => {
                        theirs.write_all(b"{\"ok\":\"stream\"}\nHTTP/1.1 200 Connection Established\r\n\r\n").unwrap();
                        let config = ServerConfig::builder_with_provider(provider())
                            .with_safe_default_protocol_versions()
                            .unwrap()
                            .with_no_client_auth()
                            .with_single_cert(
                                vec![CertificateDer::from(certificate.to_vec())],
                                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
                            )
                            .unwrap();
                        let mut server = ServerConnection::new(Arc::new(config)).unwrap();
                        let mut tls = rustls::Stream::new(&mut server, &mut theirs);
                        let mut received = Vec::new();
                        let _ = tls.read_to_end(&mut received);
                        plain.lock().unwrap().extend(received);
                    }
                }
            });
            Ok(DeviceStream {
                reader: Box::new(ours.try_clone().unwrap()),
                writer: Box::new(ours.try_clone().unwrap()),
                end: Arc::new(SocketEnd(ours)),
            })
        }
    }

    type Heads = Arc<Mutex<Vec<String>>>;
    type Plain = Arc<Mutex<Vec<u8>>>;

    fn device(upstream: Upstream) -> (Arc<Device>, Heads, Plain) {
        let (heads, plain) = (Arc::default(), Arc::default());
        (Arc::new(Device { upstream, heads: Arc::clone(&heads), plain: Arc::clone(&plain) }), heads, plain)
    }

    fn one(upstream: Upstream, timeout: Duration) -> TlsState {
        let (device, _, _) = device(upstream);
        check_host("studio", device.as_ref(), "api.anthropic.com", provider(), test_verifier(), timeout)
    }

    #[test]
    fn a_trusted_certificate_is_verified_and_nothing_but_the_handshake_goes_out() {
        let (device, heads, plain) = device(Upstream::Tls(fixtures().trusted_leaf, fixtures().trusted_key));
        let check = check("studio", device, provider(), test_verifier(), Duration::from_secs(5));
        let issuer = Issuer { common_name: Some("Lazy Worker Test Root".into()), organization: Some("Lazy Worker Test".into()) };
        assert_eq!(check.hosts, vec![
            HostCheck { host: "api.anthropic.com", state: TlsState::Verified { issuer: issuer.clone() } },
            HostCheck { host: "chatgpt.com", state: TlsState::Verified { issuer } },
        ]);
        assert!(check.checked_at > 0);
        // Each tunnel names its host and nothing else, and no request follows the handshake.
        thread::sleep(Duration::from_millis(200));
        let mut heads = heads.lock().unwrap().clone();
        heads.sort();
        assert_eq!(heads, [
            "CONNECT api.anthropic.com:443 HTTP/1.1\r\nHost: api.anthropic.com:443\r\n\r\n",
            "CONNECT chatgpt.com:443 HTTP/1.1\r\nHost: chatgpt.com:443\r\n\r\n",
        ]);
        assert!(plain.lock().unwrap().is_empty());
    }

    #[test]
    fn a_certificate_of_an_inspecting_network_names_its_issuer() {
        assert_eq!(
            one(Upstream::Tls(fixtures().inspector_leaf, fixtures().inspector_key), Duration::from_secs(5)),
            TlsState::UntrustedIssuer {
                issuer: Issuer { common_name: Some("ca.inspector.test".into()), organization: Some("Inspector Test".into()) }
            }
        );
    }

    #[test]
    fn the_trust_store_of_this_mac_rejects_an_unknown_root() {
        let (device, _, _) = device(Upstream::Tls(fixtures().inspector_leaf, fixtures().inspector_key));
        let verifier = system_verifier(provider()).unwrap();
        let state = check_host("studio", device.as_ref(), "api.anthropic.com", provider(), verifier, Duration::from_secs(8));
        assert!(matches!(state, TlsState::UntrustedIssuer { .. }), "{state:?}");
    }

    #[test]
    fn a_refusal_or_silence_is_unreachable_with_its_code() {
        for (answer, code) in [
            (&b"{\"error\":\"passThroughOff\"}\n"[..], "passThroughOff"),
            (b"{\"error\":\"notPermitted\"}\n", "notPermitted"),
            (b"{\"ok\":\"stream\"}\nHTTP/1.1 403 Forbidden\r\n\r\n", "passThroughBlocked"),
            (b"{\"ok\":\"stream\"}\nHTTP/1.1 502 Bad Gateway\r\n\r\n", "hostUnreachable"),
        ] {
            assert_eq!(one(Upstream::Answer(answer), Duration::from_secs(5)), TlsState::Unreachable { code }, "{answer:?}");
        }
        let started = Instant::now();
        assert_eq!(one(Upstream::Silent, Duration::from_millis(300)), TlsState::Unreachable { code: "tlsCheckTimeout" });
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn the_issuer_reader_takes_any_bytes() {
        assert_eq!(issuer(&[]), Issuer::default());
        assert_eq!(issuer(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]), Issuer::default());
        for cut in 0..fixtures().inspector_leaf.len() {
            let _ = issuer(&fixtures().inspector_leaf[..cut]);
        }
        assert_eq!(clean("  a\u{7}b\n "), Some("ab".into()));
        assert_eq!(clean(&"x".repeat(500)).map(|text| text.len()), Some(MAX_NAME));
        assert_eq!(clean(" \n"), None);
    }

    #[test]
    fn a_check_is_kept_for_the_session_until_asked_again() {
        let checks = Checks::default();
        let made = |at| PassThroughCheck { hosts: Vec::new(), checked_at: at };
        assert_eq!(checks.get("studio", false, || made(1)).unwrap().checked_at, 1);
        assert_eq!(checks.get("studio", false, || made(2)).unwrap().checked_at, 1);
        assert_eq!(checks.get("studio", true, || made(3)).unwrap().checked_at, 3);
        assert_eq!(checks.get("lab", false, || made(4)).unwrap().checked_at, 4);
    }
}
