//! Rust source engine for Legado/Novela book sources.
//!
//! Layers: `http` (session/cookies/charset), `rule` (JSoup-legacy/CSS,
//! JSONPath, XPath, regex, JS segments), `js` (QuickJS + Rhino/`java.*`/
//! `Packages.*` compatibility), `crypto` (NVS1 + Java Cipher/Digest/Mac),
//! and `engine` (AnalyzeUrl + Search/Explore/Info/Toc/Content).

pub mod crypto;
pub mod engine;
pub mod http;
pub mod js;
pub mod rule;
pub mod shared;

pub use engine::{Book, Chapter, Engine};
