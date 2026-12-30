//! Opening a web page for the person, in their default browser.

use super::Code;

/// The schemes an adapter opens. A caller passes a fixed `https` address that it owns, or a link of a mailbox message
/// that `links::validate` checked; never another address from a request.
const SCHEMES: [&str; 2] = ["https://", "http://"];

pub trait WebPage: Send + Sync {
    /// Opens `url` in the default browser. It refuses anything that is not a web address with a host.
    fn open(&self, url: &str) -> Result<(), Code>;

    /// The longest address, in bytes, that `open` hands over whole.
    fn longest(&self) -> usize {
        usize::MAX
    }
}

/// Whether `url` is one that an adapter may open: `https` or `http`, a host, and no control character or space.
pub fn openable(url: &str) -> bool {
    SCHEMES.iter().any(|scheme| url.strip_prefix(scheme).is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/')))
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::openable;

    #[test]
    fn only_a_plain_web_address_opens() {
        assert!(openable("https://github.com/login/device"));
        assert!(openable("http://example.com/page"));
        assert!(!openable("file:///etc/passwd"));
        assert!(!openable("https://"));
        assert!(!openable("https:///x"));
        assert!(!openable("https://a b"));
        assert!(!openable("https://a\n-a"));
    }
}
