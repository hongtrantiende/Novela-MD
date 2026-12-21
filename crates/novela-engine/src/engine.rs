use crate::crypto::decrypt_nvs1_value;
use crate::http::{absolutize, encode_text, HttpResponse, RequestSpec};
use crate::js::{set_current_js, value_string, JsInner};
use crate::rule;
use crate::shared::{Content, Shared};
use novela_core::{NovelaError, Result};
use novela_source::BookSource;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Book {
    pub name: String,
    pub author: String,
    pub book_url: String,
    pub cover_url: String,
    pub intro: String,
    pub kind: String,
    pub last_chapter: String,
    pub word_count: String,
    pub toc_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    pub title: String,
    pub url: String,
    pub index: usize,
    pub is_volume: bool,
    pub is_vip: bool,
    pub is_pay: bool,
}

pub struct Engine {
    pub js: Rc<JsInner>,
    pub shared: Rc<RefCell<Shared>>,
}

impl Engine {
    pub fn new(mut source_json: Value, nvs1_key_hex: Option<&str>) -> Result<Self> {
        decrypt_nvs1_value(&mut source_json, nvs1_key_hex)?;
        let source: BookSource = serde_json::from_value(source_json.clone())
            .map_err(|e| NovelaError::InvalidSource(e.to_string()))?;
        let shared = Rc::new(RefCell::new(Shared::new(source, source_json)?));
        let js = Rc::new(JsInner::new(shared.clone())?);
        set_current_js(js.clone());
        let engine = Self { js, shared };
        engine.init_js_lib()?;
        Ok(engine)
    }

    pub fn source_name(&self) -> String {
        self.shared.borrow().source.book_source_name.clone()
    }
    pub fn source_type(&self) -> i64 {
        self.shared.borrow().source.book_source_type
    }
    pub fn logs(&self) -> Vec<String> {
        self.shared.borrow().logs.clone()
    }

    pub fn profile(&self) -> Vec<String> {
        let shared = self.shared.borrow();
        let mut out = shared.http.profile.clone();
        out.extend(shared.logs.iter().map(|l| format!("js_log {l}")));
        out
    }

