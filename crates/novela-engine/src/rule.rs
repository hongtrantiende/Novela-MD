use crate::http::absolutize;
use crate::js::{value_string, JsInner};
use crate::shared::Content;
use novela_core::{NovelaError, Result};
use scraper::{ElementRef, Html, Selector};
use serde_json::Value;
use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
enum Segment {
    Rule(String),
    Js(String),
    WebJs(String),
}

fn split_segments(rule: &str) -> Vec<Segment> {
    let mut segments = Vec::new();
    let mut rest = rule;
    loop {
        let lower = rest.to_ascii_lowercase();
        let js_at = lower.find("<js>");
        let at_js = lower.find("@js:");
        let web_js = lower.find("@webjs:");
        let candidates = [
            js_at.map(|i| (i, 0)),
            at_js.map(|i| (i, 1)),
            web_js.map(|i| (i, 2)),
        ];
        let Some((idx, kind)) = candidates.into_iter().flatten().min_by_key(|(i, _)| *i) else {
            if !rest.is_empty() {
                segments.push(Segment::Rule(rest.to_owned()));
            }
            break;
        };
        if idx > 0 {
            segments.push(Segment::Rule(rest[..idx].to_owned()));
        }
        match kind {
            0 => {
                let after = &rest[idx + 4..];
                let end = after
                    .to_ascii_lowercase()
                    .find("</js>")
                    .unwrap_or(after.len());
                segments.push(Segment::Js(after[..end].to_owned()));
                rest = if end + 5 <= after.len() {
                    &after[end + 5..]
                } else {
                    ""
                };
            }
            1 => {
                segments.push(Segment::Js(rest[idx + 4..].to_owned()));
                break;
            }
            _ => {
                segments.push(Segment::WebJs(rest[idx + 7..].to_owned()));
                break;
            }
        }
    }
    if segments.is_empty() {
        segments.push(Segment::Rule(String::new()));
    }
    segments
}

pub fn eval_string(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
    is_url: bool,
) -> Result<String> {
    if rule.trim().is_empty() {
        return Ok(String::new());
    }
    let mut current = content.clone();
    let src = content.clone();
    for segment in split_segments(rule) {
        current = match segment {
            Segment::Js(code) => {
                let value = js.eval(&code, &current, &src)?;
                Content::from_value(value)
            }
            Segment::WebJs(_) => {
                return Err(NovelaError::UnsupportedApi(
                    "@webjs: (Android WebView host capability)".into(),
                ))
            }
            Segment::Rule(text) => {
                let values = eval_rule_branch_values(js, &current, base_url, &text, false)?;
                Content::Text(values.join("\n"))
            }
        };
    }
    let mut out = current.text();
    if out.contains('&') {
        out = html_unescape(&out);
    }
    if is_url {
        if out.trim().is_empty() {
            return Ok(base_url.to_owned());
        }
        out = absolutize(base_url, out.lines().next().unwrap_or_default().trim());
    }
    Ok(out)
}

pub fn eval_list(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
    is_url: bool,
) -> Result<Vec<String>> {
    if rule.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut current = content.clone();
    let src = content.clone();
    let segments = split_segments(rule);
    let mut last_values: Option<Vec<String>> = None;
    for (i, segment) in segments.iter().enumerate() {
        let is_last = i + 1 == segments.len();
        match segment {
            Segment::Js(code) => {
                let value = js.eval(code, &current, &src)?;
                if is_last {
                    last_values = Some(value_to_string_list(&value));
                }
                current = Content::from_value(value);
            }
            Segment::WebJs(_) => {
                return Err(NovelaError::UnsupportedApi(
                    "@webjs: (Android WebView host capability)".into(),
                ))
            }
            Segment::Rule(text) => {
                let values = eval_rule_branch_values(js, &current, base_url, text, false)?;
                if is_last {
                    last_values = Some(values.clone());
                }
                current = Content::Text(values.join("\n"));
            }
        }
    }
    let mut values = last_values.unwrap_or_else(|| {
        current
            .text()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    });
    values.retain(|v| !v.trim().is_empty());
    if is_url {
        let mut seen = std::collections::BTreeSet::new();
        values = values
            .into_iter()
            .map(|v| absolutize(base_url, v.trim()))
            .filter(|v| seen.insert(v.clone()))
            .collect();
    }
    Ok(values)
}

pub fn eval_elements(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
) -> Result<Vec<Content>> {
    if rule.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut current = content.clone();
    let src = content.clone();
    let segments = split_segments(rule);
    for (i, segment) in segments.iter().enumerate() {
        let is_last = i + 1 == segments.len();
        match segment {
            Segment::Js(code) => {
                let value = js.eval(code, &current, &src)?;
                if is_last {
                    return Ok(value_to_elements(&value));
                }
                current = Content::from_value(value);
            }
            Segment::WebJs(_) => {
                return Err(NovelaError::UnsupportedApi(
                    "@webjs: (Android WebView host capability)".into(),
                ))
            }
            Segment::Rule(text) => {
                if is_last {
                    return eval_rule_branch_elements(js, &current, base_url, text);
                }
                let values = eval_rule_branch_values(js, &current, base_url, text, false)?;
                current = Content::Text(values.join("\n"));
            }
        }
    }
    Ok(Vec::new())
}

fn value_to_string_list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().map(value_string).collect(),
        Value::Null => Vec::new(),
        Value::String(s) => s.lines().map(str::to_owned).collect(),
        other => vec![value_string(other)],
    }
}

fn value_to_elements(value: &Value) -> Vec<Content> {
    match value {
        Value::Array(items) => items.iter().cloned().map(Content::from_value).collect(),
        Value::Null => Vec::new(),
        other => vec![Content::from_value(other.clone())],
    }
}

