//! AI Answer Readiness, phase 2 (content checks) on synthetic fixtures.
//! Nothing here touches the network.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;

use seo_audit::answer_readiness::{self as ar, CrawlFacts, Input, RobotsInput};
use seo_audit::{audit, Dataset, LinkInput, PageInput, SiteInput};
use seo_crawler::html::extract;
use serde_json::{json, Value};
use uuid::Uuid;

const BASE: &str = "https://www.fixture-safaris.example";

fn page(path: &str, head: &str, body: &str) -> PageInput {
    page_lang(path, "en", head, body)
}

fn page_lang(path: &str, lang: &str, head: &str, body: &str) -> PageInput {
    let html = format!(
        "<html lang=\"{lang}\"><head><title>{path}</title>{head}</head><body>{body}</body></html>"
    );
    PageInput {
        page_id: Uuid::now_v7(),
        crawl_page_id: Uuid::now_v7(),
        url: format!("{BASE}{path}"),
        state: "done".into(),
        depth: 1,
        status: Some(200),
        final_url: Some(format!("{BASE}{path}")),
        content_type: Some("text/html".into()),
        headers: HashMap::new(),
        html: Some(extract(&html, "seointelligencebot")),
        canonical_abs: Some(format!("{BASE}{path}")),
        content_hash: Some(format!("hash{path}")),
        fetched_at: Some("2026-12-14T09:00:00Z".into()),
        ..Default::default()
    }
}

fn words(n: usize) -> String {
    (0..n).map(|i| format!("word{i} ")).collect()
}

fn run(pages: Vec<PageInput>) -> Value {
    let ds = Dataset {
        site: SiteInput {
            start_url: format!("{BASE}/"),
            robots_status: "fetched".into(),
            complete: true,
            ..Default::default()
        },
        pages,
        links: Vec::<LinkInput>::new(),
        resources: vec![],
    };
    let issues = audit(&ds).issues;
    let stats = json!({});
    ar::analyse(&Input {
        ds: &ds,
        issues: &issues,
        robots: RobotsInput {
            status: Some("fetched"),
            body: Some("User-agent: *\nAllow: /\n"),
            url: Some("https://www.fixture-safaris.example/robots.txt"),
            fetched_at: Some("2026-12-14T08:50:01Z"),
        },
        crawl: CrawlFacts {
            crawl_id: Some(Uuid::now_v7()),
            started_at: Some("2026-12-14T08:50:00Z".into()),
            finished_at: Some("2026-12-14T09:05:00Z".into()),
            stop_reason: None,
            stats: Some(&stats),
            max_pages: Some(500),
        },
        agents: &[],
        now: "2026-12-14T09:06:00Z",
    })
}

fn check<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("check {id} missing"))
}

fn text(c: &Value) -> String {
    format!("{} {}", c["summary"], c["suggested_action"]).to_lowercase()
}

fn plain_site() -> Vec<PageInput> {
    vec![
        page(
            "/",
            "",
            &format!("<main><h1>Welcome</h1><p>{}</p></main>", words(120)),
        ),
        page(
            "/about-us",
            "",
            &format!("<main><h1>About us</h1><p>{}</p></main>", words(80)),
        ),
    ]
}

#[test]
fn phase_two_checks_are_listed_and_version_is_two() {
    let v = run(plain_site());
    assert_eq!(v["version"], 2);
    for id in [
        "question_answers",
        "business_author",
        "freshness",
        "structured_data_contents",
        "practical_info",
        "sources",
        "multilingual",
    ] {
        let c = check(&v, id);
        assert!(c["summary"].as_str().is_some_and(|s| !s.is_empty()), "{id}");
        assert!(c.get("score").is_none(), "{id} must have no score");
    }
}