    fn init_js_lib(&self) -> Result<()> {
        let js_lib = self.shared.borrow().source.js_lib.clone();
        let Some(js_lib) = js_lib.filter(|s| !s.trim().is_empty()) else {
            return Ok(());
        };
        let trimmed = js_lib.trim();
        if trimmed.starts_with('{') {
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
                for (_name, url) in map {
                    if let Some(url) = url.as_str() {
                        if url.starts_with("http") {
                            let resp = self.fetch_plain(url)?;
                            self.js.eval_raw(&resp.body)?;
                        }
                    }
                }
                return Ok(());
            }
        }
        self.js.eval_raw(&js_lib)?;
        Ok(())
    }

    fn fetch_plain(&self, url: &str) -> Result<HttpResponse> {
        let headers = header_map(&self.shared)?;
        let spec = RequestSpec {
            url: url.to_owned(),
            headers,
            ..Default::default()
        };
        self.shared.borrow_mut().http.execute(spec)
    }

    /// AnalyzeUrl: JS segments -> {{}} -> <page choices> -> ,{options} -> HTTP.
    pub fn fetch_url_rule(
        &self,
        raw: &str,
        base_url: &str,
        key: &str,
        page: u32,
    ) -> Result<HttpResponse> {
        {
            let mut shared = self.shared.borrow_mut();
            shared.key = key.to_owned();
            shared.page = page;
            shared.base_url = base_url.to_owned();
        }
        let mut url_rule = self.eval_url_js(raw, base_url)?;
        url_rule = self.interpolate_url(&url_rule, base_url)?;
        url_rule = replace_page_choices(&url_rule, page);
        let (url_part, options) = split_url_options(&url_rule);
        let mut url = absolutize(base_url, url_part.trim());
        let mut headers = header_map(&self.shared)?;
        let mut method = "GET".to_owned();
        let mut body: Option<Vec<u8>> = None;
        let mut charset: Option<String> = None;
        let mut retry = 0u32;
        let mut proxy = headers.remove("proxy");
        let mut web_view = false;
        let mut web_js: Option<String> = None;
        let mut body_js: Option<String> = None;
        let mut type_hex = false;
        if let Some(options) = options {
            if let Some(m) = options.get("method").and_then(Value::as_str) {
                method = m.to_ascii_uppercase();
            }
            if let Some(h) = options.get("headers") {
                let map = match h {
                    Value::Object(map) => map.clone(),
                    Value::String(s) => {
                        serde_json::from_str::<Map<String, Value>>(s).unwrap_or_default()
                    }
                    _ => Map::new(),
                };
                for (k, v) in map {
                    headers.insert(k, value_string(&v));
                }
            }
            charset = options
                .get("charset")
                .and_then(Value::as_str)
                .map(str::to_owned);
            retry = options
                .get("retry")
                .map(|v| value_string(v).parse().unwrap_or(0))
                .unwrap_or(0);
            if let Some(p) = options.get("proxy").and_then(Value::as_str) {
                proxy = Some(p.to_owned());
            }
            web_view = options
                .get("webView")
                .map(|v| {
                    !matches!(v, Value::Null | Value::Bool(false))
                        && value_string(v) != "false"
                        && !value_string(v).is_empty()
                })
                .unwrap_or(false);
            web_js = options
                .get("webJs")
                .and_then(Value::as_str)
                .map(str::to_owned);
            body_js = options
                .get("bodyJs")
                .and_then(Value::as_str)
                .map(str::to_owned);
            type_hex = options.get("type").is_some();
            if let Some(js_code) = options.get("js").and_then(Value::as_str) {
                let content = Content::Text(url.clone());
                let value = self.js.eval(js_code, &content, &content)?;
                url = absolutize(base_url, &value_string(&value));
            }
            if let Some(raw_body) = options.get("body") {
                let body_text = match raw_body {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                let content_type = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                    .map(|(_, v)| v.clone());
                let encoded = if content_type.is_some()
                    || body_text.trim_start().starts_with('{')
                    || body_text.trim_start().starts_with('<')
                {
                    encode_text(&body_text, charset.as_deref())
                } else {
                    // Form body: encode each field.
                    let form = body_text
                        .split('&')
                        .map(|pair| {
                            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                            format!(
                                "{}={}",
                                form_encode(k, charset.as_deref()),
                                form_encode(v, charset.as_deref())
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("&");
                    headers
                        .entry("Content-Type".into())
                        .or_insert_with(|| "application/x-www-form-urlencoded".into());
                    form.into_bytes()
                };
                body = Some(encoded);
            }
        }
        if web_view {
            return Err(NovelaError::UnsupportedApi(format!(
                "webView URL option{} (Android WebView host capability)",
                web_js.map(|_| " with webJs").unwrap_or_default()
            )));
        }
        url = encode_url_query(&url, charset.as_deref());
        let spec = RequestSpec {
            method,
            url,
            headers,
            body,
            charset: charset.clone(),
            retry,
            proxy,
            ..Default::default()
        };
        let mut resp = self.shared.borrow_mut().http.execute(spec)?;
        {
            let mut shared = self.shared.borrow_mut();
            shared.redirect_url = resp.url.clone();
            shared.base_url = resp.url.clone();
        }
        if type_hex {
            resp.body = hex::encode(&resp.bytes);
        }
        if let Some(code) = body_js {
            let content = Content::Text(resp.body.clone());
            let value = self.js.eval(&code, &content, &content)?;
            resp.body = value_string(&value);
        }
        if let Some(check_js) = self
            .shared
            .borrow()
            .source
            .login_check_js
            .clone()
            .filter(|code| !code.trim().is_empty())
        {
            let value = self.js.eval_login_check(
                &check_js,
                json!({
                    "status": resp.status,
                    "url": resp.url,
                    "headers": resp.headers,
                    "body": resp.body,
                    "cookies": resp.cookies,
                }),
            )?;
            match value {
                Value::String(body) if !body.is_empty() => resp.body = body,
                Value::Object(map) => {
                    if let Some(body) = map.get("_body").and_then(Value::as_str) {
                        resp.body = body.to_owned();
                    } else if let Some(body) = map.get("body").and_then(Value::as_str) {
                        resp.body = body.to_owned();
                    }
                }
                _ => {}
            }
        }
        if resp.body.trim_start().starts_with('<')
            && !resp.body.trim_start().starts_with("<?xml")
            && resp
                .headers
                .get("content-type")
                .is_some_and(|ct| ct.contains("xml"))
        {
            resp.body = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{}", resp.body);
        }
        Ok(resp)
    }

    fn eval_url_js(&self, raw: &str, base_url: &str) -> Result<String> {
        let lower = raw.to_ascii_lowercase();
        if !lower.contains("<js>") && !lower.contains("@js:") {
            return Ok(raw.to_owned());
        }
        // Reuse rule segment machinery: scalar eval with empty content.
        let content = Content::Text(String::new());
        rule::eval_string(&self.js, &content, base_url, raw, false)
    }

    fn interpolate_url(&self, raw: &str, base_url: &str) -> Result<String> {
        let mut out = String::new();
        let mut rest = raw;
        loop {
            let Some(start) = rest.find("{{") else {
                out.push_str(rest);
                break;
            };
            out.push_str(&rest[..start]);
            let after = &rest[start + 2..];
            let Some(end) = find_template_end(after) else {
                out.push_str(&rest[start..]);
                break;
            };
            let expr = after[..end].trim();
            let content = Content::Text(String::new());
            let value = if expr.starts_with('@') || expr.starts_with("$.") || expr.starts_with("$[")
            {
                rule::eval_string(&self.js, &content, base_url, expr, false)?
            } else {
                value_string(&self.js.eval(expr, &content, &content)?)
            };
            out.push_str(&value);
            rest = &after[end + 2..];
        }
        Ok(out)
    }

    pub fn rule_text(&self, which: &str, name: &str) -> String {
        self.rule_map(which)
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    fn rule_map(&self, which: &str) -> Map<String, Value> {
        let shared = self.shared.borrow();
        let map = match which {
            "search" => &shared.source.rule_search,
            "explore" => &shared.source.rule_explore,
            "info" => &shared.source.rule_book_info,
            "toc" => &shared.source.rule_toc,
            "content" => &shared.source.rule_content,
            _ => &None,
        };
        map.clone().unwrap_or_default()
    }

    fn field(
        &self,
        rules: &Map<String, Value>,
        name: &str,
        content: &Content,
        base_url: &str,
        is_url: bool,
    ) -> String {
        let Some(rule) = rules.get(name).and_then(Value::as_str) else {
            return String::new();
        };
        if rule.trim().is_empty() {
            return String::new();
        }
        self.field_result(rules, name, content, base_url, is_url)
            .unwrap_or_default()
    }

    fn field_result(
        &self,
        rules: &Map<String, Value>,
        name: &str,
        content: &Content,
        base_url: &str,
        is_url: bool,
    ) -> Result<String> {
        let Some(rule) = rules.get(name).and_then(Value::as_str) else {
            return Ok(String::new());
        };
        if rule.trim().is_empty() {
            return Ok(String::new());
        }
        Ok(
            rule::eval_string(&self.js, content, base_url, rule, is_url)?
                .trim()
                .to_owned(),
        )
    }

    fn parse_book_list(
        &self,
        rules: &Map<String, Value>,
        content: &Content,
        base_url: &str,
    ) -> Result<Vec<Book>> {
        let Some(list_rule) = rules.get("bookList").and_then(Value::as_str) else {
            return Ok(Vec::new());
        };
        let (reverse, list_rule) = strip_reverse(list_rule);
        let items = rule::eval_elements(&self.js, content, base_url, list_rule)?;
        let mut books = Vec::new();
        for item in &items {
            let name = self.field(rules, "name", item, base_url, false);
            let book_url = self.field(rules, "bookUrl", item, base_url, true);
            if name.is_empty() && book_url.is_empty() {
                continue;
            }
            books.push(Book {
                name,
                author: self.field(rules, "author", item, base_url, false),
                book_url,
                cover_url: self.field(rules, "coverUrl", item, base_url, true),
                intro: self.field(rules, "intro", item, base_url, false),
                kind: self.field(rules, "kind", item, base_url, false),
                last_chapter: self.field(rules, "lastChapter", item, base_url, false),
                word_count: self.field(rules, "wordCount", item, base_url, false),
                toc_url: String::new(),
            });
        }
        if reverse {
            books.reverse();
        }
        // Dedup by bookUrl+name preserving order.
        let mut seen = std::collections::BTreeSet::new();
        books.retain(|b| seen.insert(format!("{}\n{}", b.book_url, b.name)));
        Ok(books)
    }

    pub fn search(&self, keyword: &str, page: u32) -> Result<Vec<Book>> {
        let (search_url, base) = {
            let shared = self.shared.borrow();
            (
                shared.source.search_url.clone().unwrap_or_default(),
                shared.source.book_source_url.clone(),
            )
        };
        if search_url.trim().is_empty() {
            return Err(NovelaError::InvalidSource("missing searchUrl".into()));
        }
        let resp = self.fetch_url_rule(&search_url, &base, keyword, page)?;
        let content = Content::Text(resp.body);
        let rules = self.rule_map("search");
        let books = self.parse_book_list(&rules, &content, &resp.url)?;
        if books.is_empty() {
            // Single-book detail page fallback when bookUrlPattern matches.
            let pattern = self.shared.borrow().source.book_url_pattern.clone();
            if pattern.is_some() {
                if let Ok(info) = self.book_info_from_content(&content, &resp.url) {
                    if !info.name.is_empty() {
                        return Ok(vec![info]);
                    }
                }
            }
        }
        Ok(books)
    }

    pub fn explore_tabs(&self) -> Result<Vec<(String, String)>> {
        let (explore_url, base) = {
            let shared = self.shared.borrow();
            (
                shared.source.explore_url.clone().unwrap_or_default(),
                shared.source.book_source_url.clone(),
            )
        };
        let raw = explore_url.trim();
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let text = if raw.to_ascii_lowercase().starts_with("@js:")
            || raw.to_ascii_lowercase().starts_with("<js>")
            || raw.contains("JSON.stringify(")
            || (!raw.starts_with('[') && !raw.contains("::"))
        {
            // Dynamic explore: evaluate as JS (with @js: stripped by rule eval).
            let content = Content::Text(String::new());
            {
                let mut shared = self.shared.borrow_mut();
                shared.base_url = base.clone();
                shared.page = 1;
            }
            let value = if raw.to_ascii_lowercase().starts_with("@js:")
                || raw.to_ascii_lowercase().starts_with("<js>")
            {
                let evaluated = rule::eval_string(&self.js, &content, &base, raw, false)?;
                Value::String(evaluated)
            } else {
                self.js.eval(raw, &content, &content)?
            };
            value_string(&value)
        } else {
            raw.to_owned()
        };
        parse_explore_tabs(&text)
    }

    pub fn explore(&self, tab_url: &str, page: u32) -> Result<Vec<Book>> {
        let base = self.shared.borrow().source.book_source_url.clone();
        let resp = self.fetch_url_rule(tab_url, &base, "", page)?;
        let content = Content::Text(resp.body);
        let mut rules = self.rule_map("explore");
        if rules.is_empty() {
            rules = self.rule_map("search");
        }
        self.parse_book_list(&rules, &content, &resp.url)
    }

    pub fn book_info(&self, book: &Book) -> Result<Book> {
        {
            let mut shared = self.shared.borrow_mut();
            shared.book = json!({
                "name": book.name, "author": book.author, "bookUrl": book.book_url,
                "coverUrl": book.cover_url, "intro": book.intro, "kind": book.kind,
                "lastChapter": book.last_chapter, "tocUrl": book.toc_url,
                "origin": shared.source.book_source_url.clone(),
                "originName": shared.source.book_source_name.clone(),
                "type": shared.source.book_source_type
            });
        }
        let base = self.shared.borrow().source.book_source_url.clone();
        let resp = self.fetch_url_rule(&book.book_url, &base, "", 1)?;
        let content = Content::Text(resp.body);
        let mut info = self.book_info_from_content(&content, &resp.url)?;
        if info.name.is_empty() {
            info.name = book.name.clone();
        }
        if info.author.is_empty() {
            info.author = book.author.clone();
        }
        if info.cover_url.is_empty() {
            info.cover_url = book.cover_url.clone();
        }
        info.book_url = book.book_url.clone();
        if info.toc_url.is_empty() {
            info.toc_url = resp.url.clone();
        }
        {
            let mut shared = self.shared.borrow_mut();
            shared.book = json!({
                "name": info.name, "author": info.author, "bookUrl": info.book_url,
                "coverUrl": info.cover_url, "intro": info.intro, "kind": info.kind,
                "lastChapter": info.last_chapter, "tocUrl": info.toc_url,
                "origin": shared.source.book_source_url.clone(),
                "originName": shared.source.book_source_name.clone(),
                "type": shared.source.book_source_type
            });
        }
        Ok(info)
    }

    fn book_info_from_content(&self, content: &Content, base_url: &str) -> Result<Book> {
        let rules = self.rule_map("info");
        let mut current = content.clone();
        if let Some(init) = rules.get("init").and_then(Value::as_str) {
            if !init.trim().is_empty() {
                let evaluated = rule::eval_string(&self.js, &current, base_url, init, false)?;
                if !evaluated.trim().is_empty() {
                    current = Content::Text(evaluated);
                }
            }
        }
        Ok(Book {
            name: self.field(&rules, "name", &current, base_url, false),
            author: self.field(&rules, "author", &current, base_url, false),
            book_url: base_url.to_owned(),
            cover_url: self.field(&rules, "coverUrl", &current, base_url, true),
            intro: self.field(&rules, "intro", &current, base_url, false),
            kind: self.field(&rules, "kind", &current, base_url, false),
            last_chapter: self.field(&rules, "lastChapter", &current, base_url, false),
            word_count: self.field(&rules, "wordCount", &current, base_url, false),
            toc_url: self.field(&rules, "tocUrl", &current, base_url, true),
        })
    }

    pub fn toc(&self, book: &Book) -> Result<Vec<Chapter>> {
        let rules = self.rule_map("toc");
        if let Some(pre) = rules.get("preUpdateJs").and_then(Value::as_str) {
            if !pre.trim().is_empty() {
                let content = Content::Text(String::new());
                let _ = rule::eval_string(&self.js, &content, &book.toc_url, pre, false);
            }
        }
        let base = self.shared.borrow().source.book_source_url.clone();
        let toc_url = if book.toc_url.is_empty() {
            book.book_url.clone()
        } else {
            book.toc_url.clone()
        };
        let mut chapters = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        let mut next_urls = vec![toc_url];
        let mut pages = 0;
        while let Some(url) = next_urls.first().cloned() {
            next_urls.remove(0);
            if !visited.insert(url.clone()) || pages >= 20 {
                break;
            }
            pages += 1;
            let resp = self.fetch_url_rule(&url, &base, "", 1)?;
            let content = Content::Text(resp.body);
            let page_chapters = self.parse_chapters(&rules, &content, &resp.url, chapters.len())?;
            chapters.extend(page_chapters);
            if let Some(next_rule) = rules.get("nextTocUrl").and_then(Value::as_str) {
                if !next_rule.trim().is_empty() {
                    let next = rule::eval_list(&self.js, &content, &resp.url, next_rule, true)
                        .unwrap_or_default();
                    if next.len() == 1 {
                        if !visited.contains(&next[0]) {
                            next_urls = next;
                        }
                    } else if next.len() > 1 {
                        // Parallel pages in Legado; sequential here, no recursion.
                        for extra in next {
                            if visited.insert(extra.clone()) && pages < 20 {
                                pages += 1;
                                if let Ok(resp2) = self.fetch_url_rule(&extra, &base, "", 1) {
                                    let content2 = Content::Text(resp2.body);
                                    if let Ok(mut more) = self.parse_chapters(
                                        &rules,
                                        &content2,
                                        &resp2.url,
                                        chapters.len(),
                                    ) {
                                        chapters.append(&mut more);
                                    }
                                }
                            }
                        }
                        break;
                    }
                }
            }
        }
        if let Some(format_js) = rules.get("formatJs").and_then(Value::as_str) {
            if !format_js.trim().is_empty() {
                for chapter in &mut chapters {
                    let content = Content::Text(chapter.title.clone());
                    if let Ok(title) =
                        rule::eval_string(&self.js, &content, &chapter.url, format_js, false)
                    {
                        if !title.trim().is_empty() {
                            chapter.title = title.trim().to_owned();
                        }
                    }
                }
            }
        }
        for (i, chapter) in chapters.iter_mut().enumerate() {
            chapter.index = i;
        }
        Ok(chapters)
    }

    fn parse_chapters(
        &self,
        rules: &Map<String, Value>,
        content: &Content,
        base_url: &str,
        offset: usize,
    ) -> Result<Vec<Chapter>> {
        let Some(list_rule) = rules.get("chapterList").and_then(Value::as_str) else {
            return Ok(Vec::new());
        };
        let (reverse, list_rule) = strip_reverse(list_rule);
        let items = rule::eval_elements(&self.js, content, base_url, list_rule)?;
        let mut chapters = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let title = self.field(rules, "chapterName", item, base_url, false);
            if title.is_empty() {
                continue;
            }
            let is_volume = self.field(rules, "isVolume", item, base_url, false) == "true";
            let mut url = self.field(rules, "chapterUrl", item, base_url, true);
            if url.is_empty() || url == base_url {
                url = if is_volume {
                    format!("{title}{}", offset + i)
                } else {
                    base_url.to_owned()
                };
            }
            chapters.push(Chapter {
                title,
                url,
                index: offset + i,
                is_volume,
                is_vip: self.field(rules, "isVip", item, base_url, false) == "true",
                is_pay: self.field(rules, "isPay", item, base_url, false) == "true",
            });
        }
        if reverse {
            chapters.reverse();
        }
        let mut seen = std::collections::BTreeSet::new();
        chapters.retain(|c| seen.insert(format!("{}\n{}", c.title, c.url)));
        Ok(chapters)
    }

    pub fn content(
        &self,
        book: &Book,
        chapter: &Chapter,
        next_chapter_url: &str,
    ) -> Result<String> {
        {
            let mut shared = self.shared.borrow_mut();
            shared.chapter = json!({
                "title": chapter.title, "url": chapter.url, "index": chapter.index,
                "isVolume": chapter.is_volume, "isVip": chapter.is_vip,
                "nextChapterUrl": next_chapter_url, "bookUrl": book.book_url
            });
        }
        let rules = self.rule_map("content");
        let base = self.shared.borrow().source.book_source_url.clone();
        let mut parts = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        let mut next_urls = vec![chapter.url.clone()];
        let mut pages = 0;
        while let Some(url) = next_urls.first().cloned() {
            next_urls.remove(0);
            if !visited.insert(url.clone()) || pages >= 20 {
                break;
            }
            pages += 1;
            let page_started = std::time::Instant::now();
            let resp = self.fetch_url_rule(&url, &base, "", 1)?;
            let fetch_ms = page_started.elapsed().as_millis();
            let content = Content::Text(resp.body);
            let rule_started = std::time::Instant::now();
            let text = self.field_result(&rules, "content", &content, &resp.url, false)?;
            self.shared.borrow_mut().http.profile.push(format!(
                "content_page={} fetch_ms={} rule_ms={} chars={}",
                pages,
                fetch_ms,
                rule_started.elapsed().as_millis(),
                text.chars().count()
            ));
            if !text.is_empty() {
                parts.push(text);
            }
            if let Some(next_rule) = rules.get("nextContentUrl").and_then(Value::as_str) {
                if !next_rule.trim().is_empty() {
                    let next = rule::eval_list(&self.js, &content, &resp.url, next_rule, true)
                        .unwrap_or_default();
                    let next: Vec<String> = next
                        .into_iter()
                        .filter(|u| u != next_chapter_url && !visited.contains(u))
                        .collect();
                    if next.len() == 1 {
                        next_urls = next;
                    } else if next.len() > 1 {
                        for extra in next.into_iter().take(4) {
                            if visited.insert(extra.clone()) {
                                if let Ok(resp2) = self.fetch_url_rule(&extra, &base, "", 1) {
                                    let content2 = Content::Text(resp2.body);
                                    let text2 = self.field_result(
                                        &rules, "content", &content2, &resp2.url, false,
                                    )?;
                                    if !text2.is_empty() {
                                        parts.push(text2);
                                    }
                                }
                            }
                        }
                        break;
                    }
                }
            }
        }
        let mut text = parts.join("\n");
        if let Some(replace) = rules.get("replaceRegex").and_then(Value::as_str) {
            if !replace.trim().is_empty() && !replace.contains("@js:") {
                text = apply_replace_regex_rule(&text, replace);
            }
        }
        Ok(text)
    }
}

fn apply_replace_regex_rule(text: &str, rule: &str) -> String {
    // replaceRegex is either "pattern##replacement" or a bare pattern.
    if let Some((pattern, replacement)) = rule.split_once("##") {
        rule::replace_regex(text, pattern, replacement, false)
    } else {
        rule::replace_regex(text, rule, "", false)
    }
}

fn strip_reverse(rule: &str) -> (bool, &str) {
    let trimmed = rule.trim_start();
    if let Some(rest) = trimmed.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = trimmed.strip_prefix('+') {
        (false, rest)
    } else {
        (false, trimmed)
    }
}

pub fn header_map(shared: &Rc<RefCell<Shared>>) -> Result<BTreeMap<String, String>> {
    if let Some(cached) = &shared.borrow().header_map_cache {
        return Ok(cached.clone());
    }
    let (header_raw, login_header, base) = {
        let shared = shared.borrow();
        (
            shared.source.header.clone().unwrap_or_default(),
            shared.login_header.clone(),
            shared.source.book_source_url.clone(),
        )
    };
    let mut map = BTreeMap::new();
    let header_text = if header_raw.trim().is_empty() {
        String::new()
    } else if header_raw.trim().to_ascii_lowercase().starts_with("@js:")
        || header_raw.trim().to_ascii_lowercase().starts_with("<js>")
    {
        let js = crate::js::current_js()
            .ok_or_else(|| NovelaError::JsRuntime("header JS outside engine".into()))?;
        let content = Content::Text(String::new());
        rule::eval_string(&js, &content, &base, &header_raw, false)?
    } else {
        header_raw
    };
    if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&header_text) {
        for (k, v) in obj {
            map.insert(k, value_string(&v));
        }
    }
    if !login_header.trim().is_empty() {
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&login_header) {
            for (k, v) in obj {
                map.insert(k, value_string(&v));
            }
        }
    }
    if !map.keys().any(|k| k.eq_ignore_ascii_case("user-agent")) {
        map.insert("User-Agent".into(), crate::http::DEFAULT_UA.to_owned());
    }
    shared.borrow_mut().header_map_cache = Some(map.clone());
    Ok(map)
}

fn split_url_options(rule: &str) -> (String, Option<Map<String, Value>>) {
    // First comma followed by { starts options (Legado paramPattern).
    let bytes = rule.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b',' {
            let mut j = i + 1;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'{' {
                let options_text = &rule[j..];
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(options_text) {
                    return (rule[..i].to_owned(), Some(map));
                }
                // Lenient: try to fix single quotes / unquoted keys minimally.
                let fixed = options_text.replace('\'', "\"");
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&fixed) {
                    return (rule[..i].to_owned(), Some(map));
                }
            }
        }
        i += 1;
    }
    (rule.to_owned(), None)
}