/// Split on the first top-level operator kind encountered (||, && or %%),
/// respecting brackets and quotes like Legado's RuleAnalyzer.
fn split_operator(rule: &str) -> Option<(&'static str, Vec<String>)> {
    let bytes = rule.as_bytes();
    let mut depth_bracket = 0i32;
    let mut depth_paren = 0i32;
    let mut quote: Option<u8> = None;
    let mut found: Option<&'static str> = None;
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q && (i == 0 || bytes[i - 1] != b'\\') {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'[' => depth_bracket += 1,
            b']' => depth_bracket -= 1,
            b'(' => depth_paren += 1,
            b')' => depth_paren -= 1,
            _ => {}
        }
        if depth_bracket == 0 && depth_paren == 0 && i + 1 < bytes.len() {
            let op = match (bytes[i], bytes[i + 1]) {
                (b'|', b'|') => Some("||"),
                (b'&', b'&') => Some("&&"),
                (b'%', b'%') => Some("%%"),
                _ => None,
            };
            if let Some(op) = op {
                match found {
                    None => {
                        found = Some(op);
                        parts.push(rule[start..i].to_owned());
                        start = i + 2;
                        i += 2;
                        continue;
                    }
                    Some(existing) if existing == op => {
                        parts.push(rule[start..i].to_owned());
                        start = i + 2;
                        i += 2;
                        continue;
                    }
                    _ => {}
                }
            }
        }
        i += 1;
    }
    found.map(|op| {
        parts.push(rule[start..].to_owned());
        (op, parts)
    })
}

fn eval_rule_branch_values(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
    elements: bool,
) -> Result<Vec<String>> {
    let _ = elements;
    if let Some((op, branches)) = split_operator(rule) {
        match op {
            "||" => {
                for branch in branches {
                    let values = eval_single_rule_values(js, content, base_url, &branch)?;
                    if values.iter().any(|v| !v.trim().is_empty()) {
                        return Ok(values);
                    }
                }
                return Ok(Vec::new());
            }
            "&&" => {
                let mut out = Vec::new();
                for branch in branches {
                    out.extend(eval_single_rule_values(js, content, base_url, &branch)?);
                }
                return Ok(out);
            }
            "%%" => {
                let lists: Vec<Vec<String>> = branches
                    .iter()
                    .map(|b| eval_single_rule_values(js, content, base_url, b))
                    .collect::<Result<_>>()?;
                return Ok(interleave(lists));
            }
            _ => unreachable!(),
        }
    }
    eval_single_rule_values(js, content, base_url, rule)
}

fn eval_rule_branch_elements(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
) -> Result<Vec<Content>> {
    if let Some((op, branches)) = split_operator(rule) {
        match op {
            "||" => {
                for branch in branches {
                    let items = eval_single_rule_elements(js, content, base_url, &branch)?;
                    if !items.is_empty() {
                        return Ok(items);
                    }
                }
                return Ok(Vec::new());
            }
            "&&" => {
                let mut out = Vec::new();
                for branch in branches {
                    out.extend(eval_single_rule_elements(js, content, base_url, &branch)?);
                }
                return Ok(out);
            }
            "%%" => {
                let lists: Vec<Vec<Content>> = branches
                    .iter()
                    .map(|b| eval_single_rule_elements(js, content, base_url, b))
                    .collect::<Result<_>>()?;
                let mut out = Vec::new();
                let max = lists.iter().map(Vec::len).max().unwrap_or(0);
                for i in 0..max {
                    for list in &lists {
                        if let Some(item) = list.get(i) {
                            out.push(item.clone());
                        }
                    }
                }
                return Ok(out);
            }
            _ => unreachable!(),
        }
    }
    eval_single_rule_elements(js, content, base_url, rule)
}

fn interleave(lists: Vec<Vec<String>>) -> Vec<String> {
    let mut out = Vec::new();
    let max = lists.iter().map(Vec::len).max().unwrap_or(0);
    for i in 0..max {
        for list in &lists {
            if let Some(v) = list.get(i) {
                out.push(v.clone());
            }
        }
    }
    out
}

struct PreparedRule {
    rule: String,
    replace: Option<(String, String, bool)>,
}

fn prepare_rule(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
) -> Result<PreparedRule> {
    let mut rule = rule.trim().to_owned();
    // @put:{"k":"rule"} prefix
    if let Some(rest) = rule.strip_prefix("@put:") {
        if let Some(end) = matching_brace(rest) {
            let put_json = &rest[..=end];
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(put_json) {
                for (k, v) in map {
                    let value = eval_string(js, content, base_url, &value_string(&v), false)?;
                    js.shared.borrow_mut().vars.insert(k, value);
                }
            }
            rule = rest[end + 1..].trim().to_owned();
        }
    }
    // Capture-group substitution for regex all-in-one items.
    if let Content::Groups(groups) = content {
        for (i, group) in groups.iter().enumerate() {
            rule = rule.replace(&format!("${i}"), group);
        }
    }
    // {{expr}} and @get:{k} interpolation.
    rule = interpolate(js, content, base_url, &rule)?;
    // ##replace##replacement[###]
    let mut replace = None;
    if let Some(idx) = find_replace_split(&rule) {
        let (head, tail) = rule.split_at(idx);
        let tail = &tail[2..];
        let parts: Vec<&str> = tail.splitn(3, "##").collect();
        let pattern = parts.first().copied().unwrap_or_default().to_owned();
        let replacement = parts.get(1).copied().unwrap_or_default().to_owned();
        let first_only = parts.len() > 2;
        replace = Some((pattern, replacement, first_only));
        rule = head.to_owned();
    }
    Ok(PreparedRule { rule, replace })
}

