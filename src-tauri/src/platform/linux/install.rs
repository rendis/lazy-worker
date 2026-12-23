//! The Linux adapter of `Install`: the package of a new version goes in through the administrator's side of this program.
//!
//! The updater of Tauri asks for a password for each version, so a device could never update itself, and when the person
//! closes that question it asks again in a window of its own. Here the installed program, as root, checks for itself that
//! the package carries the signature of our releases and that it is newer than the one in place. That needs no password
//! (`com.rendis.lazyworker.update`), as the updates that the system installs by itself. An older version does.

use super::administrator::{self, Task};
use crate::platform::{Code, Install, NewVersion};
use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use std::{
    fs,
    io::{BufRead, Read},
    os::unix::fs::DirBuilderExt,
    path::Path,
    process::{Command, Stdio},
    sync::Arc,
};

/// The key of our releases, from the configuration this program was built with (`build.rs`).
const KEY: &str = env!("LAZY_WORKER_UPDATER_KEY");
const FAILED: Code = "updateFailed";
/// Only root writes there, so nothing can change the package between the check and the installation.
const FOLDER: &str = "/var/cache/lazy-worker";
const SIGNATURE_MOST: u64 = 4096;
/// A package holds about 160 MB.
const PACKAGE_MOST: u64 = 1024 * 1024 * 1024;

pub fn adapter() -> Arc<dyn Install> {
    Arc::new(Deb)
}

struct Deb;

impl Install for Deb {
    fn install(&self, new: NewVersion) -> Option<Result<(), Code>> {
        let task = if new.back { Task::UpdateBack } else { Task::Update };
        Some(administrator::run_with(task, &[new.signature.trim().as_bytes(), b"\n", new.package], |_| FAILED))
    }
}

/// The version that `package` is signed for, when the signature is one of ours. The signature covers the version too.
fn signed_version(package: &[u8], signature: &str, key: &str) -> Option<Version> {
    let text = |encoded: &str| String::from_utf8(base64::engine::general_purpose::STANDARD.decode(encoded.trim()).ok()?).ok();
    let signature = Signature::decode(&text(signature)?).ok()?;
    PublicKey::decode(&text(key)?).ok()?.verify(package, &signature, false).ok()?;
    signature.trusted_comment().split('\t').find_map(|field| field.strip_prefix("version:"))?.parse().ok()
}

/// Whether the version may replace the one in place. Without a password only a newer one may, so nobody can bring back
/// one with a known fault.
fn may_replace(new: &Version, current: &Version, back: bool) -> bool {
    new > current || (back && new != current)
}

/// The task as root: the signature is the first line of the standard input, and the package the rest.
pub fn administer(back: bool) -> i32 {
    match receive(&mut std::io::stdin().lock(), back) {
        Some(package) => i32::from(!put(&package)),
        None => 1,
    }
}

fn receive(input: &mut impl BufRead, back: bool) -> Option<Vec<u8>> {
    let mut signature = String::new();
    input.by_ref().take(SIGNATURE_MOST).read_line(&mut signature).ok()?;
    let mut package = Vec::new();
    input.take(PACKAGE_MOST).read_to_end(&mut package).ok()?;
    let version = signed_version(&package, &signature, KEY)?;
    may_replace(&version, &env!("CARGO_PKG_VERSION").parse().ok()?, back).then_some(package)
}

fn put(package: &[u8]) -> bool {
    let folder = Path::new(FOLDER);
    let _ = fs::remove_dir_all(folder);
    let file = folder.join("lazy-worker.deb");
    let written = fs::DirBuilder::new().mode(0o700).create(folder).and_then(|()| fs::write(&file, package)).is_ok();
    // The lists of packages are read again only when the version needs one that they do not know.
    let done = written && (apt(&install_arguments(&file)) || (apt(&["update".into()]) && apt(&install_arguments(&file))));
    let _ = fs::remove_dir_all(folder);
    done
}

/// Debian orders some versions differently (`1.0.0` before `1.0.0-beta.2`), so it takes any: `may_replace` has decided.
fn install_arguments(file: &Path) -> Vec<String> {
    ["install", "-y", "--allow-downgrades", "-o", "DPkg::Lock::Timeout=120", "-o", "Dpkg::Options::=--force-confold"]
        .into_iter()
        .map(str::to_owned)
        .chain([file.display().to_string()])
        .collect()
}

fn apt(arguments: &[String]) -> bool {
    Command::new("/usr/bin/apt-get")
        .args(arguments)
        .env_clear()
        .envs([("PATH", "/usr/sbin:/usr/bin:/sbin:/bin"), ("LC_ALL", "C.UTF-8"), ("DEBIAN_FRONTEND", "noninteractive"), ("NEEDRESTART_SUSPEND", "1")])
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key made for this test, and its signature of `a package` for the version 1.2.3-beta.4.
    const TEST_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY5QzY0OUY5NDY0M0Y0RDkKUldUWjlFTkcrVW5HYVRrVjhmVlA1cCtCd20wdUtKTWFQS003MGdvbUxGY0ZBREpkZUVPenpId1YK";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUWjlFTkcrVW5HYWFBS3JQVTk5TklJYjMvUkFtZWMwVHhaS0ppM3VyN1R6ME1qcGYrNVFVVkQ3SEdnZkh0Z0lselFkcVRYVVZVNTZzbDR2NlVrLzl4V3FoZSs3RkVOcFFVPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4MDMzMDMxCWZpbGU6YS5kZWIJdmVyc2lvbjoxLjIuMy1iZXRhLjQKeENiRUtTN0ZyQXA1cWIzNFRsNVBITFJkQXZCUzBaNjhJVTVISlc5aU9TN1FtTzhHclVkQUF3WEdYYjNYdGErMEtpbE5oZDFRd2N4MFdybFVLRE82QlE9PQo=";

    #[test]
    fn only_a_package_as_our_key_signed_it_has_a_version() {
        assert_eq!(signed_version(b"a package", SIGNATURE, TEST_KEY), Some(Version::parse("1.2.3-beta.4").unwrap()));
        assert_eq!(signed_version(b"another one", SIGNATURE, TEST_KEY), None);
        assert_eq!(signed_version(b"a package", SIGNATURE, KEY), None, "another key signed it");
        assert_eq!(signed_version(b"a package", "", TEST_KEY), None);
    }

    #[test]
    fn what_is_not_signed_never_reaches_the_installer() {
        assert_eq!(receive(&mut [SIGNATURE.as_bytes(), b"\na package"].concat().as_slice(), true), None);
        assert_eq!(receive(&mut b"a package".as_slice(), true), None);
        assert_eq!(receive(&mut b"".as_slice(), true), None);
    }

    #[test]
    fn an_older_version_needs_the_task_that_asks_for_a_password() {
        let version = |text: &str| Version::parse(text).unwrap();
        for (new, current, update, back) in [
            ("1.0.0-beta.66", "1.0.0-beta.65", true, true),
            ("1.0.0", "1.0.0-beta.65", true, true),
            ("1.0.0", "1.1.0-beta.1", false, true),
            ("1.0.0", "1.0.0", false, false),
        ] {
            assert_eq!(may_replace(&version(new), &version(current), false), update, "{new} over {current}");
            assert_eq!(may_replace(&version(new), &version(current), true), back, "back to {new} from {current}");
        }
    }
}
