//! Opening a web page for the person, in their default browser.

use super::Code;

/// The only scheme an adapter opens. A caller passes a fixed address that it owns, never one from a request.
pub const SCHEME: &str = "https://";

pub trait WebPage: Send + Sync {
    /// Opens `url` in the default browser. It refuses anything that is not an `https` address with a host.
    fn open(&self, url: &str) -> Result<(), Code>;
}

/// Whether `url` is one that an adapter may open: `https`, a host, and no control character or space.
pub fn openable(url: &str) -> bool {
    url.strip_prefix(SCHEME).is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::openable;

    #[test]
    fn only_a_plain_https_address_opens() {
        assert!(openable("https://github.com/login/device"));
        assert!(!openable("http://github.com"));
        assert!(!openable("file:///etc/passwd"));
        assert!(!openable("https://"));
        assert!(!openable("https:///x"));
        assert!(!openable("https://a b"));
        assert!(!openable("https://a\n-a"));
    }
}