fn matching_brace(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' if i == 0 || text.as_bytes()[i - 1] != b'\\' => quote = !quote,
            '{' if !quote => depth += 1,
            '}' if !quote => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn find_replace_split(rule: &str) -> Option<usize> {
    // First ## outside brackets/quotes.
    let bytes = rule.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i + 1 < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'\'' | b'"' => quote = Some(b),
                b'[' | b'(' => depth += 1,
                b']' | b')' => depth -= 1,
                b'#' if depth == 0 && bytes[i + 1] == b'#' => return Some(i),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn interpolate(js: &Rc<JsInner>, content: &Content, base_url: &str, rule: &str) -> Result<String> {
    let mut out = String::new();
    let mut rest = rule;
    loop {
        let brace = rest.find("{{");
        let get = rest.find("@get:{");
        let next = [brace.map(|i| (i, 0)), get.map(|i| (i, 1))]
            .into_iter()
            .flatten()
            .min_by_key(|(i, _)| *i);
        let Some((idx, kind)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..idx]);
        if kind == 1 {
            let after = &rest[idx + 6..];
            let Some(end) = after.find('}') else {
                out.push_str(&rest[idx..]);
                break;
            };
            let key = &after[..end];
            let value = js
                .shared
                .borrow()
                .vars
                .get(key)
                .cloned()
                .unwrap_or_default();
            out.push_str(&value);
            rest = &after[end + 1..];
        } else {
            let after = &rest[idx + 2..];
            let Some(end) = find_template_end(after) else {
                out.push_str(&rest[idx..]);
                break;
            };
            let expr = after[..end].trim();
            let value = if expr.starts_with('@')
                || expr.starts_with("$.")
                || expr.starts_with("$[")
                || expr.starts_with("//")
            {
                eval_string(js, content, base_url, expr, false)?
            } else {
                let v = js.eval(expr, content, content)?;
                value_string(&v)
            };
            out.push_str(&value);
            rest = &after[end + 2..];
        }
    }
    Ok(out)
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

fn apply_replace(values: Vec<String>, replace: &Option<(String, String, bool)>) -> Vec<String> {
    let Some((pattern, replacement, first_only)) = replace else {
        return values;
    };
    values
        .into_iter()
        .map(|value| replace_regex(&value, pattern, replacement, *first_only))
        .collect()
}

pub fn replace_regex(value: &str, pattern: &str, replacement: &str, first_only: bool) -> String {
    let Ok(regex) = fancy_regex::Regex::new(pattern) else {
        return value.replace(pattern, replacement);
    };
    if first_only {
        match regex.find(value) {
            Ok(Some(m)) => {
                let replaced = regex.replace(m.as_str(), replacement);
                replaced.into_owned()
            }
            _ => String::new(),
        }
    } else {
        regex.replace_all(value, replacement).into_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    Html,
    Json,
    XPath,
    #[allow(dead_code)]
    Regex,
}

fn detect_mode(content: &Content, rule: &str) -> (Mode, String) {
    let trimmed = rule.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("@css:") {
        return (Mode::Html, trimmed.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("@@") {
        return (Mode::Html, rest.to_owned());
    }
    if lower.starts_with("@xpath:") {
        return (Mode::XPath, trimmed[7..].to_owned());
    }
    if lower.starts_with("@json:") {
        return (Mode::Json, trimmed[6..].to_owned());
    }
    if trimmed.starts_with("$.") || trimmed.starts_with("$[") || trimmed == "$" {
        return (Mode::Json, trimmed.to_owned());
    }
    if trimmed.starts_with('/') {
        return (Mode::XPath, trimmed.to_owned());
    }
    if matches!(content, Content::Json(_)) {
        // Bare field name on a JSON item, or JSONPath without $.
        return (Mode::Json, trimmed.to_owned());
    }
    (Mode::Html, trimmed.to_owned())
}

fn eval_single_rule_values(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
) -> Result<Vec<String>> {
    let prepared = prepare_rule(js, content, base_url, rule)?;
    if prepared.rule.trim().is_empty() {
        return Ok(Vec::new());
    }
    // JS-object / JSON item bare field access.
    if let Content::Json(Value::Object(map)) = content {
        let key = prepared.rule.trim();
        if !key.starts_with('$') && !key.contains('@') && !key.contains(' ') {
            if let Some(value) = map.get(key) {
                return Ok(apply_replace(vec![value_string(value)], &prepared.replace));
            }
        }
    }
    let (mode, rule_text) = detect_mode(content, &prepared.rule);
    let values = match mode {
        Mode::Html => html_values(content, &rule_text),
        Mode::Json => json_values(content, &rule_text),
        Mode::XPath => xpath_values(content, &rule_text),
        Mode::Regex => Vec::new(),
    };
    Ok(apply_replace(values, &prepared.replace))
}

fn eval_single_rule_elements(
    js: &Rc<JsInner>,
    content: &Content,
    base_url: &str,
    rule: &str,
) -> Result<Vec<Content>> {
    let prepared = prepare_rule(js, content, base_url, rule)?;
    let rule_text = prepared.rule.trim();
    if rule_text.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(regex_rule) = rule_text.strip_prefix(':') {
        return Ok(regex_elements(content, regex_rule));
    }
    let (mode, text) = detect_mode(content, rule_text);
    Ok(match mode {
        Mode::Html => html_elements(content, &text)
            .into_iter()
            .map(Content::Text)
            .collect(),
        Mode::Json => json_elements(content, &text),
        Mode::XPath => xpath_elements(content, &text)
            .into_iter()
            .map(Content::Text)
            .collect(),
        Mode::Regex => regex_elements(content, &text),
    })
}

// ---------- HTML / JSoup legacy ----------

fn parse_html(text: &str) -> Html {
    if text.contains("<html") || text.contains("<body") || text.contains("<!DOCTYPE") {
        Html::parse_document(text)
    } else {
        Html::parse_fragment(text)
    }
}

fn split_at_segments(rule: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut start = 0;
    for (i, c) in rule.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '[' | '(' => depth += 1,
            ']' | ')' => depth -= 1,
            '@' if depth == 0 => {
                parts.push(rule[start..i].to_owned());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(rule[start..].to_owned());
    parts
}

const ATTRS: &[&str] = &[
    "text",
    "textNodes",
    "ownText",
    "html",
    "all",
    "href",
    "src",
    "data-src",
    "data-original",
    "data-lazy-src",
    "title",
    "alt",
    "value",
    "content",
    "poster",
    "data-url",
    "id",
    "class",
];

fn is_attr_segment(segment: &str) -> bool {
    let s = segment.trim();
    ATTRS.contains(&s)
        || (s.starts_with("data-") && !s.contains(' '))
        || (!s.contains([' ', '.', '#', '[', ':', '>', '+', '~'])
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            && s.len() <= 30
            && !matches!(
                s,
                "div"
                    | "span"
                    | "a"
                    | "p"
                    | "li"
                    | "ul"
                    | "img"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "table"
                    | "tr"
                    | "td"
                    | "article"
                    | "section"
                    | "body"
                    | "html"
            ))
}

struct IndexSpec {
    selector: String,
    include: Vec<i64>,
    exclude: Vec<i64>,
    range: Option<(i64, i64, i64)>,
}

fn parse_index(segment: &str) -> IndexSpec {
    let mut spec = IndexSpec {
        selector: segment.trim().to_owned(),
        include: Vec::new(),
        exclude: Vec::new(),
        range: None,
    };
    // [n, a:b:c, !n] suffix
    if let Some(open) = spec.selector.rfind('[') {
        if spec.selector.ends_with(']') {
            let inner = spec.selector[open + 1..spec.selector.len() - 1].to_owned();
            // Only treat as index if inner is numeric-ish (not attr selector).
            if inner
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ',' | ':' | '!' | '-' | ' '))
                && !inner.is_empty()
            {
                for part in inner.split(',') {
                    let part = part.trim();
                    if let Some(rest) = part.strip_prefix('!') {
                        if let Ok(n) = rest.parse() {
                            spec.exclude.push(n);
                        }
                    } else if part.contains(':') {
                        let nums: Vec<i64> = part
                            .split(':')
                            .map(|s| s.trim().parse().unwrap_or(0))
                            .collect();
                        spec.range = Some((
                            nums.first().copied().unwrap_or(0),
                            nums.get(1).copied().unwrap_or(i64::MAX),
                            nums.get(2).copied().unwrap_or(1),
                        ));
                    } else if let Ok(n) = part.parse() {
                        spec.include.push(n);
                    }
                }
                spec.selector = spec.selector[..open].trim().to_owned();
                return spec;
            }
        }
    }
    // .n / !n suffix on legacy segment (tag.div.0, class.x!1)
    for marker in ['.', '!'] {
        if let Some(pos) = spec.selector.rfind(marker) {
            let tail = &spec.selector[pos + 1..];
            if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
                // Avoid eating CSS class names: only when prefix is legacy
                // class./id./tag./text. or selector ends with a tag/class.
                let prefix = &spec.selector[..pos];
                if prefix.starts_with("class.")
                    || prefix.starts_with("id.")
                    || prefix.starts_with("tag.")
                    || prefix.starts_with("text.")
                    || marker == '!'
                {
                    if let Ok(n) = tail.parse::<i64>() {
                        if marker == '.' {
                            spec.include.push(n);
                        } else {
                            spec.exclude.push(n);
                        }
                        spec.selector = prefix.to_owned();
                        return spec;
                    }
                }
            }
        }
    }
    spec
}

fn apply_index<T: Clone>(items: Vec<T>, spec: &IndexSpec) -> Vec<T> {
    let len = items.len() as i64;
    let norm = |n: i64| if n < 0 { len + n } else { n };
    let mut out: Vec<T> = Vec::new();
    if !spec.include.is_empty() {
        for n in &spec.include {
            let i = norm(*n);
            if i >= 0 && i < len {
                out.push(items[i as usize].clone());
            }
        }
    } else if let Some((start, end, step)) = spec.range {
        let mut i = norm(start);
        let end = if end == i64::MAX { len } else { norm(end) };
        let step = if step == 0 { 1 } else { step };
        if step > 0 {
            while i < end && i < len {
                if i >= 0 {
                    out.push(items[i as usize].clone());
                }
                i += step;
            }
        } else {
            while i > end && i >= 0 {
                if i < len {
                    out.push(items[i as usize].clone());
                }
                i += step;
            }
        }
    } else {
        out = items;
    }
    if !spec.exclude.is_empty() {
        let excluded: Vec<i64> = spec.exclude.iter().map(|n| norm(*n)).collect();
        out = out
            .into_iter()
            .enumerate()
            .filter(|(i, _)| !excluded.contains(&(*i as i64)))
            .map(|(_, v)| v)
            .collect();
    }
    out
}

fn legacy_to_css(segment: &str) -> Option<String> {
    let s = segment.trim();
    if s == "children" {
        return Some(":scope > *".into());
    }
    if let Some(rest) = s.strip_prefix("class.") {
        let classes: Vec<String> = rest
            .split_whitespace()
            .map(|c| format!(".{}", css_escape(c)))
            .collect();
        return Some(classes.join(""));
    }
    if let Some(rest) = s.strip_prefix("id.") {
        return Some(format!("#{}", css_escape(rest.trim())));
    }
    if let Some(rest) = s.strip_prefix("tag.") {
        return Some(rest.trim().to_owned());
    }
    if s.starts_with("text.") {
        return None; // handled as text-contains filter
    }
    Some(s.to_owned())
}

fn css_escape(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                vec![c]
            } else {
                vec!['\\', c]
            }
        })
        .collect()
}

