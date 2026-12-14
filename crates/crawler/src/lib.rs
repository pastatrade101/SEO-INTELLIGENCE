//! Website crawler.
//!
//! Pure building blocks ([`urls`], [`robots`], [`sitemap`], [`html`]) are
//! separate from the database-backed runner ([`run`]) so they can be tested
//! without I/O.

pub mod html;
pub mod page_facts;
pub mod render;
pub mod robots;
pub mod run;
pub mod sitemap;
pub mod urls;
