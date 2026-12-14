//! Passive form checks: nothing is ever submitted. A check passes when the
//! page still has the form with its fields, the address the form sends to
//! answers, a security (CSRF) token is issued when the form uses one, and a
//! booking widget's script is still on the page and loads.

use std::time::Instant;

use scraper::{ElementRef, Html, Selector};
use seo_db::monitoring::CheckResult;
use seo_fetch::{Fetcher, RequestOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

use crate::{down, ms};

/// Options of a `form` monitor.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormConfig {
    /// CSS selector of the form, e.g. `#contact-form`. Default: the first
    /// form that has all the fields.
    #[serde(default)]
    pub selector: Option<String>,
    /// Names of the fields the form must still have.
    #[serde(default)]
    pub fields: Vec<String>,
    /// Part of a booking widget's script address, e.g. `widget.bokun.io`:
    /// the script must be on the page and load. With only a script set, the
    /// page needs no form.
    #[serde(default)]
    pub script: Option<String>,
    /// Do not visit the form's address (it answers only to submissions).
    #[serde(default)]
    pub skip_action: bool,
}

impl FormConfig {
    /// A widget-only monitor checks the script and no form.
    fn wants_form(&self) -> bool {
        self.script.is_none() || self.selector.is_some() || !self.fields.is_empty()
    }
}

/// True when the selector is valid CSS (as the check reads it).
pub fn selector_ok(selector: &str) -> bool {
    Selector::parse(selector).is_ok()
}

/// A form as found on the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FoundForm {
    /// Where the form sends, without a fragment.
    pub action: String,
    pub method: String,
    /// Names of every named control, hidden ones included.
    pub fields: Vec<String>,
    /// `None`: the form has no security token; `Some(false)`: the token is empty.
    pub token: Option<bool>,
}

/// What the page holds, read before any further request (the parsed page
/// cannot be kept across an await).
#[derive(Debug, PartialEq)]
pub struct Inspection {
    pub form: Option<Result<FoundForm, String>>,
    /// The widget script's address, when one is configured and present.
    pub script: Option<Option<Url>>,
}

/// Reads the form and widget script from a page.
pub fn inspect(html: &str, page: &Url, cfg: &FormConfig) -> Inspection {
    let doc = Html::parse_document(html);
    let form = cfg.wants_form().then(|| find_form(&doc, page, cfg));
    let script = cfg.script.as_deref().map(|needle| {
        let needle = needle.to_ascii_lowercase();
        let sel = Selector::parse("script[src]").expect("static selector");
        doc.select(&sel)
            .filter_map(|s| s.value().attr("src"))
            .filter_map(|src| page.join(src.trim()).ok())
            .find(|u| u.as_str().to_ascii_lowercase().contains(&needle))
    });
    Inspection { form, script }
}

fn find_form(doc: &Html, page: &Url, cfg: &FormConfig) -> Result<FoundForm, String> {
    let forms_sel = Selector::parse("form").expect("static selector");
    let candidates: Vec<ElementRef> = match cfg.selector.as_deref() {
        Some(s) => {
            let sel =
                Selector::parse(s).map_err(|_| format!("the form selector {s} is not valid"))?;
            doc.select(&sel)
                .filter_map(|e| {
                    if e.value().name() == "form" {
                        Some(e)
                    } else {
                        e.select(&forms_sel).next()
                    }
                })
                .collect()
        }
        None => doc.select(&forms_sel).collect(),
    };
    if candidates.is_empty() {
        return Err("the form is no longer on the page".into());
    }
    let mut best: Option<(Vec<String>, ElementRef)> = None;
    for form in candidates {
        let names = control_names(form);
        let missing: Vec<String> = cfg
            .fields
            .iter()
            .filter(|f| !names.contains(f))
            .cloned()
            .collect();
        if missing.is_empty() {
            return read_form(form, names, page);
        }
        if best.as_ref().is_none_or(|(m, _)| missing.len() < m.len()) {
            best = Some((missing, form));
        }
    }
    let (missing, _) = best.expect("at least one candidate");
    Err(format!(
        "the form is missing {}: {}",
        if missing.len() == 1 {
            "a field"
        } else {
            "fields"
        },
        missing.join(", ")
    ))
}