#[test]
fn question_headings_with_and_without_answers() {
    // No questions at all: fine, not a problem.
    let v = run(plain_site());
    let q = check(&v, "question_answers");
    assert_eq!(q["status"], "not_applicable");
    assert!(text(q).contains("that is fine"));

    let faq = page(
        "/faq",
        "",
        r#"<main><h1>Questions</h1>
        <h2>How much does a safari cost?</h2>
        <p>Most private safaris cost between 250 and 600 US dollars per person per day, depending on the season.</p>
        <h2>Is Zanzibar safe for families?</h2>
        <h2>When to visit Tanzania</h2><p>June to October.</p></main>"#,
    );
    let v = run(vec![faq]);
    let q = check(&v, "question_answers");
    assert_eq!(q["status"], "needs_review");
    assert_eq!(q["confidence"], "heuristic");
    let e = &q["evidence"];
    // "When to visit" is a topic, not a question.
    assert_eq!(e["questions"], 2);
    assert_eq!(e["answered_right_below"], 1);
    assert_eq!(e["no_text_below"], 1);
    assert_eq!(
        e["unanswered_examples"][0]["question"],
        "Is Zanzibar safe for families?"
    );
    assert!(e["answered_examples"][0]["answer_excerpt"]
        .as_str()
        .unwrap()
        .starts_with("Most private safaris"));
    assert!(e["not_checked"].as_str().unwrap().contains("accurate"));
}

#[test]
fn missing_author_details_never_claim_the_site_has_no_expert() {
    let blog = |p: &str| {
        page(
            p,
            "",
            &format!(
                "<main><article><h1>Guide</h1><p>{}</p></article></main>",
                words(200)
            ),
        )
    };
    let v = run(vec![
        blog("/blog/best-time"),
        blog("/blog/packing"),
        page("/", "", &format!("<main><p>{}</p></main>", words(100))),
    ]);
    let b = check(&v, "business_author");
    let t = text(b);
    assert_eq!(b["evidence"]["article_like_pages"], 2);
    assert_eq!(b["evidence"]["articles_with_author"], 0);
    assert!(t.contains("says nothing about who wrote"), "{t}");
    assert!(t.contains("not found in the pages checked") || t.contains("in the pages checked"));
    assert!(t.contains("does not mean it does not exist"), "{t}");
    for bad in [
        "no expert",
        "not an expert",
        "has no author",
        "untrustworthy",
        "low quality",
    ] {
        assert!(!t.contains(bad), "{bad} in {t}");
    }
    assert!(b["evidence"]["not_checked"]
        .as_str()
        .unwrap()
        .contains("never checked or inferred"));

    // Name and contact present: passed, authors still not required.
    let ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"TravelAgency","name":"Fixture Safaris","telephone":"+255 700 000 000"}</script>"#;
    let v = run(vec![
        page("/", ld, &format!("<main><p>Fixture Safaris {}</p></main><footer><a href=\"tel:+255700000000\">Call</a></footer>", words(100))),
        blog("/blog/packing"),
    ]);
    let b = check(&v, "business_author");
    assert_eq!(b["status"], "passed");
    assert_eq!(
        b["evidence"]["business_names"][0]["name"],
        "Fixture Safaris"
    );
    assert_eq!(b["evidence"]["phone_link_pages"], 1);
}

#[test]
fn dates_are_reported_as_written_and_only_contradictions_flagged() {
    // No dates anywhere: not a sign of outdated content.
    let v = run(plain_site());
    let f = check(&v, "freshness");
    assert_eq!(f["status"], "not_applicable");
    assert!(text(f).contains("does not mean the content is outdated"));

    let good = page(
        "/blog/serengeti",
        r#"<meta property="article:published_time" content="2026-01-10"><meta property="article:modified_time" content="2026-03-02">"#,
        &format!(
            "<main><article><p>Park fees change every year. {}</p></article></main>",
            words(100)
        ),
    );
    let v = run(vec![good]);
    let f = check(&v, "freshness");
    assert_eq!(f["status"], "passed");
    assert_eq!(f["evidence"]["pages_with_published_date"], 1);
    assert_eq!(f["evidence"]["pages_with_updated_date"], 1);
    // Time-sensitive content gets a periodic-review suggestion.
    assert_eq!(f["evidence"]["time_sensitive_pages"], 1);
    assert!(text(f).contains("review them periodically"));
    // The crawl date is reported separately from page dates.
    assert_eq!(f["evidence"]["crawl_date"], "2026-12-14");
    assert_eq!(
        f["evidence"]["dated_examples"][0]["crawled_at"],
        "2026-12-14T09:00:00Z"
    );

    let bad = page(
        "/blog/ngorongoro",
        r#"<meta property="article:published_time" content="2026-05-01"><meta property="article:modified_time" content="2026-02-01">"#,
        &format!(
            "<main><p>Last updated: 3 March 2027. {}</p></main>",
            words(100)
        ),
    );
    let v = run(vec![bad]);
    let f = check(&v, "freshness");
    assert_eq!(f["status"], "needs_review");
    let problems = f["evidence"]["problems"][0]["problems"].to_string();
    assert!(problems.contains("before the published date"), "{problems}");
    assert!(problems.contains("later than the crawl"), "{problems}");
}

