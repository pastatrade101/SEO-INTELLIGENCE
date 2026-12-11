//! Input validation shared by the API and CLI.

use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{field}: {message}")]
pub struct ValidationError {
    pub field: &'static str,
    pub message: String,
}

impl ValidationError {
    pub fn new(field: &'static str, message: impl Into<String>) -> Self {
        Self {
            field,
            message: message.into(),
        }
    }
}

/// Validate and normalise a public DNS hostname (lowercase, no trailing dot).
///
/// IP literals, single-label names (`localhost`) and reserved internal suffixes
/// are rejected: registered websites must be public, and later phases crawl
/// them (SSRF defence in depth; the crawler re-checks resolved IPs).
pub fn hostname(field: &'static str, input: &str) -> Result<String, ValidationError> {
    let h = input.trim().trim_end_matches('.').to_ascii_lowercase();
    let err = |m: &str| Err(ValidationError::new(field, m));
    if h.is_empty() || h.len() > 253 {
        return err("must be 1-253 characters");
    }
    if h.parse::<IpAddr>().is_ok() || h.starts_with('[') {
        return err("IP addresses are not allowed; use a public hostname");
    }
    let labels: Vec<&str> = h.split('.').collect();
    if labels.len() < 2 {
        return err("must be a fully qualified domain name");
    }
    for label in &labels {
        let ok = !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if !ok {
            return err("contains an invalid label (use punycode for IDNs)");
        }
    }
    let tld = labels.last().copied().unwrap_or_default();
    if tld.bytes().all(|b| b.is_ascii_digit()) {
        return err("top-level domain cannot be numeric");
    }
    const RESERVED: &[&str] = &[
        "localhost",
        "local",
        "internal",
        "intranet",
        "lan",
        "home",
        "corp",
        "localdomain",
        "test",
        "invalid",
        "example",
    ];
    if RESERVED.contains(&tld) {
        return err("reserved or internal top-level domains are not allowed");
    }
    Ok(h)
}

pub fn slug(field: &'static str, input: &str) -> Result<String, ValidationError> {
    let s = input.trim();
    let ok = (2..=63).contains(&s.len())
        && s.bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if ok {
        Ok(s.to_string())
    } else {
        Err(ValidationError::new(
            field,
            "must be 2-63 characters of a-z, 0-9 and '-', starting with a letter or digit",
        ))
    }
}

pub fn name(field: &'static str, input: &str, max: usize) -> Result<String, ValidationError> {
    let s = input.trim();
    if s.is_empty() || s.chars().count() > max {
        return Err(ValidationError::new(
            field,
            format!("must be 1-{max} characters"),
        ));
    }
    if s.chars().any(|c| c.is_control()) {
        return Err(ValidationError::new(
            field,
            "must not contain control characters",
        ));
    }
    Ok(s.to_string())
}

/// Minimal structural email check; deliverability is not verified.
pub fn email(field: &'static str, input: &str) -> Result<String, ValidationError> {
    let s = input.trim();
    let valid = s.len() <= 320
        && s.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.contains('@')
        })
        && !s.chars().any(|c| c.is_whitespace() || c.is_control());
    if valid {
        Ok(s.to_string())
    } else {
        Err(ValidationError::new(field, "must be a valid email address"))
    }
}

/// ISO 3166-1 alpha-2 country code, uppercase.
pub fn country_code(field: &'static str, input: &str) -> Result<String, ValidationError> {
    let s = input.trim().to_ascii_uppercase();
    if s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase()) {
        Ok(s)
    } else {
        Err(ValidationError::new(
            field,
            "must be ISO 3166-1 alpha-2 codes",
        ))
    }
}

/// BCP 47 language tag (structural check: `en`, `en-GB`, `zh-Hant-TW`).
pub fn language_tag(field: &'static str, input: &str) -> Result<String, ValidationError> {
    let s = input.trim();
    let mut parts = s.split('-');
    let primary_ok = parts
        .next()
        .is_some_and(|p| (2..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphabetic()));
    let rest_ok =
        parts.all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    if primary_ok && rest_ok && s.len() <= 35 {
        Ok(s.to_string())
    } else {
        Err(ValidationError::new(field, "must be BCP 47 language tags"))
    }
}

/// Absolute http(s) base URL whose host passes [`hostname`].
pub fn base_url(field: &'static str, input: &str) -> Result<String, ValidationError> {
    let s = input.trim();
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .ok_or_else(|| ValidationError::new(field, "must start with http:// or https://"))?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return Err(ValidationError::new(field, "must not contain credentials"));
    }
    let host = match authority.rsplit_once(':') {
        Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) && !port.is_empty() => h,
        _ => authority,
    };
    hostname(field, host)?;
    if s.len() > 2048 {
        return Err(ValidationError::new(field, "is too long"));
    }
    Ok(s.trim_end_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames() {
        assert_eq!(hostname("h", "Example.COM.").as_deref(), Ok("example.com"));
        assert!(hostname("h", "sub.tour-operator.co.tz").is_ok());
        for bad in [
            "localhost",
            "127.0.0.1",
            "10.0.0.1",
            "::1",
            "[::1]",
            "metadata.google.internal",
            "printer.local",
            "-bad.com",
            "a..b.com",
            "under_score.com",
            "x.123",
            "",
        ] {
            assert!(hostname("h", bad).is_err(), "{bad} should be rejected");
        }
    }

    #[test]
    fn base_urls() {
        assert_eq!(
            base_url("u", "https://staging.example.org/").as_deref(),
            Ok("https://staging.example.org")
        );
        assert!(base_url("u", "https://example.org:8443/app").is_ok());
        assert!(base_url("u", "ftp://example.org").is_err());
        assert!(base_url("u", "https://user:pw@example.org").is_err());
        assert!(base_url("u", "http://169.254.169.254/latest").is_err());
        assert!(base_url("u", "http://localhost:3000").is_err());
    }

    #[test]
    fn slugs_names_emails() {
        assert!(slug("s", "acme-travel").is_ok());
        assert!(slug("s", "-acme").is_err());
        assert!(slug("s", "Acme").is_err());
        assert!(name("n", "  ok  ", 10).is_ok());
        assert!(name("n", "", 10).is_err());
        assert!(name("n", "bad\u{0}", 10).is_err());
        assert!(email("e", "a@b.co").is_ok());
        assert!(email("e", "a b@c.co").is_err());
        assert!(email("e", "nobody").is_err());
    }

    #[test]
    fn locales() {
        assert_eq!(country_code("c", "tz").as_deref(), Ok("TZ"));
        assert!(country_code("c", "TZA").is_err());
        assert!(language_tag("l", "sw").is_ok());
        assert!(language_tag("l", "zh-Hant-TW").is_ok());
        assert!(language_tag("l", "english").is_err());
    }
}
