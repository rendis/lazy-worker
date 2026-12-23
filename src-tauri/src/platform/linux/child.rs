//! What Linux adds to every child process: nothing. The standard library opens every descriptor close-on-exec in one
//! call here, so none reaches a child by accident.

pub fn prepare(_: &mut std::process::Command) {}