#[test]
fn json_ld_values_are_compared_with_the_visible_text() {
    let faq_ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"FAQPage","mainEntity":[
        {"@type":"Question","name":"Do I need a visa?","acceptedAnswer":{"@type":"Answer","text":"Most visitors do."}},
        {"@type":"Question","name":"Can I pay by card?","acceptedAnswer":{"@type":"Answer","text":"Yes."}}]}</script>
        <script type="application/ld+json">{ broken</script>"#;
    let trip_ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"TouristTrip","name":"5-day safari","offers":{"@type":"Offer","price":"2450","priceCurrency":"USD"}}</script>"#;
    let v = run(vec![
        page(
            "/faq",
            faq_ld,
            &format!(
                "<main><h2>Do I need a visa?</h2><p>Most visitors do. {}</p></main>",
                words(80)
            ),
        ),
        page(
            "/tours/five-day",
            trip_ld,
            &format!(
                "<main><h1>5-day safari</h1><p>From $1,990 per person. {}</p></main>",
                words(80)
            ),
        ),
    ]);
    let s = check(&v, "structured_data_contents");
    assert_eq!(s["status"], "needs_review");
    let e = &s["evidence"];
    assert_eq!(e["faq_questions"], 2);
    assert_eq!(e["faq_questions_not_visible"], 1);
    assert_eq!(e["faq_examples"][0]["question"], "Can I pay by card?");
    assert_eq!(e["prices_not_visible"], 1);
    assert_eq!(e["price_examples"][0]["price"], "2450");
    assert!(e["scope"].as_str().unwrap().contains("were not checked"));
    let t = text(s);
    assert!(!t.contains("rich result") || t.contains("never"), "{t}");
    // The broken block still shows up in the phase 1 validity check.
    assert_eq!(check(&v, "structured_data")["status"], "needs_review");

    // Matching values: passed. A price written with a thousands separator
    // matches the plain JSON-LD number.
    let v = run(vec![page(
        "/tours/five-day",
        trip_ld,
        &format!(
            "<main><h1>5-day safari</h1><p>From US$ 2,450 per person. {}</p></main>",
            words(80)
        ),
    )]);
    assert_eq!(check(&v, "structured_data_contents")["status"], "passed");
}

