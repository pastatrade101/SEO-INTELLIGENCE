//! The audit on a small synthetic site with known problems.

use std::collections::HashMap;

use seo_audit::{audit, Dataset, Hop, LinkInput, PageInput, PreviousState, SiteInput};
use seo_crawler::html::{content_hash, extract, simhash};
use uuid::Uuid;

const BASE: &str = "https://shop.fixture-seo.net";

struct Site {
    pages: Vec<PageInput>,
    links: Vec<LinkInput>,
}

impl Site {
    fn add(&mut self, path: &str, depth: u32, status: u16, html: Option<&str>) -> Uuid {
        let id = Uuid::now_v7();
        let data = html.map(|h| extract(h, "seointelligencebot"));
        let canonical_abs = data
            .as_ref()
            .and_then(|d| d.canonicals.first().cloned())
            .map(|c| {
                url::Url::parse(&format!("{BASE}{path}"))
                    .expect("url")
                    .join(&c)
                    .expect("join")
                    .to_string()
            });
        self.pages.push(PageInput {
            page_id: id,
            crawl_page_id: Uuid::now_v7(),
            url: format!("{BASE}{path}"),
            state: "done".into(),
            depth,
            status: Some(status),
            final_url: Some(format!("{BASE}{path}")),
            content_type: Some("text/html".into()),
            headers: HashMap::new(),
            content_hash: data.as_ref().map(|d| content_hash(&d.text)),
            simhash: data.as_ref().and_then(|d| simhash(&d.text)),
            html: data,
            canonical_abs,
            ..Default::default()
        });
        id
    }
    fn link(&mut self, from: Uuid, to: Uuid, anchor: &str) {
        let to_url = self
            .pages
            .iter()
            .find(|p| p.page_id == to)
            .expect("page")
            .url
            .clone();
        self.links.push(LinkInput {
            from,
            to_url,
            to_page: Some(to),
            kind: "link".into(),
            internal: true,
            nofollow: false,
            anchor: Some(anchor.into()),
        });
    }
}

fn page(title: &str, h1: &str, body: &str, extra_head: &str) -> String {
    format!(
        r#"<html lang="en"><head><title>{title}</title><meta name="description" content="About {title}">
<meta name="viewport" content="width=device-width, initial-scale=1">{extra_head}</head>
<body><h1>{h1}</h1><p>{body}</p></body></html>"#
    )
}