/// Translate jsoup pseudo selectors :eq/:lt/:gt/:first/:last/:contains.
fn translate_jsoup_pseudo(selector: &str) -> (String, Option<Pseudo>) {
    let mut pseudo = None;
    let mut out = selector.to_owned();
    for name in ["eq", "lt", "gt"] {
        let marker = format!(":{name}(");
        if let Some(start) = out.find(&marker) {
            if let Some(end_rel) = out[start..].find(')') {
                let num: i64 = out[start + marker.len()..start + end_rel]
                    .trim()
                    .parse()
                    .unwrap_or(0);
                pseudo = Some(match name {
                    "eq" => Pseudo::Eq(num),
                    "lt" => Pseudo::Lt(num),
                    _ => Pseudo::Gt(num),
                });
                out.replace_range(start..start + end_rel + 1, "");
            }
        }
    }
    for (marker, p) in [(":first", Pseudo::Eq(0)), (":last", Pseudo::Eq(-1))] {
        if out.contains(marker) && !out.contains(":first-child") && !out.contains(":last-child") {
            pseudo = Some(p);
            out = out.replace(marker, "");
        }
    }
    if out.trim().is_empty() {
        out = "*".into();
    }
    (out, pseudo)
}

#[derive(Debug, Clone, Copy)]
enum Pseudo {
    Eq(i64),
    Lt(i64),
    Gt(i64),
}

fn apply_pseudo<T: Clone>(items: Vec<T>, pseudo: Option<Pseudo>) -> Vec<T> {
    match pseudo {
        None => items,
        Some(Pseudo::Eq(n)) => {
            let len = items.len() as i64;
            let i = if n < 0 { len + n } else { n };
            if i >= 0 && i < len {
                vec![items[i as usize].clone()]
            } else {
                Vec::new()
            }
        }
        Some(Pseudo::Lt(n)) => items.into_iter().take(n.max(0) as usize).collect(),
        Some(Pseudo::Gt(n)) => items.into_iter().skip((n + 1).max(0) as usize).collect(),
    }
}

