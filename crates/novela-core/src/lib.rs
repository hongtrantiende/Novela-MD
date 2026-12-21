//! Shared domain types and errors for Novela-MD.
//!
//! The Android UI is intentionally kept outside this crate. Rust owns the
//! source engine, HTTP, parsing, storage and reading state; Kotlin/Compose
//! will provide the thin Material 3 shell and Android platform callbacks.

use serde::{Deserialize, Serialize};

#[derive(Debug, thiserror::Error)]
pub enum NovelaError {
    #[error("network error: {0}")]
    Network(String),
    #[error("HTTP status {status} for {url}")]
    HttpStatus { status: u16, url: String },
    #[error("source rule error: {0}")]
    ParseRule(String),
    #[error("JavaScript runtime error: {0}")]
    JsRuntime(String),
    #[error("login is required")]
    LoginRequired,
    #[error("VIP access is required")]
    VipRequired,
    #[error("Cloudflare verification is required")]
    Cloudflare,
    #[error("unsupported Legado API: {0}")]
    UnsupportedApi(String),
    #[error("operation cancelled")]
    Cancelled,
    #[error("invalid source: {0}")]
    InvalidSource(String),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, NovelaError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Text,
    Audio,
    Image,
    File,
    Video,
    Unknown(i64),
}

impl From<i64> for SourceKind {
    fn from(value: i64) -> Self {
        match value {
            0 => Self::Text,
            1 => Self::Audio,
            2 => Self::Image,
            3 => Self::File,
            4 => Self::Video,
            other => Self::Unknown(other),
        }
    }
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Audio => "audio",
            Self::Image => "image",
            Self::File => "file",
            Self::Video => "video",
            Self::Unknown(_) => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookSummary {
    pub name: String,
    pub author: String,
    pub book_url: String,
    pub cover_url: Option<String>,
    pub intro: Option<String>,
    pub kind: Option<String>,
    pub last_chapter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChapterSummary {
    pub title: String,
    pub url: String,
    pub index: usize,
    pub is_volume: bool,
    pub is_vip: bool,
}
