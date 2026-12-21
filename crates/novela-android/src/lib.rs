//! UniFFI bridge for the Android shell. Every operation is stateless at the
//! bridge boundary: Kotlin passes the encrypted source JSON and the user's
//! locally stored NVS1 key, Rust creates an engine, runs one milestone and
//! returns a JSON envelope with timing/profile data.

uniffi::setup_scaffolding!();

use novela_engine::{Book, Chapter, Engine};
use serde_json::{json, Value};
use std::time::Instant;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum BridgeError {
    #[error("engine error: {reason}")]
    Engine { reason: String },
    #[error("invalid argument: {reason}")]
    Invalid { reason: String },
}

fn engine(source_json: &str, key_hex: &str) -> Result<Engine, BridgeError> {
    let value: Value = serde_json::from_str(source_json).map_err(|e| BridgeError::Invalid {
        reason: format!("source JSON: {e}"),
    })?;
    let key = if key_hex.trim().is_empty() {
        None
    } else {
        Some(key_hex.trim())
    };
    Engine::new(value, key).map_err(|e| BridgeError::Engine {
        reason: e.to_string(),
    })
}

fn envelope<T: serde::Serialize>(
    started: Instant,
    engine: &Engine,
    data: T,
    count: Option<usize>,
    length: Option<usize>,
) -> Result<String, BridgeError> {
    serde_json::to_string(&json!({
        "ok": true,
        "elapsed_ms": started.elapsed().as_millis() as u64,
        "count": count,
        "length": length,
        "data": data,
        "profile": engine.profile(),
    }))
    .map_err(|e| BridgeError::Engine {
        reason: e.to_string(),
    })
}

fn map_err(e: novela_core::NovelaError) -> BridgeError {
    BridgeError::Engine {
        reason: e.to_string(),
    }
}

#[uniffi::export]
pub fn native_info() -> String {
    format!(
        "novela-android {} | {}-{} | engine=novela-engine | uniffi=0.28",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        std::env::consts::OS
    )
}

#[uniffi::export]
pub fn search(
    source_json: String,
    key_hex: String,
    keyword: String,
    page: u32,
) -> Result<String, BridgeError> {
    let started = Instant::now();
    let engine = engine(&source_json, &key_hex)?;
    let books = engine.search(&keyword, page.max(1)).map_err(map_err)?;
    let count = books.len();
    envelope(started, &engine, books, Some(count), None)
}

#[uniffi::export]
pub fn explore_tabs(source_json: String, key_hex: String) -> Result<String, BridgeError> {
    let started = Instant::now();
    let engine = engine(&source_json, &key_hex)?;
    let tabs: Vec<Value> = engine
        .explore_tabs()
        .map_err(map_err)?
        .into_iter()
        .map(|(title, url)| json!({"title": title, "url": url}))
        .collect();
    let count = tabs.len();
    envelope(started, &engine, tabs, Some(count), None)
}

#[uniffi::export]
pub fn explore(
    source_json: String,
    key_hex: String,
    tab_url: String,
    page: u32,
) -> Result<String, BridgeError> {
    let started = Instant::now();
    let engine = engine(&source_json, &key_hex)?;
    let books = engine.explore(&tab_url, page.max(1)).map_err(map_err)?;
    let count = books.len();
    envelope(started, &engine, books, Some(count), None)
}

#[uniffi::export]
pub fn book_info(
    source_json: String,
    key_hex: String,
    book_json: String,
) -> Result<String, BridgeError> {
    let started = Instant::now();
    let engine = engine(&source_json, &key_hex)?;
    let book: Book = serde_json::from_str(&book_json).map_err(|e| BridgeError::Invalid {
        reason: format!("book JSON: {e}"),
    })?;
    let info = engine.book_info(&book).map_err(map_err)?;
    envelope(started, &engine, info, Some(1), None)
}

#[uniffi::export]
pub fn toc(source_json: String, key_hex: String, book_json: String) -> Result<String, BridgeError> {
    let started = Instant::now();
    let engine = engine(&source_json, &key_hex)?;
    let book: Book = serde_json::from_str(&book_json).map_err(|e| BridgeError::Invalid {
        reason: format!("book JSON: {e}"),
    })?;
    let chapters = engine.toc(&book).map_err(map_err)?;
    let count = chapters.len();
    envelope(started, &engine, chapters, Some(count), None)
}

#[uniffi::export]
pub fn content(
    source_json: String,
    key_hex: String,
    book_json: String,
    chapter_json: String,
    next_chapter_url: String,
) -> Result<String, BridgeError> {
    let started = Instant::now();
    let engine = engine(&source_json, &key_hex)?;
    let book: Book = serde_json::from_str(&book_json).map_err(|e| BridgeError::Invalid {
        reason: format!("book JSON: {e}"),
    })?;
    let chapter: Chapter =
        serde_json::from_str(&chapter_json).map_err(|e| BridgeError::Invalid {
            reason: format!("chapter JSON: {e}"),
        })?;
    let text = engine
        .content(&book, &chapter, &next_chapter_url)
        .map_err(map_err)?;
    let length = text.chars().count();
    envelope(
        started,
        &engine,
        json!({"title": chapter.title, "content": text}),
        None,
        Some(length),
    )
}
