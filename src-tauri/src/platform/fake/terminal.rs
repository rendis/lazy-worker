use super::Calls;
use crate::platform::{self, Code, Run, Setup};

/// Records each session it would open: its title and its run, or its line.
#[derive(Default)]
pub struct Terminal {
    pub opened: Calls<(String, Run, Setup)>,
    pub lines: Calls<(String, String)>,
}

impl platform::Terminal for Terminal {
    fn open(&self, title: &str, run: &Run, setup: Setup) -> Result<(), Code> {
        self.opened.push((title.to_owned(), run.clone(), setup));
        Ok(())
    }

    fn open_line(&self, title: &str, line: &str) -> Result<(), Code> {
        self.lines.push((title.to_owned(), line.to_owned()));
        Ok(())
    }
}