fn filler(topic: &str) -> String {
    (0..40)
        .map(|i| format!("{topic} detail number {i} explained for travellers."))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn detects_known_problems_and_suggests_links() {
    let mut s = Site {
        pages: vec![],
        links: vec![],
    };
    let home = s.add(
        "/",
        0,
        200,
        Some(&page(
            "Acme Safaris",
            "Acme Safaris",
            &format!("Welcome. {}", filler("home")),
            "",
        )),
    );
    let tours = s.add(
        "/tours",
        1,
        200,
        Some(&page(
            "Serengeti Migration Tours | Acme",
            "Serengeti migration tours",
            &filler("migration"),
            "",
        )),
    );
    // Mentions the zanzibar target's phrase without linking to it.
    let guide = s.add(
        "/guide",
        1,
        200,
        Some(&page(
            "Travel guide | Acme",
            "Travel guide",
            &format!(
                "Many visitors combine a safari with zanzibar beach holidays after the trip. {}",
                filler("guide")
            ),
            "",
        )),
    );
    let zanzibar = s.add(
        "/zanzibar",
        2,
        200,
        Some(&page(
            "Zanzibar beach holidays | Acme",
            "Zanzibar beach holidays",
            &filler("zanzibar"),
            "",
        )),
    );
    let dup_a = s.add(
        "/dup-a",
        1,
        200,
        Some(&page("Same title", "Dup A", &filler("duplicate"), "")),
    );
    let dup_b = s.add(
        "/dup-b",
        1,
        200,
        Some(&page("Same title", "Dup B", &filler("duplicate"), "")),
    );
    let missing = s.add("/gone", 2, 404, None);
    let noindex = s.add(
        "/important",
        1,
        200,
        Some(&page(
            "Important page",
            "Important",
            &filler("important"),
            r#"<meta name="robots" content="noindex">"#,
        )),
    );
    let no_title = s.add(
        "/untitled",
        1,
        200,
        Some(&format!(
            "<html><head></head><body><h1>Untitled page</h1><p>{}</p></body></html>",
            filler("untitled")
        )),
    );
    let orphan = s.add(
        "/orphan",
        1,
        200,
        Some(&page(
            "Orphan offer page",
            "Orphan offer",
            &filler("orphan"),
            "",
        )),
    );

    for t in [tours, guide, dup_a, dup_b, noindex, no_title, zanzibar] {
        s.link(home, t, "nav");
    }
    s.link(tours, missing, "old link");
    s.link(guide, noindex, "important");
    s.link(tours, noindex, "important");
    s.link(dup_a, noindex, "important");
    s.links.push(LinkInput {
        from: home,
        to_url: format!("{BASE}/tours"),
        to_page: Some(tours),
        kind: "link".into(),
        internal: true,
        nofollow: true,
        anchor: None,
    });

    // In the sitemap only.
    s.pages
        .iter_mut()
        .find(|p| p.page_id == orphan)
        .expect("orphan")
        .in_sitemap = true;
    // A redirect chain.
    let chain = s.add(
        "/old",
        1,
        200,
        Some(&page(
            "Final destination page",
            "Final",
            &filler("final"),
            "",
        )),
    );
    {
        let p = s
            .pages
            .iter_mut()
            .find(|p| p.page_id == chain)
            .expect("chain");
        p.redirects = vec![
            Hop {
                url: format!("{BASE}/old"),
                status: 301,
            },
            Hop {
                url: format!("{BASE}/older"),
                status: 302,
            },
        ];
        p.final_url = Some(format!("{BASE}/new"));
    }
    s.link(home, chain, "old");
    // Regression: was indexable before, now noindex.
    s.pages
        .iter_mut()
        .find(|p| p.page_id == noindex)
        .expect("p")
        .previous = Some(PreviousState {
        status: Some(200),
        noindex: false,
        ..Default::default()
    });

    let ds = Dataset {
        site: SiteInput {
            start_url: format!("{BASE}/"),
            robots_status: "fetched".into(),
            complete: true,
            http_redirects_to_https: Some(false),
            ..Default::default()
        },
        pages: s.pages,
        links: s.links,
        resources: vec![],
    };
    let r = audit(&ds);
    let has = |rule: &str, id: Option<Uuid>| {
        r.issues
            .iter()
            .any(|i| i.rule_id == rule && (id.is_none() || i.page_id == id))
    };

    assert!(has("http.client_error", Some(missing)));
    assert!(has("links.broken_internal", Some(tours)));
    assert!(has("title.duplicate", Some(dup_a)) && has("title.duplicate", Some(dup_b)));
    // Same body, different H1: near-duplicate, not an exact duplicate.
    assert!(has("content.near_duplicate", Some(dup_a)));
    assert!(!has("content.duplicate", Some(dup_a)));
    assert!(has("indexability.noindex_linked", Some(noindex)));
    assert!(has("regression.noindex_added", Some(noindex)));
    assert!(has("title.missing", Some(no_title)));
    assert!(has("links.orphan", Some(orphan)));
    assert!(has("redirects.chain", Some(chain)));
    assert!(has("links.to_redirect", Some(home)));
    assert!(has("links.nofollow_internal", Some(home)));
    assert!(has("sitemap.missing", None));
    assert!(has("security.http_not_redirected", None));
    assert!(has("structured_data.missing_site_identity", Some(home)));
    // Pages without issues of these kinds must not be flagged.
    assert!(!has("title.missing", Some(tours)));
    assert!(!has("http.client_error", Some(tours)));
    assert!(!has("links.orphan", Some(tours)));

    // Every issue carries the required metadata.
    for i in &r.issues {
        assert!(!i.recommendation.is_empty() && !i.impact.is_empty());
        assert!(i.confidence > 0.0 && i.confidence <= 1.0);
        assert!(["error", "best_practice", "heuristic", "experimental"].contains(&i.classification));
    }

    // Graph: the noindex page has 4 linking pages; home has none.
    let g = |id: Uuid| r.graph.iter().find(|m| m.page_id == id).expect("metrics");
    assert_eq!(g(noindex).inlinks, 4);
    assert_eq!(g(home).inlinks, 0);
    let total: f64 = r.graph.iter().map(|m| m.pagerank).sum();
    assert!((total - 1.0).abs() < 1e-6);

    // The guide mentions "zanzibar beach holidays" without linking to it.
    let o = r
        .opportunities
        .iter()
        .find(|o| o.source_page_id == guide && o.target_page_id == zanzibar)
        .expect("opportunity guide -> zanzibar");
    assert_eq!(o.anchor_text, "zanzibar beach holidays");
    assert!(o.context.contains("zanzibar beach holidays"));
    // Never suggest a link that already exists (home already links to zanzibar).
    assert!(!r
        .opportunities
        .iter()
        .any(|o| o.source_page_id == home && o.target_page_id == zanzibar));
}
