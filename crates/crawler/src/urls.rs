//! URL normalisation, scope and crawl-trap rules.

use std::collections::BTreeMap;

use url::Url;

/// Parameters that never identify content and are always dropped.
const TRACKING_PREFIXES: &[&str] = &["utm_", "mc_", "_hs"];
const TRACKING_PARAMS: &[&str] = &[
    "gclid", "fbclid", "msclkid", "dclid", "yclid", "igshid", "_ga", "_gl", "ref_src",
];

#[derive(Clone, Debug, Default)]
pub struct UrlRules {
    /// Query parameter names (lowercase) kept during normalisation.
    pub keep_params: Vec<String>,
}

/// Outcome of normalising a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Normalized {
    pub url: Url,
    /// Parameters removed (names only), for the parameter-duplication report.
    pub dropped_params: Vec<String>,
}

/// Resolves `href` against `base` and normalises it: http(s) only, no
/// fragment, lowercase host, default port removed, empty path becomes `/`,
/// tracking parameters removed and other parameters kept only when listed in
/// `keep_params` (sorted for a stable form).
pub fn normalize(base: &Url, href: &str, rules: &UrlRules) -> Option<Normalized> {
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.len() > 4096
        || href
            .get(..11)
            .map(|p| p.eq_ignore_ascii_case("javascript:"))
            .unwrap_or(false)
    {
        return None;
    }
    let mut url = base.join(href).ok()?;
    normalize_url(&mut url, rules).map(|dropped| Normalized {
        url,
        dropped_params: dropped,
    })
}

/// Normalises an absolute URL in place; `None` when it is not crawlable.
pub fn normalize_url(url: &mut Url, rules: &UrlRules) -> Option<Vec<String>> {
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return None;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    url.set_fragment(None);
    let mut dropped = Vec::new();
    if url.query().is_some() {
        let mut kept: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (k, v) in url.query_pairs() {
            let key = k.to_string();
            let lower = key.to_ascii_lowercase();
            let tracking = TRACKING_PARAMS.contains(&lower.as_str())
                || TRACKING_PREFIXES.iter().any(|p| lower.starts_with(p));
            if !tracking && rules.keep_params.iter().any(|p| p == &lower) {
                kept.entry(key).or_default().push(v.to_string());
            } else if !dropped.contains(&lower) {
                dropped.push(lower);
            }
        }
        if kept.is_empty() {
            url.set_query(None);
        } else {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, vs) in &kept {
                for v in vs {
                    ser.append_pair(k, v);
                }
            }
            url.set_query(Some(&ser.finish()));
        }
    }
    if url.path().is_empty() {
        url.set_path("/");
    }
    Some(dropped)
}

/// Hosts that belong to the website being crawled (lowercase, no port).
#[derive(Clone, Debug, Default)]
pub struct Scope {
    hosts: Vec<String>,
}

impl Scope {
    pub fn new(hosts: impl IntoIterator<Item = String>) -> Self {
        let mut hosts: Vec<String> = hosts
            .into_iter()
            .map(|h| h.trim_end_matches('.').to_ascii_lowercase())
            .collect();
        hosts.sort();
        hosts.dedup();
        Self { hosts }
    }
    /// True for the scope's hosts and their `www.` twins: `example.com` and
    /// `www.example.com` are one site. A start address that redirects from
    /// one to the other, or a sitemap that lists the other, stays in scope.
    pub fn contains(&self, url: &Url) -> bool {
        url.host_str()
            .map(|h| {
                let h = h.trim_end_matches('.');
                self.hosts.iter().any(|s| same_site_host(s, h))
            })
            .unwrap_or(false)
    }
    pub fn hosts(&self) -> &[String] {
        &self.hosts
    }
}

fn same_site_host(scope: &str, host: &str) -> bool {
    scope == host
        || host.strip_prefix("www.") == Some(scope)
        || scope.strip_prefix("www.") == Some(host)
}