/// Jsoup `:contains(text)` / `:containsOwn(text)` are not CSS. Strip them
/// from the selector and apply them as text filters after selection. When
/// nested inside `:has(...)`, this degrades to `:has(inner)` plus a text
/// filter on the outer element, which matches the measured source usage.
fn extract_text_pseudo_filters(selector: &str) -> (String, Vec<(bool, String)>) {
    let mut out = selector.to_owned();
    let mut filters = Vec::new();
    for (marker, own_only) in [(":containsOwn(", true), (":contains(", false)] {
        while let Some(start) = out.find(marker) {
            let arg_start = start + marker.len();
            let bytes = out.as_bytes();
            let mut depth = 1i32;
            let mut quote: Option<u8> = None;
            let mut end = None;
            let mut i = arg_start;
            while i < bytes.len() {
                let b = bytes[i];
                if let Some(q) = quote {
                    if b == q && bytes[i - 1] != b'\\' {
                        quote = None;
                    }
                } else if b == b'\'' || b == b'"' {
                    quote = Some(b);
                } else if b == b'(' {
                    depth += 1;
                } else if b == b')' {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                i += 1;
            }
            let Some(end) = end else { break };
            let needle = out[arg_start..end]
                .trim()
                .trim_matches(|c| c == '\'' || c == '"')
                .to_owned();
            filters.push((own_only, needle));
            out.replace_range(start..end + 1, "");
        }
    }
    if out.trim().is_empty() {
        out = "*".into();
    }
    (out, filters)
}

fn select_in<'a>(roots: &[ElementRef<'a>], segment: &str) -> Vec<ElementRef<'a>> {
    let spec = parse_index(segment);
    let seg = spec.selector.trim();
    if let Some(needle) = seg.strip_prefix("text.") {
        let mut out = Vec::new();
        for root in roots {
            for el in root.descendants().filter_map(ElementRef::wrap) {
                if el.text().collect::<String>().contains(needle) {
                    out.push(el);
                }
            }
        }
        return apply_index(out, &spec);
    }
    let Some(css) = legacy_to_css(seg) else {
        return Vec::new();
    };
    let (css, pseudo) = translate_jsoup_pseudo(&css);
    let (css, text_filters) = extract_text_pseudo_filters(&css);
    let Ok(selector) = Selector::parse(&css) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for root in roots {
        // Include root itself when it matches (fragment item semantics).
        if selector.matches(root) {
            out.push(*root);
        }
        out.extend(root.select(&selector));
    }
    // Dedup by node id preserving order.
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|el| seen.insert(el.id()));
    if !text_filters.is_empty() {
        out.retain(|el| {
            text_filters.iter().all(|(own_only, needle)| {
                let haystack = if *own_only {
                    el.children()
                        .filter_map(|node| match node.value() {
                            scraper::Node::Text(text) => Some(text.to_string()),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    el.text().collect::<Vec<_>>().join(" ")
                };
                haystack
                    .to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
            })
        });
    }
    apply_index(apply_pseudo(out, pseudo), &spec)
}

fn element_attr_value(el: &ElementRef<'_>, attr: &str) -> Option<String> {
    match attr {
        "text" => {
            let text = el
                .text()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Some(text)
        }
        "textNodes" => {
            let mut lines = Vec::new();
            for node in el.descendants() {
                if let scraper::Node::Text(text) = node.value() {
                    let t = text.trim();
                    if !t.is_empty() {
                        lines.push(t.to_owned());
                    }
                }
            }
            Some(lines.join("\n"))
        }
        "ownText" => {
            let mut parts = Vec::new();
            for child in el.children() {
                if let scraper::Node::Text(text) = child.value() {
                    let t = text.trim();
                    if !t.is_empty() {
                        parts.push(t.to_owned());
                    }
                }
            }
            Some(parts.join(" "))
        }
        "html" => Some(strip_script_style(&el.inner_html())),
        "all" => Some(el.html()),
        other => el.value().attr(other).map(str::to_owned),
    }
}

fn strip_script_style(html: &str) -> String {
    let doc = Html::parse_fragment(html);
    // Re-serialize without script/style by text replacement on outer html of
    // those elements (good enough for content cleanup).
    let mut out = html.to_owned();
    for tag in ["script", "style"] {
        if let Ok(sel) = Selector::parse(tag) {
            for el in doc.select(&sel) {
                out = out.replace(&el.html(), "");
            }
        }
    }
    out
}

fn html_query(content: &Content, rule: &str) -> (Vec<String>, Vec<String>) {
    // Returns (values, element outer htmls)
    let text = content.text();
    let doc = parse_html(&text);
    let root = doc.root_element();
    let mut rule_text = rule.trim().to_owned();
    let lower = rule_text.to_ascii_lowercase();
    let is_css = lower.starts_with("@css:");
    if is_css {
        rule_text = rule_text[5..].trim().to_owned();
    }
    if rule_text.is_empty() {
        return (vec![doc.html()], vec![doc.html()]);
    }
    let segments = split_at_segments(&rule_text);
    let (selector_segments, attr) =
        if segments.len() > 1 && is_attr_segment(segments.last().unwrap()) {
            (
                segments[..segments.len() - 1].to_vec(),
                Some(segments.last().unwrap().trim().to_owned()),
            )
        } else if segments.len() == 1 && is_attr_segment(&segments[0]) {
            (Vec::new(), Some(segments[0].trim().to_owned()))
        } else {
            (segments, None)
        };
    // Bare-attribute rules (`href`, `@href`, `text`) apply to the item
    // element itself. For an HTML fragment item the synthetic document root
    // has no attributes, so start from the first real element instead.
    let mut current: Vec<ElementRef<'_>> = if selector_segments
        .iter()
        .all(|segment| segment.trim().is_empty())
    {
        root.descendants()
            .filter_map(ElementRef::wrap)
            .find(|el| !matches!(el.value().name(), "html" | "head" | "body"))
            .map(|el| vec![el])
            .unwrap_or_else(|| vec![root])
    } else {
        vec![root]
    };
    for segment in &selector_segments {
        if segment.trim().is_empty() {
            continue;
        }
        current = select_in(&current, segment);
        if current.is_empty() {
            break;
        }
    }
    // If selector matched only the synthetic root and rule had selectors,
    // keep it only when it truly matches; select_in already handled that.
    let elements: Vec<String> = current.iter().map(|el| el.html()).collect();
    let values = match &attr {
        Some(attr) => {
            let mut seen = std::collections::BTreeSet::new();
            current
                .iter()
                .filter_map(|el| element_attr_value(el, attr))
                .filter(|v| !v.trim().is_empty())
                .filter(|v| {
                    if attr == "text" || attr == "html" || attr == "textNodes" {
                        true
                    } else {
                        seen.insert(v.clone())
                    }
                })
                .collect()
        }
        None => current
            .iter()
            .filter_map(|el| element_attr_value(el, "text"))
            .collect(),
    };
    (values, elements)
}

fn html_values(content: &Content, rule: &str) -> Vec<String> {
    html_query(content, rule).0
}
fn html_elements(content: &Content, rule: &str) -> Vec<String> {
    html_query(content, rule).1
}

pub fn element_inner_html(html: &str) -> String {
    let doc = parse_html(html);
    doc.root_element().inner_html()
}
pub fn element_text(html: &str) -> String {
    let doc = parse_html(html);
    doc.root_element()
        .text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
pub fn element_attr(html: &str, name: &str) -> String {
    let doc = parse_html(html);
    // First element in fragment.
    for el in doc
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
    {
        if let Some(v) = el.value().attr(name) {
            return v.to_owned();
        }
    }
    String::new()
}
pub fn element_tag(html: &str) -> String {
    let doc = parse_html(html);
    doc.root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
        .next()
        .map(|el| el.value().name().to_owned())
        .unwrap_or_default()
}
pub fn element_select(html: &str, selector: &str) -> Vec<String> {
    html_elements(&Content::Text(html.to_owned()), selector)
}

// ---------- JSONPath subset (Jayway-flavoured) ----------

fn json_root(content: &Content) -> Option<Value> {
    match content {
        Content::Json(v) => Some(v.clone()),
        Content::Text(s) => serde_json::from_str(s.trim()).ok(),
        Content::Groups(_) => None,
    }
}

fn json_values(content: &Content, rule: &str) -> Vec<String> {
    // {$.path} interpolation inside a template string.
    if rule.contains("{$.") {
        let mut out = rule.to_owned();
        let mut replaced = false;
        while let Some(start) = out.find("{$.") {
            let Some(end_rel) = out[start..].find('}') else {
                break;
            };
            let path = out[start + 1..start + end_rel].to_owned();
            let values = json_values(content, &path);
            if !values.is_empty() {
                replaced = true;
            }
            out.replace_range(start..start + end_rel + 1, &values.join("\n"));
        }
        if replaced {
            return vec![out];
        }
    }
    json_elements(content, rule)
        .iter()
        .map(|c| match c {
            Content::Json(v) => value_string(v),
            other => other.text(),
        })
        .collect()
}

fn json_elements(content: &Content, rule: &str) -> Vec<Content> {
    let Some(root) = json_root(content) else {
        return Vec::new();
    };
    let rule = rule.trim();
    if rule == "$" {
        return vec![Content::Json(root)];
    }
    // Bare field / dotted path without $.
    let path = if rule.starts_with('$') {
        rule.to_owned()
    } else {
        format!("$.{rule}")
    };
    jsonpath_eval(&root, &path)
        .into_iter()
        .map(Content::Json)
        .collect()
}

fn jsonpath_eval(root: &Value, path: &str) -> Vec<Value> {
    let mut current = vec![root.clone()];
    let mut rest = path.strip_prefix('$').unwrap_or(path);
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix("..") {
            // Recursive descent: ..key or ..*
            let (key, tail) = take_path_key(after);
            let mut out = Vec::new();
            for value in &current {
                collect_recursive(value, &key, &mut out);
            }
            current = out;
            rest = tail;
        } else if let Some(after) = rest.strip_prefix('.') {
            if let Some(stripped) = after.strip_prefix('*') {
                let mut out = Vec::new();
                for value in &current {
                    match value {
                        Value::Array(items) => out.extend(items.iter().cloned()),
                        Value::Object(map) => out.extend(map.values().cloned()),
                        _ => {}
                    }
                }
                current = out;
                rest = stripped;
            } else {
                let (key, tail) = take_path_key(after);
                let mut out = Vec::new();
                for value in &current {
                    match value {
                        Value::Object(map) => {
                            if let Some(v) = map.get(&key) {
                                out.push(v.clone());
                            }
                        }
                        Value::Array(items) => {
                            for item in items {
                                if let Some(v) = item.get(&key) {
                                    out.push(v.clone());
                                }
                            }
                        }
                        _ => {}
                    }
                }
                current = out;
                rest = tail;
            }
        } else if rest.starts_with('[') {
            let Some(end) = matching_bracket(rest) else {
                break;
            };
            let inner = rest[1..end].trim();
            current = apply_json_bracket(current, inner);
            rest = &rest[end + 1..];
        } else {
            break;
        }
        if current.is_empty() {
            break;
        }
    }
    current
}

fn take_path_key(text: &str) -> (String, &str) {
    let end = text.find(['.', '[']).unwrap_or(text.len());
    (text[..end].to_owned(), &text[end..])
}

fn matching_bracket(text: &str) -> Option<usize> {
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    for (i, c) in text.char_indices() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn collect_recursive(value: &Value, key: &str, out: &mut Vec<Value>) {
    match value {
        Value::Object(map) => {
            if key == "*" {
                out.extend(map.values().cloned());
            } else if let Some(v) = map.get(key) {
                out.push(v.clone());
            }
            for v in map.values() {
                collect_recursive(v, key, out);
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_recursive(item, key, out);
            }
        }
        _ => {}
    }
}

fn apply_json_bracket(current: Vec<Value>, inner: &str) -> Vec<Value> {
    let inner = inner.trim();
    if inner == "*" {
        let mut out = Vec::new();
        for value in current {
            match value {
                Value::Array(items) => out.extend(items),
                Value::Object(map) => out.extend(map.into_values()),
                _ => {}
            }
        }
        return out;
    }
    if let Some(filter) = inner.strip_prefix("?(").and_then(|s| s.strip_suffix(')')) {
        let mut out = Vec::new();
        for value in current {
            let items = match value {
                Value::Array(items) => items,
                other => vec![other],
            };
            for item in items {
                if json_filter_match(&item, filter) {
                    out.push(item);
                }
            }
        }
        return out;
    }
    if inner.len() >= 2
        && ((inner.starts_with('\'') && inner.ends_with('\''))
            || (inner.starts_with('"') && inner.ends_with('"')))
    {
        let key = &inner[1..inner.len() - 1];
        return current.iter().filter_map(|v| v.get(key).cloned()).collect();
    }
    if inner.contains(':') {
        let parts: Vec<&str> = inner.split(':').collect();
        let start: i64 = parts
            .first()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        let end: Option<i64> = parts.get(1).and_then(|s| s.trim().parse().ok());
        let mut out = Vec::new();
        for value in current {
            if let Value::Array(items) = value {
                let len = items.len() as i64;
                let s = if start < 0 { len + start } else { start }.max(0);
                let e = end.map(|e| if e < 0 { len + e } else { e }).unwrap_or(len);
                for i in s..e.min(len) {
                    out.push(items[i as usize].clone());
                }
            }
        }
        return out;
    }
    // Index list: 0, -1, 1,2
    let mut out = Vec::new();
    for part in inner.split(',') {
        if let Ok(index) = part.trim().parse::<i64>() {
            for value in &current {
                if let Value::Array(items) = value {
                    let i = if index < 0 {
                        items.len() as i64 + index
                    } else {
                        index
                    };
                    if i >= 0 && (i as usize) < items.len() {
                        out.push(items[i as usize].clone());
                    }
                }
            }
        }
    }
    out
}

fn json_filter_match(item: &Value, filter: &str) -> bool {
    // @.field == 'x' / != / > / < / =~ / in [...]
    let filter = filter.trim();
    for op in ["==", "!=", ">=", "<=", "=~", ">", "<"] {
        if let Some((left, right)) = filter.split_once(op) {
            let left = left.trim().strip_prefix('@').unwrap_or(left.trim());
            let path = format!("${left}");
            let actual = jsonpath_eval(item, &path)
                .first()
                .map(value_string)
                .unwrap_or_default();
            let expected = right
                .trim()
                .trim_matches(|c| c == '\'' || c == '"')
                .to_owned();
            return match op {
                "==" => actual == expected,
                "!=" => actual != expected,
                "=~" => fancy_regex::Regex::new(&expected)
                    .map(|r| r.is_match(&actual).unwrap_or(false))
                    .unwrap_or(false),
                _ => {
                    let a: f64 = actual.parse().unwrap_or(0.0);
                    let b: f64 = expected.parse().unwrap_or(0.0);
                    match op {
                        ">" => a > b,
                        "<" => a < b,
                        ">=" => a >= b,
                        "<=" => a <= b,
                        _ => false,
                    }
                }
            };
        }
    }
    // Existence: @.field
    if let Some(left) = filter.strip_prefix('@') {
        return !jsonpath_eval(item, &format!("${left}")).is_empty();
    }
    false
}

// ---------- XPath subset on HTML DOM ----------

fn xpath_query(content: &Content, rule: &str) -> (Vec<String>, Vec<String>) {
    let doc = parse_html(&content.text());
    let root = doc.root_element();
    let mut path = rule.trim().to_owned();
    let mut attr: Option<String> = None;
    let mut want_text = false;
    if let Some(idx) = path.rfind("/@") {
        attr = Some(path[idx + 2..].trim().to_owned());
        path.truncate(idx);
    } else if path.ends_with("/text()") {
        want_text = true;
        path.truncate(path.len() - 7);
    }
    let descendant_first = path.starts_with("//") || path.starts_with(".//");
    let normalized = path.replace("//", "/descendant::");
    let steps: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    // Relative XPath (`./@href`, `.//a`) applies to the item element itself,
    // not the synthetic document root of an HTML fragment.
    let mut current: Vec<ElementRef<'_>> = if path.starts_with('.') {
        root.descendants()
            .filter_map(ElementRef::wrap)
            .find(|el| !matches!(el.value().name(), "html" | "head" | "body"))
            .map(|el| vec![el])
            .unwrap_or_else(|| vec![root])
    } else {
        vec![root]
    };
    for (i, step) in steps.iter().enumerate() {
        if *step == "." {
            continue;
        }
        let (raw_tag, predicate) = parse_xpath_step(step);
        let (descendant, tag) = match raw_tag.strip_prefix("descendant::") {
            Some(tag) => (true, tag.to_owned()),
            None => (i == 0 && descendant_first, raw_tag),
        };
        let mut out = Vec::new();
        for node in &current {
            let candidates: Vec<ElementRef<'_>> = if descendant {
                node.descendants().filter_map(ElementRef::wrap).collect()
            } else {
                node.children().filter_map(ElementRef::wrap).collect()
            };
            let mut matched: Vec<ElementRef<'_>> = candidates
                .into_iter()
                .filter(|el| tag == "*" || el.value().name() == tag)
                .filter(|el| xpath_predicate(el, predicate.as_deref()))
                .collect();
            // Positional predicate [n] is per-parent in XPath; approximate
            // with per-context position.
            if let Some(pred) = &predicate {
                if let Ok(n) = pred.trim().parse::<usize>() {
                    matched = matched
                        .into_iter()
                        .nth(n.saturating_sub(1))
                        .into_iter()
                        .collect();
                }
            }
            out.extend(matched);
        }
        current = out;
        if current.is_empty() {
            break;
        }
    }
    let elements: Vec<String> = current.iter().map(|el| el.html()).collect();
    let values = if let Some(attr) = attr {
        current
            .iter()
            .filter_map(|el| el.value().attr(&attr).map(str::to_owned))
            .collect()
    } else if want_text {
        current
            .iter()
            .filter_map(|el| element_attr_value(el, "text"))
            .collect()
    } else {
        current
            .iter()
            .filter_map(|el| element_attr_value(el, "text"))
            .collect()
    };
    (values, elements)
}

