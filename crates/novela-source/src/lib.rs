//! Legado/Novela book-source model and static analysis.
//!
//! This first slice deliberately does not execute source JavaScript. It
//! parses real source JSON, preserves unknown fields for round-tripping,
//! renders `{{key}}`/`{{page}}` templates, parses explore tabs and reports
//! which compatibility surfaces a source needs before the runtime is built.

use novela_core::{NovelaError, Result, SourceKind};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookSource {
    #[serde(default)]
    pub book_source_name: String,
    #[serde(default)]
    pub book_source_url: String,
    #[serde(default)]
    pub book_source_group: Option<String>,
    #[serde(default)]
    pub book_source_type: i64,
    #[serde(default)]
    pub book_source_comment: Option<String>,
    #[serde(default)]
    pub book_url_pattern: Option<String>,
    #[serde(default)]
    pub custom_order: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub enabled_cookie_jar: bool,
    #[serde(default)]
    pub enabled_explore: bool,
    #[serde(default)]
    pub enabled_search: Option<bool>,
    #[serde(default)]
    pub header: Option<String>,
    #[serde(default)]
    pub login_url: Option<String>,
    #[serde(default)]
    pub login_ui: Option<String>,
    #[serde(default)]
    pub login_check_js: Option<String>,
    #[serde(default)]
    pub concurrent_rate: Option<String>,
    #[serde(default)]
    pub js_lib: Option<String>,
    #[serde(default)]
    pub search_url: Option<String>,
    #[serde(default)]
    pub explore_url: Option<String>,
    #[serde(default)]
    pub rule_search: Option<Map<String, Value>>,
    #[serde(default)]
    pub rule_explore: Option<Map<String, Value>>,
    #[serde(default)]
    pub rule_book_info: Option<Map<String, Value>>,
    #[serde(default)]
    pub rule_toc: Option<Map<String, Value>>,
    #[serde(default)]
    pub rule_content: Option<Map<String, Value>>,
    /// Fields not modelled yet. Keeping them prevents silent data loss when
    /// importing/exporting sources created by newer Legado/Novela versions.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExploreTab {
    pub title: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CompatibilityReport {
    pub uses_at_js: bool,
    pub uses_js_block: bool,
    pub uses_java_api: bool,
    pub uses_packages: bool,
    pub uses_css: bool,
    pub uses_json_path: bool,
    pub uses_xpath: bool,
    pub uses_replace_regex: bool,
    pub needs_login: bool,
    pub needs_cookie_jar: bool,
    pub has_js_lib: bool,
    pub has_concurrent_rate: bool,
    pub explore_is_dynamic: bool,
    pub java_apis: Vec<String>,
    pub package_apis: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceInspection {
    pub name: String,
    pub url: String,
    pub kind: String,
    pub enabled: bool,
    pub explore_tabs: usize,
    pub warnings: Vec<String>,
    pub compatibility: CompatibilityReport,
}

impl BookSource {
    pub fn from_json(text: &str) -> Result<Self> {
        Ok(serde_json::from_str(text)?)
    }

    pub fn list_from_json(text: &str) -> Result<Vec<Self>> {
        let value: Value = serde_json::from_str(text)?;
        match value {
            Value::Array(_) => Ok(serde_json::from_value(value)?),
            Value::Object(_) => Ok(vec![serde_json::from_value(value)?]),
            _ => Err(NovelaError::InvalidSource(
                "expected a book-source object or an array of book sources".into(),
            )),
        }
    }

    pub fn kind(&self) -> SourceKind {
        SourceKind::from(self.book_source_type)
    }

    pub fn explore_tabs(&self) -> Result<Vec<ExploreTab>> {
        let Some(raw) = self.explore_url.as_deref().map(str::trim) else {
            return Ok(Vec::new());
        };
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        if self.explore_is_dynamic() {
            // Dynamic explore tabs are produced by source JS or an encrypted
            // Novela payload. They cannot be enumerated statically.
            return Ok(Vec::new());
        }
        // Current Novela sources use a JSON array. Older Legado sources may
        // use `Title::URL&&Title::URL`; accept both on import, emit JSON.
        if raw.starts_with('[') {
            return Ok(serde_json::from_str(raw)?);
        }
        let mut tabs = Vec::new();
        for part in raw.split("&&") {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (title, url) = part.split_once("::").ok_or_else(|| {
                NovelaError::InvalidSource(format!("invalid legacy explore tab: {part}"))
            })?;
            tabs.push(ExploreTab {
                title: title.trim().to_owned(),
                url: Some(url.trim().to_owned()),
                extra: Map::new(),
            });
        }
        Ok(tabs)
    }

    pub fn explore_is_dynamic(&self) -> bool {
        let raw = self.explore_url.as_deref().unwrap_or_default().trim();
        raw.starts_with("@js:")
            || raw.starts_with("<js>")
            || raw.starts_with("NVS1:")
            || raw.contains("JSON.stringify(")
    }

    pub fn render_search_url(&self, key: &str, page: u32) -> Result<String> {
        let template = self.search_url.as_deref().ok_or_else(|| {
            NovelaError::InvalidSource(format!("{} has no searchUrl", self.book_source_name))
        })?;
        Ok(render_template(template, key, page))
    }

    pub fn validate(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.book_source_name.trim().is_empty() {
            warnings.push("missing bookSourceName".into());
        }
        if self.book_source_url.trim().is_empty() {
            warnings.push("missing bookSourceUrl".into());
        }
        if self
            .search_url
            .as_deref()
            .unwrap_or_default()
            .trim()
            .is_empty()
        {
            warnings.push("missing searchUrl".into());
        }
        if self.rule_search.is_none() {
            warnings.push("missing ruleSearch".into());
        }
        if self.rule_book_info.is_none() {
            warnings.push("missing ruleBookInfo".into());
        }
        if self.rule_toc.is_none() {
            warnings.push("missing ruleToc".into());
        }
        if self.rule_content.is_none() {
            warnings.push("missing ruleContent".into());
        }
        if self.enabled_explore
            && self
                .explore_url
                .as_deref()
                .unwrap_or_default()
                .trim()
                .is_empty()
        {
            warnings.push("enabledExplore is true but exploreUrl is empty".into());
        }
        if let Err(error) = self.explore_tabs() {
            warnings.push(format!("invalid exploreUrl: {error}"));
        }
        warnings
    }

    pub fn compatibility(&self) -> CompatibilityReport {
        let text = serde_json::to_string(self).unwrap_or_default();
        CompatibilityReport {
            uses_at_js: text.contains("@js:"),
            uses_js_block: text.contains("<js>"),
            uses_java_api: text.contains("java."),
            uses_packages: text.contains("Packages."),
            uses_css: text.contains("@css:") || text.contains("@CSS:"),
            uses_json_path: text.contains("@Json:") || text.contains("$."),
            uses_xpath: text.contains("@XPath:") || text.contains("//"),
            uses_replace_regex: text.contains("##"),
            needs_login: self.login_url.is_some() || self.login_ui.is_some(),
            needs_cookie_jar: self.enabled_cookie_jar,
            has_js_lib: self.js_lib.as_deref().is_some_and(|v| !v.trim().is_empty()),
            has_concurrent_rate: self
                .concurrent_rate
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty()),
            explore_is_dynamic: self.explore_is_dynamic(),
            java_apis: collect_api_calls(&text, "java."),
            package_apis: collect_api_calls(&text, "Packages."),
        }
    }

    pub fn inspect(&self) -> SourceInspection {
        SourceInspection {
            name: self.book_source_name.clone(),
            url: self.book_source_url.clone(),
            kind: self.kind().label().to_owned(),
            enabled: self.enabled,
            explore_tabs: self.explore_tabs().map(|tabs| tabs.len()).unwrap_or(0),
            warnings: self.validate(),
            compatibility: self.compatibility(),
        }
    }
}

pub fn render_template(template: &str, key: &str, page: u32) -> String {
    template
        .replace("{{key}}", key)
        .replace("{{page}}", &page.to_string())
        // A few legacy sources use single braces. Support them on import,
        // while new sources should always use {{key}}/{{page}}.
        .replace("{key}", key)
        .replace("{page}", &page.to_string())
}

fn collect_api_calls(text: &str, prefix: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    let mut rest = text;
    while let Some(index) = rest.find(prefix) {
        let tail = &rest[index + prefix.len()..];
        let name: String = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '.')
            .collect();
        let name = name.trim_end_matches('.');
        if !name.is_empty() {
            found.insert(name.to_owned());
        }
        rest = tail;
    }
    found.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"{
        "bookSourceName": "Example",
        "bookSourceUrl": "https://example.com",
        "bookSourceType": 0,
        "enabled": true,
        "enabledExplore": true,
        "searchUrl": "https://example.com/search?q={{key}}&page={{page}}",
        "exploreUrl": "[{\"title\":\"Mới nhất\",\"url\":\"https://example.com/new?page={{page}}\"}]",
        "ruleSearch": {"bookList": "@css:.book", "name": "@css:h3@text"},
        "ruleBookInfo": {"name": "@css:h1@text"},
        "ruleToc": {"chapterList": "@js:java.getElements('a')"},
        "ruleContent": {"content": "@css:.content@html##quảng cáo"},
        "futureField": {"kept": true}
    }"#;

    #[test]
    fn parses_source_and_preserves_unknown_fields() {
        let source = BookSource::from_json(SOURCE).unwrap();
        assert_eq!(source.kind(), SourceKind::Text);
        assert_eq!(source.extra["futureField"]["kept"], true);
        assert!(source.validate().is_empty());
    }

    #[test]
    fn renders_search_and_explore_templates() {
        let source = BookSource::from_json(SOURCE).unwrap();
        assert_eq!(
            source.render_search_url("kiếm", 2).unwrap(),
            "https://example.com/search?q=kiếm&page=2"
        );
        assert_eq!(source.explore_tabs().unwrap()[0].title, "Mới nhất");
    }

    #[test]
    fn reports_compatibility_surfaces() {
        let source = BookSource::from_json(SOURCE).unwrap();
        let report = source.compatibility();
        assert!(report.uses_at_js);
        assert!(report.uses_java_api);
        assert!(report.uses_css);
        assert!(report.uses_replace_regex);
        assert_eq!(report.java_apis, vec!["getElements"]);
    }

    #[test]
    fn accepts_legacy_explore_format() {
        let mut source = BookSource::from_json(SOURCE).unwrap();
        source.explore_url =
            Some("Mới::https://example.com/new&&Hot::https://example.com/hot".into());
        assert_eq!(source.explore_tabs().unwrap().len(), 2);
    }
}
