//! The confinement of a model helper. It hears meetings, so it may not reach the network, write a file, or start or read
//! another program, whatever the libraries it links do.
//!
//! - macOS: the App Sandbox does it from outside. The helper is signed with it, so `enter` has nothing to do.
//! - Linux: the helper does it to itself with the first thing it runs, and nothing undoes it. Landlock leaves it the
//!   system's own files to read (libraries, drivers), the graphics card, and the model files that it was handed. A seccomp
//!   filter refuses every new socket, every new program and the memory of others.

use std::{fs::File, os::fd::FromRawFd};

/// Confines this program for good and says whether it holds: the app uses no helper that answers false. Call it before the
/// first thread starts and before anything is read. `first_model` is the first descriptor that holds a model file.
#[cfg(target_os = "linux")]
pub fn enter(first_model: i32) -> bool {
    linux::files(first_model).is_ok_and(|held| held) && linux::calls().is_ok() && network_refused()
}

#[cfg(not(target_os = "linux"))]
pub fn enter(_: i32) -> bool {
    network_refused()
}

/// Whether the system refuses this program a network socket.
fn network_refused() -> bool {
    std::net::UdpSocket::bind(("127.0.0.1", 0)).is_err()
}

/// Gives the protocol a private copy of standard output and points descriptor 1 at nowhere, so nothing that a library
/// prints can break a frame.
pub fn take_output() -> File {
    // SAFETY: dup makes a new descriptor that this function owns; the others are plain calls on the standard ones.
    unsafe {
        let own = libc::dup(1);
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_WRONLY);
        if null >= 0 {
            libc::dup2(null, 1);
            libc::close(null);
        }
        File::from_raw_fd(own)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use landlock::{
        Access, AccessFs, BitFlags, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset, RulesetAttr, RulesetCreatedAttr, RulesetStatus, Scope, ABI,
    };
    use seccompiler::{apply_filter, BpfProgram, SeccompAction, SeccompFilter};
    use std::{
        error::Error,
        os::fd::{BorrowedFd, RawFd},
    };

    /// What the libraries and the graphics drivers read.
    const READ: [&str; 6] = ["/usr", "/lib", "/lib64", "/etc", "/proc", "/sys"];
    /// The graphics cards, which their drivers write to, and the memory that a driver shares with itself.
    const DEVICES: [&str; 7] = ["/dev/dri", "/dev/nvidia0", "/dev/nvidiactl", "/dev/nvidia-uvm", "/dev/nvidia-modeset", "/dev/null", "/dev/shm"];
    /// Descriptors from the first model on that can hold a file.
    const MODELS: RawFd = 32;

    /// Leaves the program the files above and the models. False when this system cannot hold a program to that.
    pub fn files(first_model: RawFd) -> Result<bool, Box<dyn Error>> {
        // The first version that also covers cutting a file short. A newer one adds what it knows, when the system has it.
        let abi = ABI::V3;
        let read = AccessFs::from_read(abi);
        let mut rules = Ruleset::default()
            .handle_access(AccessFs::from_all(abi))?
            .set_compatibility(CompatLevel::BestEffort)
            .scope(BitFlags::<Scope>::all())?
            .create()?;
        for (paths, access) in [(&READ[..], read), (&DEVICES[..], AccessFs::from_all(abi))] {
            for path in paths {
                // A device without this folder or card has nothing to allow.
                let Ok(folder) = PathFd::new(path) else { continue };
                rules = rules.add_rule(PathBeneath::new(folder, access))?;
            }
        }
        for fd in first_model..first_model + MODELS {
            if regular(fd) {
                // SAFETY: the descriptor is open and stays open past this borrow.
                rules = rules.add_rule(PathBeneath::new(unsafe { BorrowedFd::borrow_raw(fd) }, AccessFs::ReadFile))?;
            }
        }
        Ok(rules.restrict_self()?.ruleset != RulesetStatus::NotEnforced)
    }

    fn regular(fd: RawFd) -> bool {
        // SAFETY: fstat fills a struct of ours, and answers an error for a number that is not open.
        unsafe {
            let mut about: libc::stat = std::mem::zeroed();
            libc::fstat(fd, &mut about) == 0 && about.st_mode & libc::S_IFMT == libc::S_IFREG
        }
    }

    /// Refuses the calls that reach the network, another program, or the memory of one. `io_uring` makes sockets of its own.
    pub fn calls() -> Result<(), Box<dyn Error>> {
        let refused = [
            libc::SYS_socket,
            libc::SYS_io_uring_setup,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_pidfd_getfd,
        ];
        let filter = SeccompFilter::new(
            refused.into_iter().map(|call| (call, Vec::new())).collect(),
            SeccompAction::Allow,
            SeccompAction::Errno(libc::EPERM as u32),
            std::env::consts::ARCH.try_into()?,
        )?;
        Ok(apply_filter(&BpfProgram::try_from(filter)?)?)
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::{fs, process::Command};

    /// Confining is for good, so the test starts itself again as the program that is confined.
    #[test]
    fn a_confined_program_reads_its_model_and_nothing_else_of_the_person() {
        const INSIDE: &str = "CONFINED_TEST";
        let folder = std::env::temp_dir();
        if std::env::var_os(INSIDE).is_none() {
            let status = Command::new(std::env::current_exe().unwrap()).args(["--exact", "tests::a_confined_program_reads_its_model_and_nothing_else_of_the_person"]).env(INSIDE, "1").status().unwrap();
            assert!(status.success());
            return;
        }
        use std::os::fd::AsRawFd;
        let (model, other) = (folder.join(format!("confined-model-{}", std::process::id())), folder.join(format!("confined-other-{}", std::process::id())));
        fs::write(&model, b"weights").unwrap();
        fs::write(&other, b"private").unwrap();
        let held = fs::File::open(&model).unwrap();
        assert!(super::enter(held.as_raw_fd()));
        assert_eq!(fs::read(format!("/dev/fd/{}", held.as_raw_fd())).unwrap(), b"weights");
        assert!(fs::read(&other).is_err());
        assert!(fs::write(&other, b"x").is_err());
        assert!(fs::write(folder.join("confined-new"), b"x").is_err());
        assert!(Command::new("/usr/bin/true").status().is_err());
        assert!(std::os::unix::net::UnixStream::connect("/run/systemd/journal/stdout").is_err());
        assert!(fs::read("/usr/lib/os-release").is_ok());
    }
}