fn replace_page_choices(rule: &str, page: u32) -> String {
    let mut out = String::new();
    let mut rest = rule;
    loop {
        let Some(start) = rest.find('<') else {
            out.push_str(rest);
            break;
        };
        let Some(end_rel) = rest[start..].find('>') else {
            out.push_str(rest);
            break;
        };
        let inner = &rest[start + 1..start + end_rel];
        if inner.contains(',') && !inner.contains(' ') && !inner.contains('/') {
            out.push_str(&rest[..start]);
            let choices: Vec<&str> = inner.split(',').collect();
            let idx = (page.max(1) as usize - 1).min(choices.len() - 1);
            out.push_str(choices[idx]);
            rest = &rest[start + end_rel + 1..];
        } else {
            out.push_str(&rest[..start + end_rel + 1]);
            rest = &rest[start + end_rel + 1..];
        }
    }
    out
}

fn find_template_end(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i + 1 < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q && bytes[i - 1] != b'\\' {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' | b'`' => quote = Some(b),
                b'{' => depth += 1,
                b'}' => {
                    if depth == 0 && bytes[i + 1] == b'}' {
                        return Some(i);
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn form_encode(text: &str, charset: Option<&str>) -> String {
    // Already-encoded values stay as-is.
    if text.contains('%') && !text.contains(' ') {
        return text.to_owned();
    }
    let bytes = encode_text(text, charset);
    let mut out = String::new();
    for byte in bytes {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn encode_url_query(url: &str, charset: Option<&str>) -> String {
    // Percent-encode non-ASCII and spaces in path/query using the source
    // charset (GBK search keywords etc.), preserving existing escapes.
    let mut out = String::new();
    for ch in url.chars() {
        if ch.is_ascii() && ch != ' ' {
            out.push(ch);
        } else if ch == ' ' {
            out.push_str("%20");
        } else {
            for byte in encode_text(&ch.to_string(), charset) {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

fn parse_explore_tabs(text: &str) -> Result<Vec<(String, String)>> {
    let trimmed = text.trim();
    if trimmed.starts_with('[') {
        let value: Value = serde_json::from_str(trimmed)
            .map_err(|e| NovelaError::InvalidSource(format!("exploreUrl JSON: {e}")))?;
        let mut tabs = Vec::new();
        if let Value::Array(items) = value {
            for item in items {
                let title = item.get("title").map(value_string).unwrap_or_default();
                let url = item.get("url").map(value_string).unwrap_or_default();
                let kind = item.get("type").map(value_string).unwrap_or_default();
                if !url.trim().is_empty() && (kind.is_empty() || kind == "url") {
                    tabs.push((title, url));
                }
            }
        }
        return Ok(tabs);
    }
    let mut tabs = Vec::new();
    let parts: Vec<&str> = if trimmed.lines().filter(|line| line.contains("::")).count() > 1 {
        trimmed.lines().collect()
    } else {
        trimmed.split("&&").collect()
    };
    for part in parts {
        let part = part.trim().trim_end_matches("&&").trim();
        if let Some((title, url)) = part.split_once("::") {
            let url = url.trim();
            if !url.is_empty() {
                tabs.push((title.trim().to_owned(), url.to_owned()));
            }
        }
    }
    Ok(tabs)
}
