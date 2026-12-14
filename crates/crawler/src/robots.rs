//! robots.txt parsing and matching (RFC 9309).
//!
//! Group selection: the group whose user-agent token is the longest one
//! contained in our product token; otherwise `*`. Groups naming the same
//! agent are merged. Rule matching: the longest matching pattern wins and
//! `allow` wins a tie. `*` matches any sequence and a trailing `$` anchors
//! the end. Fetch outcomes are mapped by [`RobotsOutcome`].

/// Upper bound on how much of a robots.txt file is parsed (RFC 9309: at
/// least 500 KiB must be parsed).
pub const MAX_ROBOTS_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    allow: bool,
    pattern: String,
}

#[derive(Clone, Debug, Default)]
struct Group {
    agents: Vec<String>,
    rules: Vec<Rule>,
    crawl_delay: Option<f64>,
}

#[derive(Clone, Debug, Default)]
pub struct Robots {
    groups: Vec<Group>,
    pub sitemaps: Vec<String>,
}

/// The rules that apply to one crawler.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RobotsPolicy {
    rules: Vec<Rule>,
    pub crawl_delay: Option<f64>,
    /// No file, or the server answered 4xx: everything is allowed.
    pub allow_all: bool,
    /// The server failed (5xx or unreachable): nothing may be crawled.
    pub disallow_all: bool,
}

/// How the robots.txt fetch ended.
pub enum RobotsOutcome<'a> {
    Fetched(&'a str),
    /// HTTP 4xx (including 404): treated as "no restrictions".
    ClientError,
    /// HTTP 5xx or network failure: treated as "fully disallowed".
    Unavailable,
}

/// The part of a robots.txt file that is parsed: the first
/// [`MAX_ROBOTS_BYTES`], cut at a character boundary.
pub fn parsed_part(text: &str) -> &str {
    &text[..floor_char_boundary(text, MAX_ROBOTS_BYTES)]
}

impl Robots {
    pub fn parse(text: &str) -> Self {
        let mut robots = Robots::default();
        let mut current: Option<Group> = None;
        // Agent lines directly after each other start/extend one group.
        let mut collecting_agents = false;
        let text = &text[..floor_char_boundary(text, MAX_ROBOTS_BYTES)];
        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or_default().trim();
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "user-agent" => {
                    if !collecting_agents {
                        if let Some(g) = current.take() {
                            robots.groups.push(g);
                        }
                        current = Some(Group::default());
                    }
                    collecting_agents = true;
                    if let Some(g) = current.as_mut() {
                        g.agents.push(value.to_ascii_lowercase());
                    }
                }
                "allow" | "disallow" => {
                    collecting_agents = false;
                    if let Some(g) = current.as_mut() {
                        if key == "disallow" && value.is_empty() {
                            continue;
                        }
                        g.rules.push(Rule {
                            allow: key == "allow",
                            pattern: value.to_string(),
                        });
                    }
                }
                "crawl-delay" => {
                    collecting_agents = false;
                    if let (Some(g), Ok(d)) = (current.as_mut(), value.parse::<f64>()) {
                        if d.is_finite() && d >= 0.0 {
                            g.crawl_delay = Some(d);
                        }
                    }
                }
                "sitemap" if !value.is_empty() && robots.sitemaps.len() < 100 => {
                    robots.sitemaps.push(value.to_string());
                }
                _ => {}
            }
        }
        if let Some(g) = current.take() {
            robots.groups.push(g);
        }
        robots
    }

    /// Rules for `product_token` (for example `SEOIntelligenceBot`).
    pub fn policy_for(&self, product_token: &str) -> RobotsPolicy {
        let token = product_token.to_ascii_lowercase();
        let best_len = self
            .groups
            .iter()
            .flat_map(|g| g.agents.iter())
            .filter(|a| a.as_str() != "*" && !a.is_empty() && token.contains(a.as_str()))
            .map(|a| a.len())
            .max();
        let matches = |g: &&Group| match best_len {
            Some(len) => g
                .agents
                .iter()
                .any(|a| a.len() == len && token.contains(a.as_str())),
            None => g.agents.iter().any(|a| a == "*"),
        };
        let mut policy = RobotsPolicy::default();
        for g in self.groups.iter().filter(matches) {
            policy.rules.extend(g.rules.iter().cloned());
            if policy.crawl_delay.is_none() {
                policy.crawl_delay = g.crawl_delay;
            }
        }
        policy
    }
}

