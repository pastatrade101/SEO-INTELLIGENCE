//! AI Answer Readiness (phase 1) on synthetic fixtures. Nothing here touches
//! the network.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;

use seo_audit::answer_readiness::{self as ar, CrawlFacts, Input, RobotsInput};
use seo_audit::{audit, Dataset, LinkInput, PageInput, SiteInput};
use seo_crawler::html::extract;
use serde_json::{json, Value};
use uuid::Uuid;

const BASE: &str = "https://www.fixture-safaris.example";

const ROBOTS: &str = "User-agent: *\nAllow: /\nDisallow: /admin\n\n\
User-agent: OAI-SearchBot\nUser-agent: Claude-SearchBot\nUser-agent: PerplexityBot\nAllow: /\n\n\
User-agent: GPTBot\nUser-agent: ClaudeBot\nUser-agent: Google-Extended\nUser-agent: CCBot\nDisallow: /\n\n\
User-agent: Bingbot\nDisallow: /tours/private\n";

fn page(path: &str, body: &str) -> PageInput {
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
        html: Some(extract(body, "seointelligencebot")),
        canonical_abs: Some(format!("{BASE}{path}")),
        content_hash: Some(format!("hash{path}")),
        fetched_at: Some("2026-12-14T09:00:00Z".into()),
        ..Default::default()
    }
}

fn words(n: usize) -> String {
    (0..n).map(|i| format!("word{i} ")).collect()
}

fn site() -> (Vec<PageInput>, Vec<LinkInput>) {
    let ld = r#"<script type="application/ld+json">{"@context":"https://schema.org","@type":"TravelAgency","name":"Fixture Safaris"}</script>"#;
    let home = page(
        "/",
        &format!("<html><head><title>Fixture Safaris</title>{ld}</head><body><h1>Safaris in Tanzania</h1><p>{}</p></body></html>", words(120)),
    );
    let about = page(
        "/about-us",
        &format!(
            "<html><head><title>About</title></head><body><h1>About us</h1><p>{}</p></body></html>",
            words(80)
        ),
    );
    let contact = page(
        "/contact",
        &format!("<html><head><title>Contact</title></head><body><h1>Contact</h1><p>{}</p></body></html>", words(60)),
    );
    let tour = page(
        "/tours/serengeti",
        &format!("<html><head><title>Serengeti</title><script type=\"application/ld+json\">{{ broken</script></head><body><h1>Serengeti</h1><p>{}</p></body></html>", words(200)),
    );
    let private = page(
        "/tours/private",
        &format!("<html><head><title>Private</title></head><body><h1>Private tour</h1><p>{}</p></body></html>", words(90)),
    );
    let link = |from: &PageInput, to: &PageInput, text: &str| LinkInput {
        from: from.page_id,
        to_url: to.url.clone(),
        to_page: Some(to.page_id),
        kind: "link".into(),
        internal: true,
        nofollow: false,
        anchor: Some(text.into()),
    };
    let links = vec![
        link(&home, &about, "About us"),
        link(&tour, &about, "About us"),
        link(&home, &contact, "Get in touch"),
        link(&home, &tour, "Serengeti"),
    ];
    (vec![home, about, contact, tour, private], links)
}

fn dataset(pages: Vec<PageInput>, links: Vec<LinkInput>, complete: bool) -> Dataset {
    Dataset {
        site: SiteInput {
            start_url: format!("{BASE}/"),
            robots_status: "fetched".into(),
            complete,
            ..Default::default()
        },
        pages,
        links,
        resources: vec![],
    }
}

fn run(ds: &Dataset, robots: RobotsInput<'_>, stop: Option<&str>, agents: &[String]) -> Value {
    let issues = audit(ds).issues;
    let stats = json!({"render_page_limit": 20});
    ar::analyse(&Input {
        ds,
        issues: &issues,
        robots,
        crawl: CrawlFacts {
            crawl_id: Some(Uuid::now_v7()),
            started_at: Some("2026-12-14T08:50:00Z".into()),
            finished_at: Some("2026-12-14T09:05:00Z".into()),
            stop_reason: stop,
            stats: Some(&stats),
            max_pages: Some(500),
        },
        agents,
        now: "2026-12-14T09:06:00Z",
    })
}

fn saved(body: &str) -> RobotsInput<'_> {
    RobotsInput {
        status: Some("fetched"),
        body: Some(body),
        url: Some("https://www.fixture-safaris.example/robots.txt"),
        fetched_at: Some("2026-12-14T08:50:01Z"),
    }
}

