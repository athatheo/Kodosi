pub const MOST_EXCLUDED_HOSTS: usize = 256;
const MOST_HOST_BYTES: usize = 253;

pub fn page_host(url: &str) -> Option<String> {
    let rest = strip_scheme(url)?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next()?;
    let host = if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let after = &host_port[end + 1..];
        if !after.is_empty() && !after.strip_prefix(':').is_some_and(all_ascii_digits) {
            return None;
        }
        &host_port[..=end]
    } else if let Some((host, port)) = host_port.split_once(':') {
        if !port.is_empty() && !all_ascii_digits(port) {
            return None;
        }
        host
    } else {
        host_port
    };
    normalize_host(host)
}

pub fn normalize_host(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > MOST_HOST_BYTES {
        return None;
    }
    let lowered = trimmed.to_ascii_lowercase();
    if let Some(inner) = lowered.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if inner.is_empty()
            || !inner
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() || byte == b':' || byte == b'.')
        {
            return None;
        }
        return Some(lowered);
    }
    if lowered.starts_with('.') || lowered.contains("..") {
        return None;
    }
    if !lowered
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
    {
        return None;
    }
    Some(lowered)
}

pub fn normalize_hosts(hosts: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut normalized: Vec<String> = hosts
        .into_iter()
        .filter_map(|host| normalize_host(&host))
        .collect();
    normalized.sort();
    normalized.dedup();
    normalized.truncate(MOST_EXCLUDED_HOSTS);
    normalized
}

fn strip_scheme(url: &str) -> Option<&str> {
    if url
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https://"))
    {
        url.get(8..)
    } else if url
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("http://"))
    {
        url.get(7..)
    } else {
        None
    }
}

fn all_ascii_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_host_extracts_http_and_https_hosts_only() {
        assert_eq!(
            page_host("https://Example.COM:8443/a/b?q=1#top").as_deref(),
            Some("example.com")
        );
        assert_eq!(
            page_host("http://user:pass@Sub.Example.org./").as_deref(),
            Some("sub.example.org")
        );
        assert_eq!(
            page_host("http://[::1]:3000/home").as_deref(),
            Some("[::1]")
        );
        assert_eq!(page_host("about:blank"), None);
        assert_eq!(page_host("file:///etc/hosts"), None);
        assert_eq!(page_host("javascript:alert(1)"), None);
        assert_eq!(page_host("https://bad host/"), None);
        assert_eq!(page_host("https://a..b/"), None);
    }

    #[test]
    fn normalize_hosts_deduplicates_rejects_malformed_and_bounds_count() {
        let mut raw: Vec<String> = (0..MOST_EXCLUDED_HOSTS + 20)
            .map(|i| format!("Site-{i:03}.Example.com."))
            .collect();
        raw.push("site-000.example.com".to_owned());
        raw.push("bad/host".to_owned());
        raw.push("a".repeat(MOST_HOST_BYTES + 1));

        let hosts = normalize_hosts(raw);
        assert_eq!(hosts.len(), MOST_EXCLUDED_HOSTS);
        assert_eq!(hosts[0], "site-000.example.com");
        assert!(hosts.iter().all(|host| !host.contains('/')));
    }
}