/// Which part of a robots.txt applied to a user agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupMatch {
    /// One or more groups name the agent's product token.
    Named,
    /// No group names it: the `*` group applies.
    Star,
    /// No group names it and there is no `*` group: nothing is blocked.
    NoGroup,
}

impl GroupMatch {
    pub fn key(self) -> &'static str {
        match self {
            GroupMatch::Named => "named_group",
            GroupMatch::Star => "star_group",
            GroupMatch::NoGroup => "no_group",
        }
    }
}

/// The product token on a `User-agent:` line, as RFC 9309 and Google's
/// parser read it: the leading run of letters, `_` and `-`, lower-cased.
/// `GPTBot/1.1` gives `gptbot`; `*` gives an empty token.
fn line_token(value: &str) -> String {
    value
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_alphabetic() || *c == '_' || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

impl Robots {
    /// Rules for another crawler named by its product token (for example
    /// `GPTBot`), matched the way RFC 9309 asks: the groups whose
    /// `User-agent` token equals it, compared case-insensitively, apply
    /// together; when none does, the `*` group applies. A version after the
    /// token (`GPTBot/1.1`) is ignored. Unlike [`Robots::policy_for`], part
    /// of a name never matches: a `Claude` group does not apply to
    /// `ClaudeBot`. Crawler-specific fallbacks some operators document (such
    /// as Google's `Googlebot-Image` falling back to `Googlebot`) are not
    /// applied.
    pub fn policy_for_agent(&self, product_token: &str) -> (RobotsPolicy, GroupMatch) {
        let token = line_token(product_token);
        let named =
            |g: &&Group| !token.is_empty() && g.agents.iter().any(|a| line_token(a) == token);
        let star = |g: &&Group| g.agents.iter().any(|a| a.trim() == "*");
        let (groups, how): (Vec<&Group>, GroupMatch) = if self.groups.iter().any(|g| named(&g)) {
            (
                self.groups.iter().filter(named).collect(),
                GroupMatch::Named,
            )
        } else if self.groups.iter().any(|g| star(&g)) {
            (self.groups.iter().filter(star).collect(), GroupMatch::Star)
        } else {
            (vec![], GroupMatch::NoGroup)
        };
        let mut policy = RobotsPolicy::default();
        for g in groups {
            policy.rules.extend(g.rules.iter().cloned());
            if policy.crawl_delay.is_none() {
                policy.crawl_delay = g.crawl_delay;
            }
        }
        (policy, how)
    }
}

impl RobotsPolicy {
    /// Whether `path` may be fetched, and the rule that decided it
    /// (`Allow: …` or `Disallow: …`). No rule means nothing matched and the
    /// path is allowed by default.
    pub fn decision(&self, path: &str) -> (bool, Option<String>) {
        if self.disallow_all {
            return (false, Some("(robots.txt unavailable)".into()));
        }
        if self.allow_all || path == "/robots.txt" {
            return (true, None);
        }
        let mut best: Option<&Rule> = None;
        for r in &self.rules {
            if pattern_matches(&r.pattern, path) {
                best = match best {
                    Some(b)
                        if b.pattern.len() > r.pattern.len()
                            || (b.pattern.len() == r.pattern.len() && b.allow) =>
                    {
                        Some(b)
                    }
                    _ => Some(r),
                };
            }
        }
        match best {
            Some(r) => (
                r.allow,
                Some(format!(
                    "{}: {}",
                    if r.allow { "Allow" } else { "Disallow" },
                    r.pattern
                )),
            ),
            None => (true, None),
        }
    }

    pub fn from_outcome(outcome: RobotsOutcome<'_>, product_token: &str) -> (Self, Vec<String>) {
        match outcome {
            RobotsOutcome::Fetched(text) => {
                let r = Robots::parse(text);
                (r.policy_for(product_token), r.sitemaps)
            }
            RobotsOutcome::ClientError => (
                RobotsPolicy {
                    allow_all: true,
                    ..Default::default()
                },
                vec![],
            ),
            RobotsOutcome::Unavailable => (
                RobotsPolicy {
                    disallow_all: true,
                    ..Default::default()
                },
                vec![],
            ),
        }
    }

    /// `path` is the URL path plus query, starting with `/`.
    pub fn allowed(&self, path: &str) -> bool {
        if self.disallow_all {
            return false;
        }
        if self.allow_all || path == "/robots.txt" {
            return true;
        }
        let mut best: Option<(usize, bool)> = None;
        for r in &self.rules {
            if pattern_matches(&r.pattern, path) {
                let len = r.pattern.len();
                best = match best {
                    Some((l, a)) if l > len || (l == len && a) => Some((l, a)),
                    _ => Some((len, r.allow)),
                };
            }
        }
        best.map(|(_, allow)| allow).unwrap_or(true)
    }

    /// The pattern that blocks `path`, for finding evidence.
    pub fn blocking_rule(&self, path: &str) -> Option<String> {
        if self.disallow_all {
            return Some("(robots.txt unavailable)".into());
        }
        if self.allowed(path) {
            return None;
        }
        self.rules
            .iter()
            .filter(|r| !r.allow && pattern_matches(&r.pattern, path))
            .max_by_key(|r| r.pattern.len())
            .map(|r| format!("Disallow: {}", r.pattern))
    }
}

fn floor_char_boundary(s: &str, max: usize) -> usize {
    if s.len() <= max {
        return s.len();
    }
    let mut i = max;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Matches a robots pattern against a path. `*` matches any sequence; a
/// trailing `$` anchors the end, otherwise the pattern is a prefix.
/// Percent-encoding differences are not normalised.
fn pattern_matches(pattern: &str, path: &str) -> bool {
    let (pat, anchored) = match pattern.strip_suffix('$') {
        Some(p) => (p, true),
        None => (pattern, false),
    };
    let mut pat: Vec<u8> = pat.as_bytes().to_vec();
    if !anchored {
        pat.push(b'*');
    }
    let s = path.as_bytes();
    let (mut pi, mut si) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut mark = 0usize;
    while si < s.len() {
        if pi < pat.len() && pat[pi] != b'*' && pat[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if pi < pat.len() && pat[pi] == b'*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < pat.len() && pat[pi] == b'*' {
        pi += 1;
    }
    pi == pat.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "SEOIntelligenceBot";

    #[test]
    fn longest_match_and_allow_tie() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /private\nAllow: /private/public\nDisallow: /*.pdf$\nAllow: /tie\nDisallow: /tie\n",
        );
        let p = r.policy_for(TOKEN);
        assert!(p.allowed("/"));
        assert!(!p.allowed("/private/x"));
        assert!(p.allowed("/private/public/x"));
        assert!(!p.allowed("/docs/a.pdf"));
        assert!(p.allowed("/docs/a.pdf?x=1"));
        assert!(p.allowed("/tie"));
        assert_eq!(
            p.blocking_rule("/private/x").as_deref(),
            Some("Disallow: /private")
        );
    }

    #[test]
    fn specific_group_beats_star_and_groups_merge() {
        let r = Robots::parse(
            "User-agent: *\nDisallow: /\n\nUser-agent: seointelligencebot\nUser-agent: other\nDisallow: /admin\nCrawl-delay: 2\n\nUser-agent: SEOIntelligenceBot\nDisallow: /tmp\nSitemap: https://x.org/sitemap.xml\n",
        );
        let p = r.policy_for(TOKEN);
        assert!(p.allowed("/products"));
        assert!(!p.allowed("/admin/users"));
        assert!(!p.allowed("/tmp/a"));
        assert_eq!(p.crawl_delay, Some(2.0));
        assert_eq!(r.sitemaps, vec!["https://x.org/sitemap.xml".to_string()]);
        // A crawler named in no group gets the * group.
        assert!(!r.policy_for("ExampleBot").allowed("/products"));
    }

    #[test]
    fn empty_disallow_and_comments() {
        let r = Robots::parse("User-agent: * # all\nDisallow:\n");
        assert!(r.policy_for(TOKEN).allowed("/anything"));
    }

    #[test]
    fn wildcards() {
        assert!(pattern_matches("/*/edit", "/a/b/edit"));
        assert!(pattern_matches("/a*", "/abc"));
        assert!(pattern_matches("/*?sort=", "/list?sort=asc"));
        assert!(!pattern_matches("/*.php$", "/index.php5"));
        assert!(pattern_matches("/*.php$", "/index.php"));
        assert!(pattern_matches("/$", "/"));
        assert!(!pattern_matches("/$", "/a"));
        assert!(pattern_matches("/a*$", "/a/b"));
    }

    /// A robots.txt in the shape of a travel site that names AI crawlers.
    const AI_ROBOTS: &str = "User-agent: *\nAllow: /\nDisallow: /admin\n\n\
        User-agent: OAI-SearchBot\nUser-agent: Claude-SearchBot\nAllow: /\n\n\
        User-agent: GPTBot/1.1\nUser-agent: CCBot\nDisallow: /\n\n\
        User-agent: claudebot\nDisallow: /tours/\nAllow: /tours/public\n\n\
        User-agent: ClaudeBot\nDisallow: /blog\n\n\
        User-agent: Claude\nDisallow: /\n";

    #[test]
    fn agents_match_whole_product_tokens_case_insensitively() {
        let r = Robots::parse(AI_ROBOTS);
        // Named in a group (several agents on one group, any case).
        let (p, how) = r.policy_for_agent("oai-searchbot");
        assert_eq!(how, GroupMatch::Named);
        assert!(p.allowed("/admin"), "its own group replaces the * group");
        // A version after the token on the user-agent line is ignored.
        let (p, how) = r.policy_for_agent("GPTBot");
        assert_eq!(how, GroupMatch::Named);
        assert_eq!(p.decision("/tours"), (false, Some("Disallow: /".into())));
        // Groups naming the same agent are merged; the longest rule wins.
        let (p, _) = r.policy_for_agent("ClaudeBot");
        assert!(!p.allowed("/tours/kilimanjaro"));
        assert!(p.allowed("/tours/public/x"));
        assert!(!p.allowed("/blog/post"));
        assert!(p.allowed("/"));
        // `Claude` is a different token: it does not apply to Claude-User,
        // which falls back to the * group.
        let (p, how) = r.policy_for_agent("Claude-User");
        assert_eq!(how, GroupMatch::Star);
        assert!(p.allowed("/tours"));
        assert_eq!(
            p.decision("/admin/x"),
            (false, Some("Disallow: /admin".into()))
        );
        assert_eq!(p.decision("/x"), (true, Some("Allow: /".into())));
        // No group at all: nothing applies.
        let (p, how) =
            Robots::parse("User-agent: GPTBot\nDisallow: /\n").policy_for_agent("PerplexityBot");
        assert_eq!(how, GroupMatch::NoGroup);
        assert_eq!(p.decision("/x"), (true, None));
    }

    #[test]
    fn our_own_crawler_keeps_its_matching() {
        // policy_for still finds the longest agent contained in our token.
        let r = Robots::parse(
            "User-agent: SEOIntelligence\nDisallow: /a\n\nUser-agent: *\nDisallow: /\n",
        );
        assert!(!r.policy_for(TOKEN).allowed("/a"));
        assert!(r.policy_for(TOKEN).allowed("/b"));
    }

    #[test]
    fn parsed_part_is_capped_at_a_char_boundary() {
        let big = format!("{}é", "a".repeat(MAX_ROBOTS_BYTES - 1));
        assert_eq!(parsed_part(&big).len(), MAX_ROBOTS_BYTES - 1);
        assert_eq!(parsed_part("short"), "short");
    }

    #[test]
    fn outcomes() {
        let (p, _) = RobotsPolicy::from_outcome(RobotsOutcome::ClientError, TOKEN);
        assert!(p.allowed("/x"));
        let (p, _) = RobotsPolicy::from_outcome(RobotsOutcome::Unavailable, TOKEN);
        assert!(!p.allowed("/x"));
        assert!(p.blocking_rule("/x").is_some());
    }
}