fn parse_xpath_step(step: &str) -> (String, Option<String>) {
    if let Some(open) = step.find('[') {
        let tag = step[..open].to_owned();
        let pred = step[open + 1..].trim_end_matches(']').to_owned();
        (tag, Some(pred))
    } else {
        (step.to_owned(), None)
    }
}

fn xpath_predicate(el: &ElementRef<'_>, predicate: Option<&str>) -> bool {
    let Some(pred) = predicate else { return true };
    let pred = pred.trim();
    if pred.parse::<usize>().is_ok() {
        return true; // handled positionally
    }
    if let Some(rest) = pred.strip_prefix('@') {
        if let Some((name, value)) = rest.split_once('=') {
            let expected = value.trim().trim_matches(|c| c == '\'' || c == '"');
            return el.value().attr(name.trim()) == Some(expected);
        }
        return el.value().attr(rest.trim()).is_some();
    }
    if let Some(inner) = pred
        .strip_prefix("contains(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner.splitn(2, ',').collect();
        if parts.len() == 2 {
            let expected = parts[1].trim().trim_matches(|c| c == '\'' || c == '"');
            if let Some(attr) = parts[0].trim().strip_prefix('@') {
                return el.value().attr(attr).is_some_and(|v| v.contains(expected));
            }
            return el.text().collect::<String>().contains(expected);
        }
    }
    true
}

