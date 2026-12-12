//! XML sitemap and sitemap index parsing, including gzip files and plain
//! text sitemaps (one URL per line).

use std::io::Read;

use quick_xml::events::Event;
use quick_xml::Reader;

/// Protocol limits: 50,000 URLs and 50 MiB uncompressed per file.
pub const MAX_ENTRIES: usize = 50_000;
pub const MAX_UNCOMPRESSED: usize = 50 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SitemapEntry {
    pub loc: String,
    pub lastmod: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sitemap {
    UrlSet(Vec<SitemapEntry>),
    Index(Vec<SitemapEntry>),
}

#[derive(Debug, thiserror::Error)]
pub enum SitemapError {
    #[error("invalid gzip data")]
    Gzip,
    #[error("uncompressed sitemap exceeds {MAX_UNCOMPRESSED} bytes")]
    TooLarge,
    #[error("invalid XML: {0}")]
    Xml(String),
    #[error("not a sitemap (root element <{0}>)")]
    NotASitemap(String),
}

/// Undoes gzip (detected by magic bytes) with a size cap.
pub fn decode_body(body: &[u8], max: usize) -> Result<Vec<u8>, SitemapError> {
    if body.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        let mut dec = flate2::read::GzDecoder::new(body).take(max as u64 + 1);
        dec.read_to_end(&mut out).map_err(|_| SitemapError::Gzip)?;
        if out.len() > max {
            return Err(SitemapError::TooLarge);
        }
        Ok(out)
    } else if body.len() > max {
        Err(SitemapError::TooLarge)
    } else {
        Ok(body.to_vec())
    }
}

pub fn parse(body: &[u8]) -> Result<Sitemap, SitemapError> {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim_start_matches('\u{feff}').trim_start();
    if !trimmed.starts_with('<') {
        // Plain text sitemap.
        let entries = trimmed
            .lines()
            .map(str::trim)
            .filter(|l| l.starts_with("http://") || l.starts_with("https://"))
            .take(MAX_ENTRIES)
            .map(|l| SitemapEntry {
                loc: l.to_string(),
                lastmod: None,
            })
            .collect();
        return Ok(Sitemap::UrlSet(entries));
    }

    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(true);
    let mut root: Option<String> = None;
    let mut entries = Vec::new();
    let mut in_entry = false;
    // Nesting depth inside the current <url>/<sitemap>. Only direct children
    // (depth 1) are the entry's own <loc>/<lastmod>; extension elements such
    // as <image:image><image:loc> share the local name "loc" and must not be
    // read as the page URL.
    let mut depth: u32 = 0;
    let mut field: Option<&'static str> = None;
    let mut loc = String::new();
    let mut lastmod: Option<String> = None;
    loop {
        match reader.read_event() {
            Err(e) => return Err(SitemapError::Xml(e.to_string())),
            Ok(Event::Eof) => break,
            Ok(Event::Start(e)) => {
                let name = local(e.name().as_ref());
                if root.is_none() {
                    if name != "urlset" && name != "sitemapindex" {
                        return Err(SitemapError::NotASitemap(name));
                    }
                    root = Some(name);
                    continue;
                }
                if !in_entry {
                    field = None;
                    if name == "url" || name == "sitemap" {
                        in_entry = true;
                        depth = 0;
                        loc.clear();
                        lastmod = None;
                    }
                    continue;
                }
                depth += 1;
                field = match name.as_str() {
                    "loc" if depth == 1 => Some("loc"),
                    "lastmod" if depth == 1 => Some("lastmod"),
                    _ => None,
                };
            }
            Ok(Event::Text(t)) => {
                if let Some(f) = field {
                    let v = t
                        .xml_content(quick_xml::XmlVersion::Implicit1_0)
                        .trim()
                        .to_string();
                    if f == "loc" {
                        loc.push_str(&v);
                    } else {
                        lastmod = Some(v);
                    }
                }
            }
            Ok(Event::GeneralRef(r)) => {
                // Entities arrive as separate events (quick-xml 0.38+).
                if field.is_some() {
                    let resolved = match r.resolve_char_ref() {
                        Ok(Some(c)) => Some(c),
                        _ => match &*r {
                            "amp" => Some('&'),
                            "lt" => Some('<'),
                            "gt" => Some('>'),
                            "quot" => Some('"'),
                            "apos" => Some('\''),
                            _ => None,
                        },
                    };
                    if let Some(c) = resolved {
                        if field == Some("loc") {
                            loc.push(c);
                        } else if let Some(l) = lastmod.as_mut() {
                            l.push(c);
                        }
                    }
                }
            }
            Ok(Event::CData(t)) => {
                if field == Some("loc") {
                    loc.push_str(t.trim());
                }
            }
            Ok(Event::End(e)) => {
                let name = local(e.name().as_ref());
                if in_entry && depth > 0 {
                    depth -= 1;
                } else if (name == "url" || name == "sitemap") && in_entry {
                    in_entry = false;
                    if !loc.is_empty() && entries.len() < MAX_ENTRIES {
                        entries.push(SitemapEntry {
                            loc: std::mem::take(&mut loc),
                            lastmod: lastmod.take(),
                        });
                    }
                }
                field = None;
            }
            Ok(_) => {}
        }
    }
    match root.as_deref() {
        Some("sitemapindex") => Ok(Sitemap::Index(entries)),
        Some(_) => Ok(Sitemap::UrlSet(entries)),
        None => Err(SitemapError::NotASitemap(String::new())),
    }
}