#[test]
fn tour_facts_are_suggestions_and_non_tour_sites_are_not_applicable() {
    let v = run(plain_site());
    let t = check(&v, "practical_info");
    assert_eq!(t["status"], "not_applicable");

    // A tour page without a price: reported, but the status stays passed.
    let tour = page(
        "/tours/kilimanjaro-machame",
        "",
        &format!(
            r#"<main><h1>7-day Machame route</h1><p>{}</p>
            <h2>Day 1: Machame Gate</h2><p>Walk.</p><h2>Day 2: Shira</h2><p>Walk.</p>
            <h3>Included</h3><ul><li>Park fees</li></ul><h3>Not included</h3><ul><li>Flights</li></ul>
            <a href="/enquire">Enquire now</a></main>"#,
            words(150)
        ),
    );
    let v = run(vec![tour]);
    let t = check(&v, "practical_info");
    assert_eq!(t["status"], "passed");
    let e = &t["evidence"];
    assert_eq!(e["tour_pages"], 1);
    assert_eq!(e["found"]["duration"], 1);
    assert_eq!(e["found"]["itinerary"], 1);
    assert_eq!(e["found"]["inclusions"], 1);
    assert_eq!(e["found"]["exclusions"], 1);
    assert_eq!(e["found"]["book_or_ask"], 1);
    assert!(e["found"].get("price").is_none());
    assert_eq!(
        e["missing_examples"]["price"][0],
        format!("{BASE}/tours/kilimanjaro-machame")
    );
    assert!(e["examples"][0]["prices"].as_array().unwrap().is_empty());
    assert!(text(t).contains("suggestions, not requirements"));

    // A zero price or template output: flagged for a manual look, as written.
    let broken = page(
        "/tours/zanzibar-beach",
        "",
        &format!(
            "<main><h1>Zanzibar</h1><p>Price: $0 per person. Total {{{{ price }}}}. {}</p></main>",
            words(100)
        ),
    );
    let v = run(vec![broken]);
    let t = check(&v, "practical_info");
    assert_eq!(t["status"], "needs_review");
    let p = t["evidence"]["formatting_to_review"][0]["problems"].to_string();
    assert!(p.contains("$0") && p.contains("{{"), "{p}");

    // The /tours/ listing page itself is not a tour page.
    let v = run(vec![page(
        "/tours/",
        "",
        &format!("<main><p>{}</p></main>", words(100)),
    )]);
    assert_eq!(check(&v, "practical_info")["status"], "not_applicable");
}

#[test]
fn outside_sources_count_only_from_the_main_content() {
    let article = |p: &str, extra: &str| {
        page(
            p,
            "",
            &format!(
                "<header><nav><a href=\"/\">Home</a></nav></header><main><article><p>{}</p>{extra}</article></main>\
                 <footer><a href=\"https://www.tanzaniaparks.go.tz/\">Parks</a><a href=\"https://facebook.com/x\">FB</a></footer>",
                words(150)
            ),
        )
    };
    // Outside links only in the footer: three articles, none cite anything.
    let v = run(vec![
        article("/blog/a", ""),
        article("/blog/b", "<a href=\"https://instagram.com/x\">IG</a>"),
        article("/blog/c", ""),
    ]);
    let s = check(&v, "sources");
    assert_eq!(s["status"], "needs_review");
    assert!(text(s).contains("a suggestion only"));
    assert!(s["evidence"]["not_checked"]
        .as_str()
        .unwrap()
        .contains("more links is not better"));

    // One article links an official source from its text: passed.
    let v = run(vec![
        article(
            "/blog/a",
            "<p>See the <a href=\"https://www.tanzaniaparks.go.tz/fees\">official fees</a>.</p>",
        ),
        article("/blog/b", ""),
        article("/blog/c", ""),
    ]);
    let s = check(&v, "sources");
    assert_eq!(s["status"], "passed");
    assert_eq!(s["evidence"]["pages_linking_out"], 1);

    // Fewer than three articles and none cite: nothing to suggest.
    let v = run(vec![article("/blog/a", "")]);
    assert_eq!(check(&v, "sources")["status"], "not_applicable");
}

#[test]
fn multilingual_pages_with_valid_and_invalid_annotations() {
    let v = run(plain_site());
    assert_eq!(check(&v, "multilingual")["status"], "not_applicable");

    let alt = |en: &str, de: &str| {
        format!(
            r#"<link rel="alternate" hreflang="en" href="{BASE}{en}"><link rel="alternate" hreflang="de" href="{BASE}{de}">"#
        )
    };
    let body = format!("<main><p>Serengeti Fixture Lodge {}</p></main>", words(100));
    let v = run(vec![
        page_lang("/en/safari", "en", &alt("/en/safari", "/de/safari"), &body),
        page_lang("/de/safari", "de", &alt("/en/safari", "/de/safari"), &body),
    ]);
    let m = check(&v, "multilingual");
    assert_eq!(m["evidence"]["languages"]["en"], 1);
    assert_eq!(m["evidence"]["languages"]["de"], 1);
    assert_eq!(m["evidence"]["lang_differs_from_own_hreflang"], 0);
    // The same lodge name in both languages is never a translation error.
    assert!(m["evidence"]["not_checked"]
        .as_str()
        .unwrap()
        .contains("not flagged"));

    // A German page that says lang="en".
    let v = run(vec![
        page_lang("/en/safari", "en", &alt("/en/safari", "/de/safari"), &body),
        page_lang("/de/safari", "en", &alt("/en/safari", "/de/safari"), &body),
    ]);
    let m = check(&v, "multilingual");
    assert_eq!(m["status"], "needs_review");
    assert_eq!(m["evidence"]["lang_differs_from_own_hreflang"], 1);
    assert_eq!(
        m["evidence"]["mismatch_examples"][0]["hreflang_for_this_page"],
        "de"
    );
}