fn control_names(form: ElementRef) -> Vec<String> {
    let sel = Selector::parse("input[name], select[name], textarea[name], button[name]")
        .expect("static selector");
    let mut names: Vec<String> = form
        .select(&sel)
        .filter_map(|e| e.value().attr("name"))
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    names.dedup();
    names
}

/// Hidden fields that carry anti-forgery tokens.
pub fn is_token_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("csrf")
        || n.contains("xsrf")
        || n.contains("nonce")
        || matches!(
            n.as_str(),
            "_token" | "authenticity_token" | "__requestverificationtoken"
        )
}

fn read_form(form: ElementRef, fields: Vec<String>, page: &Url) -> Result<FoundForm, String> {
    let raw = form.value().attr("action").unwrap_or("").trim();
    let mut action = if raw.is_empty() {
        page.clone()
    } else {
        page.join(raw)
            .map_err(|_| format!("the form's address {raw} is not valid"))?
    };
    action.set_fragment(None);
    if !matches!(action.scheme(), "http" | "https") {
        return Err(format!(
            "the form sends to {}: instead of a web address",
            action.scheme()
        ));
    }
    let hidden = Selector::parse("input[type=hidden][name]").expect("static selector");
    let token = form
        .select(&hidden)
        .find(|e| e.value().attr("name").is_some_and(is_token_name))
        .map(|e| !e.value().attr("value").unwrap_or("").trim().is_empty());
    let method = form
        .value()
        .attr("method")
        .map(|m| m.trim().to_ascii_lowercase())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| "get".into());
    Ok(FoundForm {
        action: action.to_string(),
        method,
        fields,
        token,
    })
}

fn same_page(a: &str, b: &Url) -> bool {
    let mut b = b.clone();
    b.set_fragment(None);
    a == b.as_str()
}

