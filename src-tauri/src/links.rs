//! Web links that the person at this device opens from a mailbox message. The text came from
//! another device, so the address is checked here again before the browser gets it.

/// The longest address that opens, in bytes.
pub const MAX_LINK: usize = 2048;

/// Checks that `link` is a plain web address: `http` or `https` (in any letter case), at most
/// `MAX_LINK` bytes, with no control character and no whitespace, and with a host. It refuses
/// any user part (`https://bank.example@evil.example`), because it hides the real host.
/// An IPv6 host in brackets passes.
pub fn validate(link: &str) -> Result<(), &'static str> {
    if link.is_empty() || link.len() > MAX_LINK {
        return Err("badRequest");
    }
    if link.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("badRequest");
    }
    let (scheme, rest) = link.split_once("://").ok_or("badRequest")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return Err("badRequest");
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') || authority.contains('\\') {
        return Err("badRequest");
    }
    let host = match authority.strip_prefix('[') {
        Some(bracketed) => bracketed.split_once(']').map(|(host, _)| host).ok_or("badRequest")?,
        None => authority.split(':').next().unwrap_or_default(),
    };
    if host.is_empty() {
        return Err("badRequest");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_web_address_passes() {
        for link in [
            "https://example.com",
            "http://example.com/path?q=1#top",
            "https://www.example.com:8443/a/b",
            "HTTPS://EXAMPLE.COM/",
            "HtTp://example.com",
        ] {
            assert_eq!(validate(link), Ok(()), "{link}");
        }
    }

    #[test]
    fn another_scheme_is_refused() {
        for link in [
            "javascript:alert(1)",
            "javascript://example.com/%0Aalert(1)",
            "file:///etc/passwd",
            "data:text/html,hi",
            "mailto:a@example.com",
            "ftp://example.com",
            "lazyworker://open",
            "www.example.com",
            "//example.com",
            "",
        ] {
            assert_eq!(validate(link), Err("badRequest"), "{link}");
        }
    }

    #[test]
    fn a_user_part_is_refused() {
        for link in [
            "https://bank.example@evil.example/",
            "https://user:pass@example.com",
            "https://@example.com",
            "http://example.com\\@evil.example",
        ] {
            assert_eq!(validate(link), Err("badRequest"), "{link}");
        }
        // An `@` after the host is part of the path or query, not a user part.
        assert_eq!(validate("https://example.com/@name?to=a@b#c@d"), Ok(()));
    }

    #[test]
    fn a_link_that_is_too_long_is_refused() {
        let base = "https://example.com/";
        let fits = format!("{base}{}", "a".repeat(MAX_LINK - base.len()));
        assert_eq!(validate(&fits), Ok(()));
        assert_eq!(validate(&format!("{fits}a")), Err("badRequest"));
    }

    #[test]
    fn whitespace_and_control_characters_are_refused() {
        for link in [
            "https://example.com/a b",
            "https://example.com/\ta",
            "https://example.com/\n",
            "https://exa\u{0}mple.com",
            "https://example.com/\u{7f}",
            "https://example.com/\u{a0}",
        ] {
            assert_eq!(validate(link), Err("badRequest"), "{link:?}");
        }
    }

    #[test]
    fn an_empty_host_is_refused() {
        for link in ["https://", "https:///path", "https://:443/", "http://?q", "http://#a", "http://[]/"] {
            assert_eq!(validate(link), Err("badRequest"), "{link}");
        }
    }

    #[test]
    fn an_ipv6_host_passes() {
        assert_eq!(validate("http://[::1]:8080/"), Ok(()));
        assert_eq!(validate("https://[2001:db8::1]/a"), Ok(()));
        assert_eq!(validate("http://[::1"), Err("badRequest"));
    }
}
