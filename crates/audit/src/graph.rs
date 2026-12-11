//! Internal link graph: pages are nodes, followed internal links are
//! directed edges (deduplicated per page pair, self-links ignored).

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use crate::model::{Dataset, GraphMetrics};

pub struct Graph {
    /// Nodes: pages fetched successfully in this crawl.
    pub nodes: Vec<Uuid>,
    index: HashMap<Uuid, usize>,
    /// out[i] = distinct targets of node i.
    out: Vec<Vec<usize>>,
    /// Distinct source pages linking to each node.
    pub inlinks: Vec<u32>,
    pub pagerank: Vec<f64>,
    /// Clicks from the start page over internal links; None if unreachable.
    pub depth: Vec<Option<u32>>,
}

pub const DAMPING: f64 = 0.85;
pub const ITERATIONS: usize = 40;

impl Graph {
    pub fn build(ds: &Dataset) -> Self {
        let nodes: Vec<Uuid> = ds
            .pages
            .iter()
            .filter(|p| p.state == "done")
            .map(|p| p.page_id)
            .collect();
        let index: HashMap<Uuid, usize> =
            nodes.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        let mut edges: HashSet<(usize, usize)> = HashSet::new();
        for l in &ds.links {
            if !l.internal || l.nofollow || l.kind != "link" {
                continue;
            }
            let (Some(&a), Some(b)) = (index.get(&l.from), l.to_page.and_then(|t| index.get(&t)))
            else {
                continue;
            };
            if a != *b {
                edges.insert((a, *b));
            }
        }
        let n = nodes.len();
        let mut out = vec![Vec::new(); n];
        let mut inlinks = vec![0u32; n];
        for (a, b) in edges {
            out[a].push(b);
            inlinks[b] += 1;
        }
        let pagerank = pagerank(&out, n);
        let start = ds
            .pages
            .iter()
            .find(|p| p.state == "done" && (p.url == ds.site.start_url || p.depth == 0))
            .and_then(|p| index.get(&p.page_id).copied());
        let depth = bfs(&out, n, start);
        Self {
            nodes,
            index,
            out,
            inlinks,
            pagerank,
            depth,
        }
    }

    pub fn depth_of(&self, page: Uuid) -> Option<u32> {
        self.index.get(&page).and_then(|i| self.depth[*i])
    }

    pub fn inlinks_of(&self, page: Uuid) -> Option<u32> {
        self.index.get(&page).map(|i| self.inlinks[*i])
    }

    pub fn pagerank_of(&self, page: Uuid) -> Option<f64> {
        self.index.get(&page).map(|i| self.pagerank[*i])
    }

    pub fn outlinks_of(&self, page: Uuid) -> Option<usize> {
        self.index.get(&page).map(|i| self.out[*i].len())
    }

    pub fn metrics(&self, ds: &Dataset) -> Vec<GraphMetrics> {
        ds.pages
            .iter()
            .filter_map(|p| {
                self.index.get(&p.page_id).map(|i| GraphMetrics {
                    crawl_page_id: p.crawl_page_id,
                    page_id: p.page_id,
                    inlinks: self.inlinks[*i],
                    pagerank: self.pagerank[*i],
                })
            })
            .collect()
    }
}

fn bfs(out: &[Vec<usize>], n: usize, start: Option<usize>) -> Vec<Option<u32>> {
    let mut depth = vec![None; n];
    let Some(s) = start else { return depth };
    depth[s] = Some(0);
    let mut queue = std::collections::VecDeque::from([s]);
    while let Some(i) = queue.pop_front() {
        let d = depth[i].unwrap_or(0);
        for &t in &out[i] {
            if depth[t].is_none() {
                depth[t] = Some(d + 1);
                queue.push_back(t);
            }
        }
    }
    depth
}

/// PageRank with uniform teleport; rank of pages without outlinks is
/// spread evenly. Scores sum to 1.
fn pagerank(out: &[Vec<usize>], n: usize) -> Vec<f64> {
    if n == 0 {
        return vec![];
    }
    let nf = n as f64;
    let mut rank = vec![1.0 / nf; n];
    for _ in 0..ITERATIONS {
        let dangling: f64 = out
            .iter()
            .enumerate()
            .filter(|(_, o)| o.is_empty())
            .map(|(i, _)| rank[i])
            .sum();
        let base = (1.0 - DAMPING) / nf + DAMPING * dangling / nf;
        let mut next = vec![base; n];
        for (i, targets) in out.iter().enumerate() {
            if targets.is_empty() {
                continue;
            }
            let share = DAMPING * rank[i] / targets.len() as f64;
            for t in targets {
                next[*t] += share;
            }
        }
        rank = next;
    }
    rank
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagerank_favours_linked_pages_and_sums_to_one() {
        // 0 -> 1, 2 -> 1, 1 -> 0, 3 isolated
        let out = vec![vec![1], vec![0], vec![1], vec![]];
        let r = pagerank(&out, 4);
        let sum: f64 = r.iter().sum();
        assert!((sum - 1.0).abs() < 1e-9);
        assert!(r[1] > r[0] && r[0] > r[2]);
        assert!((r[2] - r[3]).abs() < 1e-9);
    }
}