fn check<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("check {id} missing"))
}

fn agent<'a>(v: &'a Value, token: &str) -> &'a Value {
    v["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["token"] == token)
        .unwrap_or_else(|| panic!("agent {token} missing"))
}

#[test]
fn robots_rules_are_evaluated_per_user_agent_without_claiming_access() {
    let (pages, links) = site();
    let v = run(&dataset(pages, links, true), saved(ROBOTS), None, &[]);
    assert_eq!(v["version"], 2);
    assert_eq!(v["scored"], false);
    assert!(v.get("score").is_none());

    // Named group, allowed everywhere.
    let oai = agent(&v, "OAI-SearchBot");
    assert_eq!(oai["group"], "search_retrieval");
    assert_eq!(oai["robots"]["status"], "allowed");
    assert_eq!(oai["robots"]["group_match"], "named_group");
    // Falls back to the * group: allowed on the start page, /admin blocked
    // only (no crawled URL under it).
    let user = agent(&v, "Claude-User");
    assert_eq!(user["robots"]["group_match"], "star_group");
    assert_eq!(user["robots"]["status"], "allowed");
    assert!(user["note"].as_str().unwrap().contains("User-initiated"));
    // Its own group blocks one crawled URL.
    let bing = agent(&v, "Bingbot");
    assert_eq!(bing["robots"]["status"], "partly_blocked");
    assert_eq!(bing["robots"]["urls_blocked"], 1);
    assert_eq!(
        bing["robots"]["blocked_examples"][0]["rule"],
        "Disallow: /tours/private"
    );
    // Training: blocked by its own group.
    let gpt = agent(&v, "GPTBot");
    assert_eq!(gpt["group"], "training_control");
    assert_eq!(gpt["robots"]["status"], "blocked");
    assert_eq!(gpt["robots"]["start_url"]["rule"], "Disallow: /");
    let ext = agent(&v, "Google-Extended");
    assert_eq!(ext["kind"], "ai_use_control");

    // Search/retrieval and training are separate checks.
    let search = check(&v, "search_retrieval_access");
    assert_eq!(search["status"], "needs_review");
    assert!(search["summary"].as_str().unwrap().contains("Bingbot"));
    let training = check(&v, "training_controls");
    assert_eq!(training["status"], "not_applicable");
    assert!(training["summary"]
        .as_str()
        .unwrap()
        .contains("policy choice"));

    // Never a claim that a service visited or cited the site.
    let all = v.to_string().to_lowercase();
    for claim in [
        "accessed your site",
        "has cited",
        "was cited",
        "visited your site",
    ] {
        assert!(!all.contains(claim), "{claim}");
    }
    assert!(v["limitations"][0]
        .as_str()
        .unwrap()
        .contains("do not show whether any service visited, used or cited"));
}

#[test]
fn robots_states_without_saved_rules_are_not_guessed() {
    let (pages, links) = site();
    let ds = dataset(pages, links, true);
    // Older crawl: robots fetched but the text was not saved.
    let v = run(
        &ds,
        RobotsInput {
            status: Some("fetched"),
            ..Default::default()
        },
        None,
        &[],
    );
    assert_eq!(
        check(&v, "search_retrieval_access")["status"],
        "not_checked"
    );
    assert_eq!(agent(&v, "GPTBot")["robots"]["status"], "not_checked");
    // No robots.txt (4xx): nothing restricts any agent.
    let v = run(
        &ds,
        RobotsInput {
            status: Some("missing"),
            ..Default::default()
        },
        None,
        &[],
    );
    assert_eq!(check(&v, "search_retrieval_access")["status"], "passed");
    assert_eq!(agent(&v, "ClaudeBot")["robots"]["status"], "allowed");
    // robots.txt failing: not evaluated, and the RFC 9309 rule is stated.
    let v = run(
        &ds,
        RobotsInput {
            status: Some("unavailable"),
            ..Default::default()
        },
        None,
        &[],
    );
    assert_eq!(
        check(&v, "search_retrieval_access")["status"],
        "not_checked"
    );
    assert!(agent(&v, "GPTBot")["robots"]["statement"]
        .as_str()
        .unwrap()
        .contains("RFC 9309"));
}

