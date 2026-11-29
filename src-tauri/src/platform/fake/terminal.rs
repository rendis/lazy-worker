use super::Calls;
use crate::platform::{self, Code, Run};

/// Records each session it would open: its title and its run.
#[derive(Default)]
pub struct Terminal {
    pub opened: Calls<(String, Run)>,
}

impl platform::Terminal for Terminal {
    fn open(&self, title: &str, run: &Run) -> Result<(), Code> {
        self.opened.push((title.to_owned(), run.clone()));
        Ok(())
    }
}