fn local(qname: &str) -> String {
    qname
        .rsplit(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn urlset_and_index() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url><loc>https://x.org/a</loc><lastmod>2026-01-02</lastmod></url>
  <url><loc> https://x.org/b?x=1&amp;y=2 </loc></url>
</urlset>"#;
        assert_eq!(
            parse(xml).expect("parse"),
            Sitemap::UrlSet(vec![
                SitemapEntry {
                    loc: "https://x.org/a".into(),
                    lastmod: Some("2026-01-02".into())
                },
                SitemapEntry {
                    loc: "https://x.org/b?x=1&y=2".into(),
                    lastmod: None
                },
            ])
        );
        let idx = br#"<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"><sitemap><loc>https://x.org/s1.xml.gz</loc></sitemap></sitemapindex>"#;
        assert!(matches!(parse(idx).expect("parse"), Sitemap::Index(v) if v.len() == 1));
    }

    #[test]
    fn image_extension_loc_is_not_the_page_url() {
        let xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:image="http://www.google.com/schemas/sitemap-image/1.1">
  <url><loc>https://x.org/a</loc><lastmod>2026-01-02</lastmod><image:image><image:loc>https://cdn.x.org/a.webp</image:loc></image:image></url>
  <url><image:image><image:loc>https://cdn.x.org/b.webp</image:loc></image:image><loc>https://x.org/b</loc></url>
  <url><image:image><image:loc>https://cdn.x.org/orphan.webp</image:loc></image:image></url>
</urlset>"#;
        assert_eq!(
            parse(xml).expect("parse"),
            Sitemap::UrlSet(vec![
                SitemapEntry {
                    loc: "https://x.org/a".into(),
                    lastmod: Some("2026-01-02".into())
                },
                SitemapEntry {
                    loc: "https://x.org/b".into(),
                    lastmod: None
                },
            ])
        );
    }

    #[test]
    fn rejects_non_sitemaps() {
        assert!(matches!(
            parse(b"<html><body/></html>"),
            Err(SitemapError::NotASitemap(_))
        ));
        assert!(parse(b"<urlset><url><loc>x</loc></urlset>").is_err());
    }

    #[test]
    fn plain_text() {
        let s = parse(b"https://x.org/a\nnot a url\nhttps://x.org/b\n").expect("parse");
        assert!(matches!(s, Sitemap::UrlSet(v) if v.len() == 2));
    }

    #[test]
    fn gzip_with_cap() {
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(b"https://x.org/a\n").expect("w");
        let gz = enc.finish().expect("gz");
        assert_eq!(
            decode_body(&gz, 1000).expect("decode"),
            b"https://x.org/a\n"
        );

        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&vec![b'a'; 10_000]).expect("w");
        let bomb = enc.finish().expect("gz");
        assert!(matches!(
            decode_body(&bomb, 1000),
            Err(SitemapError::TooLarge)
        ));
        assert!(matches!(
            decode_body(b"\x1f\x8bnot gzip", 1000),
            Err(SitemapError::Gzip)
        ));
    }
}
