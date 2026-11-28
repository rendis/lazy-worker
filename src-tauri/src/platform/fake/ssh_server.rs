use crate::platform::{self, Code, RemoteLoginFacts};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

/// A server that `enable` turns on, with a keys file the test chooses.
#[derive(Default)]
pub struct SshServer {
    pub facts: Mutex<RemoteLoginFacts>,
    pub keys: PathBuf,
}

impl platform::SshServer for SshServer {
    fn status(&self) -> RemoteLoginFacts {
        *self.facts.lock().unwrap()
    }

    fn enable(&self) -> Result<RemoteLoginFacts, Code> {
        let mut facts = self.facts.lock().unwrap();
        facts.on = true;
        facts.managed = true;
        facts.managed_current = true;
        facts.protected = true;
        Ok(*facts)
    }

    fn allow_password_login(&self) -> Result<RemoteLoginFacts, Code> {
        let mut facts = self.facts.lock().unwrap();
        facts.password_login = Some(true);
        Ok(*facts)
    }

    fn keys_file(&self) -> Result<PathBuf, Code> {
        Ok(self.keys.clone())
    }

    fn keys_file_trusted(&self, _: &Path) -> Result<(), Code> {
        Ok(())
    }

    fn helper_command(&self, helper: &Path, args: &[&str]) -> Result<String, Code> {
        let mut words = vec![helper.to_string_lossy().into_owned()];
        words.extend(args.iter().map(|arg| (*arg).to_owned()));
        Ok(words.join(" "))
    }
}
