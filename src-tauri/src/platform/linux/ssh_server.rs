//! The Linux adapter of `SshServer`: the OpenSSH server of the distribution, with our settings. Ubuntu does not bring it,
//! so the first time it is installed, with our settings already in place: it never takes a password.

use super::administrator::{self, Task};
use crate::platform::{
    safe_current_user,
    unix::sshd::{self, DropIn},
    Code, RemoteLoginFacts, SshServer,
};
use std::{
    fs,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

const FAILED: Code = "remoteAccessChangeFailed";
/// What the script gives when the server could not be installed.
const NOT_INSTALLED: i32 = 5;
/// The names of the service: with a socket that starts it (Ubuntu), alone (Debian), and on the other distributions.
const UNITS: &str = "ssh.socket ssh.service sshd.service";
/// The service makes this folder when it starts, and `sshd -t` refuses any settings without it.
const RUN_DIR: &str = "/run/sshd";
/// How long the answer about passwords stands. The question is a connection without a login, and the server shuts out an
/// address that makes many of them (`PerSourcePenalties`), which would make this device look off to itself.
const ANSWER_STANDS: Duration = Duration::from_secs(30);

static PASSWORDS: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

pub fn adapter() -> Arc<dyn SshServer> {
    Arc::new(OpenSsh)
}

struct OpenSsh;

/// Whether something waits for connections to the port of the server, as the kernel lists it.
fn listening() -> bool {
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|table| fs::read_to_string(table).is_ok_and(|text| waits(&text)))
}

/// Port 22 (`0016`) in the state LISTEN (`0A`).
fn waits(table: &str) -> bool {
    table.lines().any(|line| {
        let mut words = line.split_whitespace().skip(1);
        words.next().is_some_and(|local| local.ends_with(":0016")) && words.nth(1) == Some("0A")
    })
}

/// Whether the server takes a password, asked again only when the last answer is old.
fn takes_password() -> Option<bool> {
    let mut known = PASSWORDS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, answer)) = known.filter(|(asked, _)| asked.elapsed() < ANSWER_STANDS) {
        return Some(answer);
    }
    let answer = sshd::takes_password(&safe_current_user()?);
    *known = answer.map(|answer| (Instant::now(), answer));
    answer
}

/// Changes the server, after which the answer about passwords is an old one.
fn change(task: Task) -> Result<(), Code> {
    let done = administrator::run(task, failure);
    *PASSWORDS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    done
}

/// The server with our settings, then the firewall of Ubuntu when it is on, then the service. Every step can run again.
pub fn enable_script() -> String {
    format!(
        "export DEBIAN_FRONTEND=noninteractive; \
         if [ ! -x {server} ]; then {first} \
         apt-get install -y openssh-server || {{ apt-get update && apt-get install -y openssh-server; }} || {{ {undo} exit {NOT_INSTALLED}; }}; fi; \
         /bin/mkdir -p -m 755 {RUN_DIR} || exit 1; \
         {settings} [ $status -eq 0 ] || exit $status; \
         if ufw status | grep -q '^Status: active'; then ufw allow OpenSSH; fi > /dev/null 2>&1; \
         systemctl daemon-reload; \
         for unit in {UNITS}; do systemctl enable --now $unit 2> /dev/null && break; done || exit 1; \
         systemctl try-reload-or-restart ssh.service sshd.service 2> /dev/null; exit 0",
        server = sshd::SSHD,
        first = sshd::first_drop_in_step(),
        undo = sshd::remove_drop_in_step(),
        settings = sshd::drop_in_steps(),
    )
}

/// Turns the server off and keeps it off after a restart, and ends the connections that are open. Our file stays, so the
/// protection is there again the moment the server comes back on, however it is turned on.
pub fn disable_script() -> String {
    format!(
        "for unit in {UNITS}; do systemctl disable --now $unit 2> /dev/null; done; \
         if systemctl is-active -q ssh.socket ssh.service sshd.service; then exit 1; fi; exit 0"
    )
}

fn failure(code: i32) -> Code {
    match code {
        NOT_INSTALLED => "sshServerInstallFailed",
        _ => FAILED,
    }
}

impl SshServer for OpenSsh {
    fn status(&self) -> RemoteLoginFacts {
        let on = listening();
        let drop_in = sshd::drop_in();
        RemoteLoginFacts {
            on,
            password_login: on.then(takes_password).flatten(),
            // It lets in every user of the device that has a key.
            user_allowed: Some(true),
            managed: drop_in != DropIn::Missing,
            managed_current: drop_in == DropIn::Current,
            // The server that will be installed is newer than what the settings need.
            settings_accepted: !sshd::installed() || sshd::drop_in_valid(),
        }
    }

    fn enable(&self) -> Result<(), Code> {
        if sshd::installed() && !sshd::includes_drop_ins() {
            return Err("sshdNoInclude");
        }
        change(Task::RemoteAccessOn)
    }

    fn disable(&self) -> Result<(), Code> {
        change(Task::RemoteAccessOff)
    }

    fn names_accepted_key(&self) -> bool {
        sshd::exposes_user_auth()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_waits_only_when_its_own_port_is_in_the_listening_state() {
        let table = |local: &str, state: &str| format!("  sl  local_address rem_address   st\n   0: {local} 00000000:0000 {state} 00000000:00000000");
        assert!(waits(&table("00000000:0016", "0A")));
        assert!(!waits(&table("00000000:0016", "01")));
        assert!(!waits(&table("0100007F:0277", "0A")));
        assert!(!waits("  sl  local_address rem_address   st"));
    }

    #[test]
    fn a_new_server_starts_with_our_settings_and_a_failed_one_leaves_none() {
        let script = enable_script();
        let order = [
            sshd::first_drop_in_step(),
            "apt-get install -y openssh-server".into(),
            sshd::remove_drop_in_step(),
            RUN_DIR.into(),
            sshd::drop_in_steps(),
            "systemctl enable --now".into(),
        ];
        let at: Vec<usize> = order.iter().map(|part| script.find(part.as_str()).expect(part)).collect();
        assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{script}");
        for script in [script, disable_script()] {
            assert!(crate::spawn::command("/bin/sh").args(["-n", "-c", &script]).status().unwrap().success());
        }
        assert!(!disable_script().contains("sshd_config.d"));
    }
}
