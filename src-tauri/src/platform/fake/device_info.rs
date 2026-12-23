use crate::platform::{self, DeviceKind, Interface};

/// A device with the facts the test sets.
pub struct DeviceInfo {
    pub name: Option<String>,
    pub kind: DeviceKind,
    pub local_hostname: Option<String>,
    pub interfaces: Vec<Interface>,
    pub languages: Vec<String>,
    pub user: Option<String>,
    pub system_major: Option<u32>,
}

impl Default for DeviceInfo {
    fn default() -> Self {
        Self {
            name: Some("Test device".into()),
            kind: DeviceKind::Laptop,
            local_hostname: Some("test-device".into()),
            interfaces: Vec::new(),
            languages: vec!["en".into()],
            user: Some("tester".into()),
            system_major: None,
        }
    }
}

impl platform::DeviceInfo for DeviceInfo {
    fn name(&self) -> Option<String> {
        self.name.clone()
    }

    fn kind(&self) -> DeviceKind {
        self.kind
    }

    fn local_hostname(&self) -> Option<String> {
        self.local_hostname.clone()
    }

    fn interfaces(&self) -> Vec<Interface> {
        self.interfaces.clone()
    }

    fn languages(&self) -> Vec<String> {
        self.languages.clone()
    }

    fn current_user(&self) -> Option<String> {
        self.user.clone()
    }

    fn system_major(&self) -> Option<u32> {
        self.system_major
    }
}