#[test]
fn configured_user_agents_replace_the_built_in_list() {
    let (pages, links) = site();
    let agents = vec![
        "GPTBot".to_string(),
        "ExampleAnswerBot".to_string(),
        "gptbot".to_string(),
    ];
    let v = run(&dataset(pages, links, true), saved(ROBOTS), None, &agents);
    let list = v["agents"].as_array().unwrap();
    assert_eq!(list.len(), 2, "duplicates are dropped");
    let custom = agent(&v, "ExampleAnswerBot");
    assert_eq!(custom["kind"], "unknown");
    assert_eq!(custom["robots"]["group_match"], "star_group");
    assert!(custom["description"].is_null());
}

#[test]
fn page_checks_report_structured_data_about_contact_and_existing_findings() {
    let (pages, links) = site();
    let v = run(&dataset(pages, links, true), saved(ROBOTS), None, &[]);

    let sd = check(&v, "structured_data");
    assert_eq!(sd["status"], "needs_review", "one block does not parse");
    assert_eq!(sd["evidence"]["pages_with_invalid_block"], 1);
    assert_eq!(sd["evidence"]["types"][0]["type"], "TravelAgency");
    assert_eq!(sd["evidence"]["identity_types_found"][0], "TravelAgency");
    assert!(sd["evidence"]["scope"]
        .as_str()
        .unwrap()
        .contains("were not checked"));
    assert!(sd["related_findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["rule"] == "structured_data.invalid"));

    let ac = check(&v, "about_contact");
    assert_eq!(ac["status"], "passed");
    assert_eq!(ac["confidence"], "heuristic");
    assert_eq!(ac["evidence"]["about"]["linked_from_pages"], 2);
    assert_eq!(ac["evidence"]["about"]["linked_from_start_page"], true);
    assert_eq!(ac["evidence"]["contact"]["link_text"], "Get in touch");

    let raw = check(&v, "raw_html_content");
    assert_eq!(raw["status"], "passed");
    assert_eq!(raw["method"], "raw_html", "no render was performed");

    let guard = check(&v, "empty_page_guard");
    assert_eq!(guard["status"], "passed");

    let llms = check(&v, "llms_txt");
    assert_eq!(llms["status"], "not_applicable");
    assert_eq!(llms["evidence"]["requested"], false);

    let counts = &v["counts"];
    let total: u64 = ["passed", "needs_review", "not_checked", "not_applicable"]
        .iter()
        .map(|k| counts[k].as_u64().unwrap())
        .sum();
    assert_eq!(total as usize, v["checks"].as_array().unwrap().len());
    for c in v["checks"].as_array().unwrap() {
        assert!(c["observed_at"].is_string(), "{}", c["id"]);
        assert!(c["method"].is_string(), "{}", c["id"]);
        assert!(c["suggested_action"].is_string(), "{}", c["id"]);
    }
}

#[test]
fn a_partial_crawl_says_what_it_could_not_check() {
    let (mut pages, links) = site();
    // The Contact link exists only on a page the crawl never reached.
    pages.retain(|p| !p.url.ends_with("/contact"));
    let mut failed = page("/tours/ngorongoro", "<html></html>");
    failed.status = Some(503);
    failed.html = None;
    pages.push(failed);
    let queued = PageInput {
        page_id: Uuid::now_v7(),
        url: format!("{BASE}/blog"),
        state: "queued".into(),
        ..Default::default()
    };
    pages.push(queued);
    let links: Vec<LinkInput> = links
        .into_iter()
        .filter(|l| !l.to_url.ends_with("/contact"))
        .collect();
    let v = run(
        &dataset(pages, links, false),
        saved(ROBOTS),
        Some("page_budget"),
        &[],
    );
    assert_eq!(v["crawl"]["complete"], false);
    assert_eq!(v["crawl"]["stop_reason"], "page_budget");
    assert_eq!(v["crawl"]["urls_not_fetched"], 1);
    assert_eq!(v["crawl"]["pages_not_readable"], 1);
    assert!(v["crawl"]["completeness_note"]
        .as_str()
        .unwrap()
        .contains("partial"));
    let ac = check(&v, "about_contact");
    assert_eq!(ac["status"], "needs_review");
    assert!(ac["summary"]
        .as_str()
        .unwrap()
        .contains("on the pages checked (the crawl was partial)"));
    assert_eq!(check(&v, "raw_html_content")["not_rechecked"], 1);
    assert!(v["limitations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l.as_str().unwrap().contains("partial")));
}