#[test]
fn pages_stored_by_an_older_reader_are_not_judged() {
    let mut pages = plain_site();
    for p in &mut pages {
        if let Some(h) = p.html.as_mut() {
            h.parser_version = 0;
            h.questions.clear();
        }
    }
    let v = run(pages);
    for id in [
        "question_answers",
        "business_author",
        "structured_data_contents",
        "sources",
    ] {
        let c = check(&v, id);
        assert_eq!(c["status"], "not_checked", "{id}");
        assert_eq!(c["evidence"]["older_parser_pages"], 2, "{id}");
        assert!(text(c).contains("run a new check"), "{id}");
    }
}

#[test]
fn content_checks_add_no_seo_findings() {
    let pages = || {
        vec![page(
            "/tours/zanzibar-beach",
            "",
            &format!(
                "<main><h2>Is it safe?</h2><p>Price: $0. {}</p></main>",
                words(100)
            ),
        )]
    };
    let ds = Dataset {
        site: SiteInput {
            start_url: format!("{BASE}/"),
            complete: true,
            ..Default::default()
        },
        pages: pages(),
        links: vec![],
        resources: vec![],
    };
    let ids: Vec<&str> = audit(&ds).issues.iter().map(|i| i.rule_id).collect();
    for id in ids {
        assert!(
            ![
                "question",
                "freshness",
                "practical",
                "sources",
                "multilingual"
            ]
            .iter()
            .any(|w| id.contains(w)),
            "{id}"
        );
    }
    // The readiness result is still produced next to them.
    let v = run(pages());
    assert_eq!(check(&v, "practical_info")["status"], "needs_review");
}

#[test]
fn a_portfolio_names_its_own_site_first_not_its_clients() {
    // A web designer's portfolio: every page carries JSON-LD for client
    // organizations (with a client's telephone), and og:site_name names the
    // designer.
    let head = r#"<meta property="og:site_name" content="Pastory Joseph">
        <script type="application/ld+json">{"@context":"https://schema.org","@type":"CollectionPage","hasPart":[
          {"@type":"CreativeWork","name":"Safari site","about":{"@type":"Organization","name":"Emnel Adventures","telephone":"+255 700 111 222"}},
          {"@type":"CreativeWork","name":"Tour site","about":{"@type":"Organization","name":"Key2Africa Safaris"}}]}</script>"#;
    let body = format!(
        "<main><p>Pastory Joseph builds websites. Work: Emnel Adventures, Key2Africa Safaris. {}</p></main>",
        words(100)
    );
    let v = run(vec![
        page("/", head, &body),
        page("/work/", head, &body),
        page("/about/", head, &body),
    ]);
    let b = check(&v, "business_author");
    let names = &b["evidence"]["business_names"];
    assert_eq!(names[0]["name"], "Pastory Joseph", "{names:#}");
    assert_eq!(names[0]["likely_site_name"], true);
    assert_eq!(names[0]["on_start_page"], true);
    assert_eq!(names[0]["pages"], 3);
    assert_eq!(names[1]["likely_site_name"], false);
    let t = b["summary"].as_str().unwrap();
    assert!(
        t.starts_with("Site name \u{201c}Pastory Joseph\u{201d} found in og:site_name"),
        "{t}"
    );
    assert!(t.contains("2 other organization name(s) also appear in the structured data, for example clients or partners; they are listed"), "{t}");
    // The client's telephone is not counted as the site's own.
    assert!(
        b["evidence"]["identity_fields"].get("telephone").is_none(),
        "{b:#}"
    );
    assert!(!t.contains("contact details also in JSON-LD"), "{t}");
}
