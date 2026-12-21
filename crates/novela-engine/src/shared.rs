use crate::http::HttpSession;
use novela_source::BookSource;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub enum Content {
    Text(String),
    Json(Value),
    Groups(Vec<String>),
}

impl Content {
    pub fn text(&self) -> String {
        match self {
            Self::Text(s) => s.clone(),
            Self::Json(v) => match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            },
            Self::Groups(groups) => groups.join("\n"),
        }
    }
    pub fn json_value(&self) -> Value {
        match self {
            Self::Text(s) => serde_json::from_str(s).unwrap_or_else(|_| Value::String(s.clone())),
            Self::Json(v) => v.clone(),
            Self::Groups(groups) => json!(groups),
        }
    }
    pub fn from_value(value: Value) -> Self {
        match value {
            Value::String(s) => {
                let trimmed = s.trim();
                if (trimmed.starts_with('{') && trimmed.ends_with('}'))
                    || (trimmed.starts_with('[') && trimmed.ends_with(']'))
                {
                    if let Ok(parsed) = serde_json::from_str::<Value>(trimmed) {
                        return Self::Json(parsed);
                    }
                }
                Self::Text(s)
            }
            other => Self::Json(other),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.text().trim().is_empty()
    }
}

pub struct Shared {
    pub source: BookSource,
    pub source_json: Value,
    pub http: HttpSession,
    pub vars: BTreeMap<String, String>,
    pub cache: BTreeMap<String, String>,
    pub source_vars: BTreeMap<String, String>,
    pub source_variable: String,
    pub login_info: String,
    pub login_header: String,
    pub book: Value,
    pub chapter: Value,
    pub book_vars: BTreeMap<String, String>,
    pub chapter_vars: BTreeMap<String, String>,
    pub current: Content,
    pub src: Content,
    pub base_url: String,
    pub redirect_url: String,
    pub key: String,
    pub page: u32,
    pub logs: Vec<String>,
    pub header_map_cache: Option<BTreeMap<String, String>>,
    pub info_map: BTreeMap<String, String>,
}

impl Shared {
    pub fn new(source: BookSource, source_json: Value) -> novela_core::Result<Self> {
        let http = HttpSession::new(source.enabled_cookie_jar, source.concurrent_rate.as_deref())?;
        let base_url = source.book_source_url.clone();
        Ok(Self {
            source,
            source_json,
            http,
            vars: BTreeMap::new(),
            cache: BTreeMap::new(),
            source_vars: BTreeMap::new(),
            source_variable: String::new(),
            login_info: String::new(),
            login_header: String::new(),
            book: json!({}),
            chapter: json!({}),
            book_vars: BTreeMap::new(),
            chapter_vars: BTreeMap::new(),
            current: Content::Text(String::new()),
            src: Content::Text(String::new()),
            base_url: base_url.clone(),
            redirect_url: base_url,
            key: String::new(),
            page: 1,
            logs: Vec::new(),
            header_map_cache: None,
            info_map: BTreeMap::new(),
        })
    }
}
