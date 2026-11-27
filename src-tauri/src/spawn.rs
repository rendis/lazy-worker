//! Builds every child process, so it inherits no file descriptor but its standard input, output,
//! and error.
//!
//! On macOS the standard library opens a socket or a pipe, and marks it close-on-exec in a second
//! call. A process that another thread starts between the two calls keeps the descriptor: a
//! listener stays bound, and a connection stays open, until that process exits. A gateway that
//! stopped then holds its port, and `ssh` or a client can keep it for hours. So the child marks
//! every descriptor past the standard three close-on-exec itself, after the fork and before the
//! exec. Until that exec the child still shares every descriptor, for an instant, so a closed
//! listener may take one connection that nobody answers. On Linux the standard library sets the
//! flag in the same call, and a command is plain.

use std::{ffi::OsStr, process::Command};

/// `Command::new`, with no descriptor that the child inherits by accident.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(target_os = "macos")]
    macos::inherit_nothing(&mut command);
    command
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{mem::size_of, os::unix::process::CommandExt, process::Command};

    /// Room for the descriptors that open between building the command and its spawn.
    const SPARE: usize = 1024;

    pub fn inherit_nothing(command: &mut Command) {
        // The child of a fork may not allocate, so the list gets its room here.
        // SAFETY: a null buffer only asks for the size of the list.
        let used = unsafe { libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        let entries = usize::try_from(used).unwrap_or(0) / size_of::<libc::proc_fdinfo>() + SPARE;
        let mut list = vec![libc::proc_fdinfo { proc_fd: 0, proc_fdtype: 0 }; entries];
        // SAFETY: the closure makes system calls only, into memory that it owns, so it is safe after
        // the fork. Standard input, output, and error are in place when it runs, and std's own
        // pipe that reports a failed exec is close-on-exec already.
        unsafe {
            command.pre_exec(move || {
                let room = list.len() * size_of::<libc::proc_fdinfo>();
                let filled = libc::proc_pidinfo(
                    libc::getpid(),
                    libc::PROC_PIDLISTFDS,
                    0,
                    list.as_mut_ptr().cast(),
                    i32::try_from(room).unwrap_or(i32::MAX),
                );
                match usize::try_from(filled) {
                    Ok(filled) if filled > 0 && filled < room => {
                        for entry in &list[..filled / size_of::<libc::proc_fdinfo>()] {
                            if entry.proc_fd > 2 {
                                libc::fcntl(entry.proc_fd, libc::F_SETFD, libc::FD_CLOEXEC);
                            }
                        }
                    }
                    // A list that may be cut short: mark every descriptor the process may hold.
                    _ => {
                        for fd in 3..libc::getdtablesize() {
                            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
                        }
                    }
                }
                Ok(())
            });
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::{
        net::{Ipv4Addr, TcpListener},
        os::fd::AsRawFd,
    };

    /// A descriptor without close-on-exec, as one that a spawn from another thread catches
    /// between the two calls of the standard library, stays out of the child.
    #[test]
    fn a_child_inherits_no_descriptor_past_the_standard_three() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        // SAFETY: clears the flag of a descriptor that this test owns.
        unsafe { libc::fcntl(listener.as_raw_fd(), libc::F_SETFD, 0) };
        let fd = listener.as_raw_fd();
        let probe = format!("if [ -e /dev/fd/{fd} ]; then echo kept; else echo gone; fi");
        let plain = std::process::Command::new("/bin/sh").args(["-c", &probe]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&plain.stdout).trim(), "kept", "the probe sees an inherited descriptor");
        let output = super::command("/bin/sh").args(["-c", &probe]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "gone");
        assert!(output.status.success());
    }
}