pub async fn check_form(fetcher: &Fetcher, target: &str, cfg: &FormConfig) -> CheckResult {
    let Ok(url) = Url::parse(target) else {
        return down("invalid url", None, json!({}));
    };
    let started = Instant::now();
    let opts = RequestOptions {
        max_body_bytes: Some(2 * 1024 * 1024),
        ..Default::default()
    };
    let f = match fetcher.get(&url, &opts).await {
        Ok(f) => f,
        Err(e) => {
            return down(
                format!("the page did not answer ({})", e.kind()),
                Some(ms(started.elapsed())),
                json!({"error": e.to_string()}),
            )
        }
    };
    let latency = ms(started.elapsed());
    let status = f.response.status;
    let page = f.response.url.clone();
    let mut details = json!({"page_status": status, "final_url": page.as_str()});
    let result = |error: Option<String>, details: Value| CheckResult {
        outcome: if error.is_some() { "down" } else { "up" },
        latency_ms: Some(latency),
        status_code: Some(i32::from(status)),
        error,
        details,
        fingerprint: None,
    };
    if !(200..300).contains(&status) {
        return result(Some(format!("the page answered HTTP {status}")), details);
    }
    let html = String::from_utf8_lossy(&f.response.body).into_owned();
    let found = inspect(&html, &page, cfg);

    if let Some(form) = found.form {
        let form = match form {
            Ok(form) => form,
            Err(e) => return result(Some(e), details),
        };
        details["form"] = json!(form);
        if form.token == Some(false) {
            return result(
                Some("the form's security token (CSRF) is empty".into()),
                details,
            );
        }
        if !cfg.skip_action && !same_page(&form.action, &page) {
            let action = Url::parse(&form.action).expect("read_form gives a valid URL");
            let small = RequestOptions {
                max_body_bytes: Some(64 * 1024),
                ..Default::default()
            };
            match fetcher.get(&action, &small).await {
                Err(e) => {
                    return result(
                        Some(format!(
                            "the address the form sends to did not answer ({})",
                            e.kind()
                        )),
                        details,
                    )
                }
                Ok(a) => {
                    let s = a.response.status;
                    details["action_status"] = json!(s);
                    if matches!(s, 404 | 410) {
                        return result(
                            Some(format!(
                                "the form sends to an address that no longer exists (HTTP {s})"
                            )),
                            details,
                        );
                    }
                    if s >= 500 {
                        return result(
                            Some(format!("the address the form sends to fails (HTTP {s})")),
                            details,
                        );
                    }
                }
            }
        }
    }

    if let Some(script) = found.script {
        let needle = cfg.script.clone().unwrap_or_default();
        let Some(src) = script else {
            return result(
                Some(format!(
                    "the booking widget script ({needle}) is no longer on the page"
                )),
                details,
            );
        };
        details["script_url"] = json!(src.as_str());
        let opts = RequestOptions {
            max_body_bytes: Some(4 * 1024 * 1024),
            ..Default::default()
        };
        match fetcher.get(&src, &opts).await {
            Err(e) => {
                return result(
                    Some(format!(
                        "the booking widget script did not load ({})",
                        e.kind()
                    )),
                    details,
                )
            }
            Ok(s) => {
                let code = s.response.status;
                details["script_status"] = json!(code);
                if !(200..300).contains(&code) {
                    return result(
                        Some(format!(
                            "the booking widget script did not load (HTTP {code})"
                        )),
                        details,
                    );
                }
            }
        }
    }
    result(None, details)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Url {
        Url::parse("https://example.com/contact/").expect("url")
    }

    const HTML: &str = r##"<html><body>
        <form role="search" action="/"><input name="s"></form>
        <form id="enquiry" action="/send#sent" method="POST">
          <input type="hidden" name="_token" value="abc123">
          <input name="your-name"><input type="email" name="your-email">
          <textarea name="message"></textarea><button type="submit">Send</button>
        </form>
        <script src="https://widget.bokun.io/assets/loader.js?ver=2"></script>
    </body></html>"##;

    fn cfg(selector: Option<&str>, fields: &[&str]) -> FormConfig {
        FormConfig {
            selector: selector.map(str::to_string),
            fields: fields.iter().map(|f| f.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn finds_the_form_by_fields_or_selector() {
        let by_fields = inspect(HTML, &page(), &cfg(None, &["your-name", "message"]));
        let form = by_fields.form.expect("checked").expect("found");
        assert_eq!(form.action, "https://example.com/send");
        assert_eq!(form.method, "post");
        assert_eq!(form.token, Some(true));
        assert!(form.fields.contains(&"your-email".to_string()));

        let by_id = inspect(HTML, &page(), &cfg(Some("#enquiry"), &[]));
        assert_eq!(
            by_id.form.expect("checked").expect("found").action,
            "https://example.com/send"
        );
        assert!(by_id.script.is_none(), "no script configured");
    }

    #[test]
    fn reports_what_is_missing() {
        let gone = inspect(HTML, &page(), &cfg(Some("#quote"), &[]));
        assert_eq!(
            gone.form,
            Some(Err("the form is no longer on the page".into()))
        );

        let field = inspect(HTML, &page(), &cfg(None, &["your-name", "phone"]));
        assert_eq!(
            field.form,
            Some(Err("the form is missing a field: phone".into()))
        );

        let bad = inspect(HTML, &page(), &cfg(Some("#["), &[]));
        assert!(matches!(bad.form, Some(Err(e)) if e.contains("not valid")));
        assert!(!selector_ok("#["));
        assert!(selector_ok("form#enquiry"));
    }

    #[test]
    fn empty_token_and_odd_actions() {
        let empty = r#"<form action="mailto:a@b.c"><input type="hidden" name="_wpnonce" value=""><input name="x"></form>"#;
        let r = inspect(empty, &page(), &cfg(None, &["x"]));
        assert_eq!(
            r.form,
            Some(Err(
                "the form sends to mailto: instead of a web address".into()
            ))
        );

        let no_action = r#"<form><input type="hidden" name="csrfmiddlewaretoken" value=" "><input name="x"></form>"#;
        let form = inspect(no_action, &page(), &cfg(None, &[]))
            .form
            .expect("checked")
            .expect("found");
        assert_eq!(form.action, "https://example.com/contact/");
        assert_eq!(form.method, "get");
        assert_eq!(form.token, Some(false));
    }

    #[test]
    fn widget_only_monitors_need_no_form() {
        let c = FormConfig {
            script: Some("Widget.Bokun.io".into()),
            ..Default::default()
        };
        let r = inspect(HTML, &page(), &c);
        assert!(r.form.is_none());
        assert_eq!(
            r.script
                .expect("checked")
                .map(|u| u.host_str().unwrap_or("").to_string()),
            Some("widget.bokun.io".into())
        );
        let missing = inspect("<p>no widget</p>", &page(), &c);
        assert_eq!(missing.script, Some(None));
    }
}