fn xpath_values(content: &Content, rule: &str) -> Vec<String> {
    xpath_query(content, rule).0
}
fn xpath_elements(content: &Content, rule: &str) -> Vec<String> {
    xpath_query(content, rule).1
}

// ---------- Regex all-in-one ----------

fn regex_elements(content: &Content, rule: &str) -> Vec<Content> {
    let patterns: Vec<&str> = rule.split("&&").collect();
    let mut text = content.text();
    for (i, pattern) in patterns.iter().enumerate() {
        let Ok(regex) = fancy_regex::Regex::new(pattern.trim()) else {
            return Vec::new();
        };
        if i + 1 == patterns.len() {
            let mut out = Vec::new();
            for captures in regex.captures_iter(&text).flatten() {
                let groups: Vec<String> = (0..captures.len())
                    .map(|g| {
                        captures
                            .get(g)
                            .map(|m| m.as_str().to_owned())
                            .unwrap_or_default()
                    })
                    .collect();
                out.push(Content::Groups(groups));
            }
            return out;
        }
        let mut joined = String::new();
        for m in regex.find_iter(&text).flatten() {
            joined.push_str(m.as_str());
        }
        text = joined;
    }
    Vec::new()
}

pub fn html_unescape(text: &str) -> String {
    let mut out = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    // Numeric entities.
    let regex = regex::Regex::new(r"&#(x[0-9a-fA-F]+|\d+);").unwrap();
    out = regex
        .replace_all(&out, |caps: &regex::Captures<'_>| {
            let raw = &caps[1];
            let code = if let Some(hex) = raw.strip_prefix('x') {
                u32::from_str_radix(hex, 16).unwrap_or(0)
            } else {
                raw.parse().unwrap_or(0)
            };
            char::from_u32(code)
                .map(|c| c.to_string())
                .unwrap_or_default()
        })
        .into_owned();
    out.replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::Shared;
    use novela_source::BookSource;
    use serde_json::json;

    fn js() -> Rc<JsInner> {
        let source: BookSource = serde_json::from_value(json!({
            "bookSourceName": "T", "bookSourceUrl": "https://example.com"
        }))
        .unwrap();
        let shared = Rc::new(std::cell::RefCell::new(
            Shared::new(source, json!({})).unwrap(),
        ));
        let inner = Rc::new(JsInner::new(shared).unwrap());
        crate::js::set_current_js(inner.clone());
        inner
    }

    #[test]
    fn legacy_and_css_rules() {
        let js = js();
        let html = Content::Text(
            "<div class='book'><h3><a href='/b/1'>Title</a></h3></div><div class='book'><h3><a href='/b/2'>Two</a></h3></div>".into(),
        );
        let items = eval_elements(&js, &html, "https://example.com", "class.book").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(
            eval_string(
                &js,
                &items[0],
                "https://example.com",
                "tag.h3@tag.a@text",
                false
            )
            .unwrap(),
            "Title"
        );
        assert_eq!(
            eval_string(&js, &items[0], "https://example.com", "@css:a@href", true).unwrap(),
            "https://example.com/b/1"
        );
        assert_eq!(
            eval_string(
                &js,
                &html,
                "https://example.com",
                ".missing@text||.book h3@text",
                false
            )
            .unwrap(),
            "Title\nTwo"
        );
    }

    #[test]
    fn bare_attr_and_relative_xpath_apply_to_item() {
        let js = js();
        let html =
            Content::Text("<a class='book' href='/b/1'><span class='t'>Title</span></a>".into());
        let items = eval_elements(&js, &html, "https://example.com", "@css:a.book").unwrap();
        assert_eq!(items.len(), 1);
        for rule in ["href", "@href", "@XPath:./@href"] {
            assert_eq!(
                eval_string(&js, &items[0], "https://example.com", rule, true).unwrap(),
                "https://example.com/b/1",
                "rule {rule}"
            );
        }
        assert_eq!(
            eval_string(
                &js,
                &html,
                "https://example.com",
                "@css:a:contains(Title) span@text",
                false
            )
            .unwrap(),
            "Title"
        );
    }

    #[test]
    fn jsonpath_and_js() {
        let js = js();
        let content =
            Content::Json(json!({"data": [{"name": "A", "id": 1}, {"name": "B", "id": 2}]}));
        let items = eval_elements(&js, &content, "https://example.com", "$.data[*]").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(
            eval_string(&js, &items[1], "https://example.com", "$.name", false).unwrap(),
            "B"
        );
        assert_eq!(
            eval_string(
                &js,
                &items[0],
                "https://example.com",
                "@js:'https://example.com/' + result.id",
                false
            )
            .unwrap(),
            "https://example.com/1"
        );
    }
}