/// Reason to refuse a URL as a likely crawl trap (infinite calendars,
/// session-id paths, recursive relative links).
pub fn trap_reason(url: &Url) -> Option<&'static str> {
    if url.as_str().len() > 2048 {
        return Some("url_too_long");
    }
    let segments: Vec<&str> = url.path().split('/').filter(|s| !s.is_empty()).collect();
    if segments.len() > 30 {
        return Some("path_too_deep");
    }
    for w in segments.windows(3) {
        if w[0] == w[1] && w[1] == w[2] {
            return Some("repeated_path_segment");
        }
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for s in &segments {
        let c = counts.entry(s).or_default();
        *c += 1;
        if *c > 4 {
            return Some("repeated_path_segment");
        }
    }
    None
}

/// The path plus query, as robots.txt rules are matched against.
pub fn robots_path(url: &Url) -> String {
    match url.query() {
        Some(q) => format!("{}?{}", url.path(), q),
        None => url.path().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://shop.example.org/a/b.html").expect("url")
    }

    fn n(href: &str, keep: &[&str]) -> Option<String> {
        let rules = UrlRules {
            keep_params: keep.iter().map(|s| s.to_string()).collect(),
        };
        normalize(&base(), href, &rules).map(|n| n.url.to_string())
    }

    #[test]
    fn normalises() {
        assert_eq!(
            n("../c?b=2&a=1#x", &["a", "b"]).as_deref(),
            Some("https://shop.example.org/c?a=1&b=2")
        );
        assert_eq!(
            n("HTTPS://SHOP.Example.org:443", &[]).as_deref(),
            Some("https://shop.example.org/")
        );
        assert_eq!(
            n("/p?utm_source=x&page=2", &["page", "utm_source"]).as_deref(),
            Some("https://shop.example.org/p?page=2")
        );
        assert_eq!(
            n("/p?sessionid=abc", &[]).as_deref(),
            Some("https://shop.example.org/p")
        );
        assert_eq!(n("#top", &[]), None);
        assert_eq!(n("mailto:a@b.c", &[]), None);
        assert_eq!(n("javascript:void(0)", &[]), None);
        assert_eq!(n("JavaScript:alert(1)", &[]), None);
        assert_eq!(n("http://u:p@shop.example.org/", &[]), None);
        assert_eq!(
            n("//cdn.example.org/x.png", &[]).as_deref(),
            Some("https://cdn.example.org/x.png")
        );
    }

    #[test]
    fn reports_dropped_params() {
        let r = normalize(
            &base(),
            "/p?color=red&utm_medium=x&color=blue",
            &UrlRules::default(),
        )
        .expect("n");
        assert_eq!(
            r.dropped_params,
            vec!["color".to_string(), "utm_medium".to_string()]
        );
    }

    #[test]
    fn scope_matches_its_hosts_and_their_www_twins() {
        let s = Scope::new(["Shop.Example.org".to_string()]);
        assert!(s.contains(&Url::parse("http://shop.example.org:8080/x").expect("url")));
        assert!(s.contains(&Url::parse("https://www.shop.example.org/").expect("url")));
        assert!(!s.contains(&Url::parse("https://example.org/").expect("url")));
        assert!(!s.contains(&Url::parse("https://blog.shop.example.org/").expect("url")));

        // A bare domain whose home page redirects to www (emneladventures.com).
        let bare = Scope::new(["emneladventures.com".to_string()]);
        assert!(bare.contains(&Url::parse("https://www.emneladventures.com/tours").expect("url")));
        assert!(!bare.contains(&Url::parse("https://www.www.emneladventures.com/").expect("url")));
        assert!(!bare.contains(&Url::parse("https://notemneladventures.com/").expect("url")));

        // And the other way round.
        let www = Scope::new(["www.example.com".to_string()]);
        assert!(www.contains(&Url::parse("https://example.com/").expect("url")));
        assert!(!www.contains(&Url::parse("https://cdn.example.com/").expect("url")));
    }

    #[test]
    fn detects_traps() {
        let t = |p: &str| trap_reason(&Url::parse(&format!("https://x.org{p}")).expect("url"));
        assert_eq!(t("/a/b/c"), None);
        assert_eq!(t("/a/a/a/b"), Some("repeated_path_segment"));
        assert_eq!(t("/x/y/x/y/x/y/x/y/x"), Some("repeated_path_segment"));
        assert_eq!(t(&"/s".repeat(31)), Some("path_too_deep"));
    }
}
