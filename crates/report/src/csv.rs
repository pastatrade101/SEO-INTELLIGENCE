//! Complete findings appendix for download, including stored evidence.
//! All cells are quoted and spreadsheet formula prefixes are neutralised.
use seo_db::findings::Finding;
use std::fmt::Write as _;

fn cell(value: &str) -> String {
    let trimmed = value.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    let dangerous =
        trimmed.starts_with(['=', '+', '-', '@']) || value.starts_with(['\t', '\r', '\n']);
    let safe = if dangerous {
        format!("'{value}")
    } else {
        value.to_string()
    };
    format!("\"{}\"", safe.replace('"', "\"\""))
}

pub fn render(findings: &[Finding]) -> String {
    let mut out = String::from("finding_id,rule,status,latest_state,severity,url,language,canonical,hreflang,last_observed_at,last_processed_at,latest_crawl_state,latest_http_status,cached_http_status,recommendation,evidence_json\r\n");
    for f in findings {
        let rate_limited = f.rule_id == "http.intermittent_error"
            && f.evidence
                .get("attempts")
                .and_then(|v| v.as_array())
                .is_some_and(|attempts| {
                    attempts
                        .iter()
                        .any(|a| a.get("status").and_then(|s| s.as_u64()) == Some(429))
                        && attempts.iter().all(|a| {
                            let status = a.get("status").and_then(|s| s.as_u64());
                            !a.get("error").is_some_and(|e| !e.is_null())
                                && status.is_none_or(|s| s < 400 || s == 429)
                        })
                });
        let observed = f
            .evidence
            .get("checked_at")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let cells = [
            f.id.to_string(),
            if rate_limited {
                "http.rate_limit_recovered".into()
            } else {
                f.rule_id.clone()
            },
            f.status.clone(),
            f.latest_state.clone(),
            f.severity.clone(),
            f.url.clone().unwrap_or_default(),
            f.last_observed_language.clone().unwrap_or_default(),
            f.last_observed_canonical.clone().unwrap_or_default(),
            f.last_observed_hreflang.to_string(),
            observed.to_string(),
            f.last_seen_at.to_rfc3339(),
            f.latest_crawl_status.clone().unwrap_or_default(),
            f.latest_http_status
                .map(|n| n.to_string())
                .unwrap_or_default(),
            f.cached_http_status
                .map(|n| n.to_string())
                .unwrap_or_default(),
            if rate_limited {
                "Lower concurrency or increase crawl delay, then recheck a small sample and compare server logs.".into()
            } else {
                f.recommendation.clone()
            },
            f.evidence.to_string(),
        ];
        let line = cells.iter().map(|c| cell(c)).collect::<Vec<_>>().join(",");
        let _ = write!(out, "{line}\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::cell;
    #[test]
    fn quotes_and_formula_prefixes_are_safe_in_spreadsheets() {
        assert_eq!(cell("a,\"b\""), "\"a,\"\"b\"\"\"");
        assert_eq!(cell(" =1+1"), "\"' =1+1\"");
        assert_eq!(cell("\t@cmd"), "\"'\t@cmd\"");
    }
}
