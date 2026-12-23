//! The SSH server of this device, which other devices log in to.

use super::Code;

/// What the system says about logins over SSH to this user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RemoteLoginFacts {
    /// True while the server takes connections.
    pub on: bool,
    /// Whether the server takes a password. Nothing when it could not be read.
    pub password_login: Option<bool>,
    /// Whether the system lets this user in. Nothing when it could not be read.
    pub user_allowed: Option<bool>,
    /// True while our own settings are part of the server configuration.
    pub managed: bool,
    /// True while those settings hold the text of this version.
    pub managed_current: bool,
    /// True when the server of this device accepts that text.
    pub settings_accepted: bool,
}

/// Fixed text that every OpenSSH from 8.6 on accepts. The algorithm lines remove names from the
/// default list of the server (`-` with wildcards), so none of them depends on the local version.
/// What stays: ML-KEM, sntrup761 and curve25519 key exchange; ChaCha20-Poly1305 and AES-GCM;
/// the `-etm` SHA-2 MACs; and ed25519 for host keys and for every user key. The last one also
/// locks out the RSA and ECDSA keys of the user for any SSH login to this device: the owner chose
/// the strongest setting with no middle ground. `ExposeAuthInfo` (OpenSSH 7.6 on) names to the
/// session the key that sshd accepted, which the app socket checks (`remote::user_auth`).
pub const SETTINGS: [&str; 13] = [
    "# Lazy Worker: only ed25519 keys can log in over SSH, with modern algorithms. Remove this file to allow passwords again.",
    "PasswordAuthentication no",
    "AuthenticationMethods publickey",
    "PermitRootLogin no",
    "PermitEmptyPasswords no",
    "MaxAuthTries 3",
    "LoginGraceTime 20",
    "KexAlgorithms -diffie-hellman-*,ecdh-sha2-*",
    "Ciphers -*-cbc,aes*-ctr,3des-*",
    "MACs -*-sha1*,umac-*,hmac-md5*,hmac-sha2-256,hmac-sha2-512",
    "HostKeyAlgorithms -*rsa*,*ecdsa*,*dss*",
    "PubkeyAcceptedAlgorithms -*rsa*,*ecdsa*,*dss*",
    EXPOSE_AUTH_INFO,
];
pub const EXPOSE_AUTH_INFO: &str = "ExposeAuthInfo yes";

/// The file as the steps write it: each line ends with a newline.
pub fn settings_text() -> String {
    SETTINGS.iter().map(|line| format!("{line}\n")).collect()
}

pub trait SshServer: Send + Sync {
    /// It starts processes, so call it off the main thread.
    fn status(&self) -> RemoteLoginFacts;
    /// Turns the server on for this user with our settings, after one administrator prompt. Settings of an older version
    /// become the ones of this one. The server may need a moment more to listen.
    fn enable(&self) -> Result<(), Code>;
    /// Turns the server off, and keeps it off, after one administrator prompt.
    fn disable(&self) -> Result<(), Code>;
    /// Whether our settings in the server make it say which key each login used.
    fn names_accepted_key(&self) -> bool;
}
