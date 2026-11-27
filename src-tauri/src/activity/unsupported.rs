use crate::preferences::ActivityAwake;

pub const SUPPORTED: bool = false;

pub fn accessibility_status() -> &'static str {
    "unsupported"
}

pub fn request_accessibility() -> Result<(), &'static str> {
    Err("accessibilityRequestFailed")
}

pub struct Worker;

impl Worker {
    pub fn start(_: ActivityAwake) -> Result<Self, &'static str> {
        Err("unsupported")
    }

    pub fn is_running(&mut self) -> bool {
        false
    }
}

pub struct System;

impl super::Adapter for System {
    const SUPPORTED: bool = SUPPORTED;
    type Worker = Worker;
    type Watch = crate::run_for::ProcessExit;

    fn start_worker(awake: ActivityAwake) -> Result<Worker, &'static str> {
        Worker::start(awake)
    }

    fn is_running(worker: &mut Worker) -> bool {
        worker.is_running()
    }

    fn watch_process(pid: u32) -> Result<Self::Watch, &'static str> {
        crate::run_for::ProcessExit::watch(pid)
    }

    fn process_running(watch: &mut Self::Watch) -> Result<bool, &'static str> {
        watch.is_running()
    }
}
