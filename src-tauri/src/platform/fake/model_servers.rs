use crate::platform::{self, Code, ModelServer};
use std::sync::{Arc, Mutex};

/// Model servers that start and stop in memory: what was started and stopped, and an answer for a start.
#[derive(Default)]
pub struct ModelServers {
    pub refuse: Option<Code>,
    pub log: Arc<Mutex<Vec<(ModelServer, &'static str)>>>,
}

struct Started(ModelServer, Arc<Mutex<Vec<(ModelServer, &'static str)>>>);

impl platform::StartedServer for Started {
    fn stop(&mut self) {
        self.1.lock().unwrap().push((self.0, "stop"));
    }
}

impl platform::ModelServers for ModelServers {
    fn start(&self, server: ModelServer, _port: u16) -> Result<Box<dyn platform::StartedServer>, Code> {
        if let Some(code) = self.refuse {
            return Err(code);
        }
        self.log.lock().unwrap().push((server, "start"));
        Ok(Box::new(Started(server, self.log.clone())))
    }
}
