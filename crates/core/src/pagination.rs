//! Keyset pagination over UUID v7 primary keys (which are time ordered).
//!
//! Cursors are opaque to clients: base64url of the last id on the page.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const DEFAULT_LIMIT: u32 = 50;
pub const MAX_LIMIT: u32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor(pub Uuid);

impl Cursor {
    pub fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0.as_bytes())
    }

    pub fn decode(s: &str) -> Option<Self> {
        let bytes = URL_SAFE_NO_PAD.decode(s).ok()?;
        Uuid::from_slice(&bytes).ok().map(Cursor)
    }
}

/// Validated page request. Construct with [`PageRequest::new`].
#[derive(Debug, Clone, Copy)]
pub struct PageRequest {
    pub limit: u32,
    pub after: Option<Cursor>,
}

impl PageRequest {
    /// Clamps `limit` into `1..=MAX_LIMIT`. Returns `None` for a malformed cursor.
    pub fn new(limit: Option<u32>, cursor: Option<&str>) -> Option<Self> {
        let after = match cursor {
            Some(c) if !c.is_empty() => Some(Cursor::decode(c)?),
            _ => None,
        };
        Some(Self {
            limit: limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT),
            after,
        })
    }

    /// The first page of `limit` rows (clamped like [`PageRequest::new`]).
    pub fn first(limit: u32) -> Self {
        Self {
            limit: limit.clamp(1, MAX_LIMIT),
            after: None,
        }
    }

    /// Value to bind as the SQL `LIMIT`: one extra row to detect a next page.
    pub fn fetch_limit(&self) -> i64 {
        i64::from(self.limit) + 1
    }

    /// Lower bound for `id > $n`; the nil UUID sorts before every v7 id.
    pub fn after_id(&self) -> Uuid {
        self.after.map(|c| c.0).unwrap_or(Uuid::nil())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

impl<T> Page<T> {
    /// Build a page from `fetch_limit()` rows, trimming the look-ahead row.
    pub fn from_rows(mut rows: Vec<T>, req: &PageRequest, id_of: impl Fn(&T) -> Uuid) -> Self {
        let has_more = rows.len() > req.limit as usize;
        rows.truncate(req.limit as usize);
        let next_cursor = if has_more {
            rows.last().map(|r| Cursor(id_of(r)).encode())
        } else {
            None
        };
        Self {
            items: rows,
            next_cursor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_round_trips() {
        let id = Uuid::now_v7();
        let c = Cursor(id).encode();
        assert_eq!(Cursor::decode(&c), Some(Cursor(id)));
        assert_eq!(Cursor::decode("not base64!"), None);
        assert_eq!(Cursor::decode("AAAA"), None);
    }

    #[test]
    fn limit_is_clamped_and_bad_cursor_rejected() {
        assert_eq!(PageRequest::new(Some(0), None).map(|p| p.limit), Some(1));
        assert_eq!(
            PageRequest::new(Some(10_000), None).map(|p| p.limit),
            Some(MAX_LIMIT)
        );
        assert!(PageRequest::new(None, Some("%%%")).is_none());
    }

    #[test]
    fn page_detects_next() {
        let req = PageRequest::new(Some(2), None).expect("valid");
        let ids: Vec<Uuid> = (0..3).map(|_| Uuid::now_v7()).collect();
        let page = Page::from_rows(ids.clone(), &req, |u| *u);
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.next_cursor, Some(Cursor(ids[1]).encode()));
        let page = Page::from_rows(ids[..2].to_vec(), &req, |u| *u);
        assert!(page.next_cursor.is_none());
    }
}
