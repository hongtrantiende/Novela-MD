use novela_core::{NovelaError, Result};
use reqwest::blocking::Client;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, COOKIE, LOCATION, SET_COOKIE};
use reqwest::{Method, Proxy};
use serde::Serialize;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use url::Url;

pub const DEFAULT_UA: &str = "Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36";

#[derive(Debug, Clone, Serialize)]
pub struct HttpResponse {
    pub status: u16,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    #[serde(skip)]
    pub bytes: Vec<u8>,
    pub cookies: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct RequestSpec {
    pub method: String,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub body: Option<Vec<u8>>,
    pub charset: Option<String>,
    pub follow_redirects: bool,
    pub timeout_ms: u64,
    pub retry: u32,
    pub proxy: Option<String>,
}

impl Default for RequestSpec {
    fn default() -> Self {
        Self {
            method: "GET".into(),
            url: String::new(),
            headers: BTreeMap::new(),
            body: None,
            charset: None,
            follow_redirects: true,
            timeout_ms: 30_000,
            retry: 0,
            proxy: None,
        }
    }
}

#[derive(Clone)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    path: String,
}

pub struct HttpSession {
    client: Client,
    cookies: Vec<Cookie>,
    pub enabled_cookie_jar: bool,
    rate: Option<(u32, Duration)>,
    last_request: Option<Instant>,
    requests_in_window: u32,
    window_start: Option<Instant>,
    pub profile: Vec<String>,
}

impl HttpSession {
    pub fn new(enabled_cookie_jar: bool, concurrent_rate: Option<&str>) -> Result<Self> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .danger_accept_invalid_certs(true)
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| NovelaError::Network(e.to_string()))?;
        Ok(Self {
            client,
            cookies: Vec::new(),
            enabled_cookie_jar,
            rate: concurrent_rate.and_then(parse_rate),
            last_request: None,
            requests_in_window: 0,
            window_start: None,
            profile: Vec::new(),
        })
    }

    fn throttle(&mut self) {
        if let Some((limit, window)) = self.rate {
            let now = Instant::now();
            match self.window_start {
                Some(start) if now.duration_since(start) < window => {
                    if self.requests_in_window >= limit {
                        let wait = window - now.duration_since(start);
                        self.profile
                            .push(format!("rate_wait_ms={}", wait.as_millis()));
                        std::thread::sleep(wait);
                        self.window_start = Some(Instant::now());
                        self.requests_in_window = 0;
                    }
                }
                _ => {
                    self.window_start = Some(now);
                    self.requests_in_window = 0;
                }
            }
            self.requests_in_window += 1;
            self.last_request = Some(Instant::now());
        }
    }

    pub fn cookie_header(&self, url: &Url) -> Option<String> {
        let host = url.host_str().unwrap_or_default();
        let path = url.path();
        let pairs: Vec<String> = self
            .cookies
            .iter()
            .filter(|c| {
                (host == c.domain || host.ends_with(&format!(".{}", c.domain)))
                    && path.starts_with(&c.path)
            })
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        if pairs.is_empty() {
            None
        } else {
            Some(pairs.join("; "))
        }
    }

    pub fn set_cookie(&mut self, url: &str, cookie: &str) {
        if let Ok(url) = Url::parse(url) {
            self.store_cookie_header(&url, cookie, true);
        }
    }

    pub fn get_cookie(&self, url: &str) -> String {
        Url::parse(url)
            .ok()
            .and_then(|u| self.cookie_header(&u))
            .unwrap_or_default()
    }

    pub fn get_cookie_key(&self, url: &str, key: &str) -> String {
        for pair in self.get_cookie(url).split(';') {
            if let Some((k, v)) = pair.trim().split_once('=') {
                if k == key {
                    return v.to_owned();
                }
            }
        }
        String::new()
    }

    pub fn remove_cookie(&mut self, url: &str) {
        if let Ok(url) = Url::parse(url) {
            let host = url.host_str().unwrap_or_default().to_owned();
            self.cookies.retain(|c| c.domain != host);
        }
    }

    fn store_cookie_header(&mut self, url: &Url, header: &str, force: bool) {
        if !force && !self.enabled_cookie_jar {
            return;
        }
        let host = url.host_str().unwrap_or_default().to_owned();
        for part in header.split(';') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((name, value)) = part.split_once('=') else {
                continue;
            };
            let name = name.trim();
            if matches!(
                name.to_ascii_lowercase().as_str(),
                "path" | "domain" | "expires" | "max-age" | "secure" | "httponly" | "samesite"
            ) {
                continue;
            }
            self.cookies
                .retain(|c| !(c.domain == host && c.name == name));
            self.cookies.push(Cookie {
                name: name.to_owned(),
                value: value.trim().to_owned(),
                domain: host.clone(),
                path: "/".into(),
            });
        }
    }

    pub fn execute(&mut self, mut spec: RequestSpec) -> Result<HttpResponse> {
        let mut attempt = 0;
        loop {
            let started = Instant::now();
            match self.execute_once(&spec) {
                Ok(resp) => {
                    let safe = Url::parse(&resp.url)
                        .map(|u| {
                            format!(
                                "{}://{}{}",
                                u.scheme(),
                                u.host_str().unwrap_or(""),
                                u.path()
                            )
                        })
                        .unwrap_or_else(|_| "<invalid>".into());
                    self.profile.push(format!(
                        "http {} {} status={} bytes={} ms={} attempt={}",
                        spec.method.to_ascii_uppercase(),
                        safe,
                        resp.status,
                        resp.bytes.len(),
                        started.elapsed().as_millis(),
                        attempt
                    ));
                    return Ok(resp);
                }
                Err(e) if attempt < spec.retry => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(300 * attempt as u64));
                    let _ = &mut spec;
                    let _ = e;
                }
                Err(e) => {
                    self.profile.push(format!(
                        "http_error ms={} attempt={} error={}",
                        started.elapsed().as_millis(),
                        attempt,
                        e
                    ));
                    return Err(e);
                }
            }
        }
    }

    fn execute_once(&mut self, spec: &RequestSpec) -> Result<HttpResponse> {
        let mut url = Url::parse(&spec.url)
            .map_err(|e| NovelaError::Network(format!("invalid URL {}: {e}", spec.url)))?;
        let mut method = spec.method.to_ascii_uppercase();
        let mut body = spec.body.clone();
        for redirect in 0..=10 {
            self.throttle();
            let client = if let Some(proxy) = &spec.proxy {
                Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .danger_accept_invalid_certs(true)
                    .proxy(Proxy::all(proxy).map_err(|e| NovelaError::Network(e.to_string()))?)
                    .build()
                    .map_err(|e| NovelaError::Network(e.to_string()))?
            } else {
                self.client.clone()
            };
            let mut headers = HeaderMap::new();
            for (k, v) in &spec.headers {
                if k.eq_ignore_ascii_case("cookie") {
                    continue;
                }
                if let (Ok(name), Ok(value)) = (
                    HeaderName::from_bytes(k.as_bytes()),
                    HeaderValue::from_str(v),
                ) {
                    headers.insert(name, value);
                }
            }
            if !headers.contains_key(reqwest::header::USER_AGENT) {
                headers.insert(
                    reqwest::header::USER_AGENT,
                    HeaderValue::from_static(DEFAULT_UA),
                );
            }
            // Stored cookies always merge; explicit Cookie header wins per key.
            let mut cookie_map = BTreeMap::new();
            if let Some(stored) = self.cookie_header(&url) {
                for pair in stored.split(';') {
                    if let Some((k, v)) = pair.trim().split_once('=') {
                        cookie_map.insert(k.to_owned(), v.to_owned());
                    }
                }
            }
            for (k, v) in &spec.headers {
                if k.eq_ignore_ascii_case("cookie") {
                    for pair in v.split(';') {
                        if let Some((ck, cv)) = pair.trim().split_once('=') {
                            cookie_map.insert(ck.to_owned(), cv.to_owned());
                        }
                    }
                }
            }
            if !cookie_map.is_empty() {
                let cookie = cookie_map
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                if let Ok(value) = HeaderValue::from_str(&cookie) {
                    headers.insert(COOKIE, value);
                }
            }
            let req_method = Method::from_bytes(method.as_bytes())
                .map_err(|e| NovelaError::Network(e.to_string()))?;
            let mut req = client
                .request(req_method, url.clone())
                .headers(headers)
                .timeout(Duration::from_millis(spec.timeout_ms.max(1_000)));
            if let Some(bytes) = &body {
                req = req.body(bytes.clone());
            }
            let resp = req.send().map_err(|e| classify_reqwest(&url, &e))?;
            let status = resp.status().as_u16();
            let mut resp_headers = BTreeMap::new();
            let mut set_cookies = Vec::new();
            for (name, value) in resp.headers() {
                let value = value.to_str().unwrap_or_default().to_owned();
                if name == SET_COOKIE {
                    set_cookies.push(value.clone());
                }
                resp_headers.insert(name.as_str().to_ascii_lowercase(), value);
            }
            for sc in &set_cookies {
                // Only the first pair is the cookie; attributes follow.
                if let Some(first) = sc.split(';').next() {
                    self.store_cookie_header(&url, first, false);
                }
            }
            let location = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let bytes = resp
                .bytes()
                .map_err(|e| classify_reqwest(&url, &e))?
                .to_vec();
            if spec.follow_redirects
                && matches!(status, 301 | 302 | 303 | 307 | 308)
                && redirect < 10
            {
                if let Some(loc) = location {
                    url = url
                        .join(&loc)
                        .map_err(|e| NovelaError::Network(e.to_string()))?;
                    if status == 303 || ((status == 301 || status == 302) && method == "POST") {
                        method = "GET".into();
                        body = None;
                    }
                    continue;
                }
            }
            let charset = spec
                .charset
                .clone()
                .or_else(|| charset_from_headers(&resp_headers))
                .or_else(|| charset_from_meta(&bytes));
            let text = decode_bytes(&bytes, charset.as_deref());
            let cookies = self
                .cookie_header(&url)
                .map(|s| {
                    s.split(';')
                        .filter_map(|p| p.trim().split_once('='))
                        .map(|(k, v)| (k.to_owned(), v.to_owned()))
                        .collect()
                })
                .unwrap_or_default();
            return Ok(HttpResponse {
                status,
                url: url.to_string(),
                headers: resp_headers,
                body: text,
                bytes,
                cookies,
            });
        }
        Err(NovelaError::Network("too many redirects".into()))
    }
}

fn parse_rate(raw: &str) -> Option<(u32, Duration)> {
    // Legado semantics: "n/ms" allows n requests per ms window; a bare
    // positive number means 1 request per that many ms; "0" disables.
    let raw = raw.trim();
    if raw.is_empty() || raw == "0" {
        return None;
    }
    if let Some((n, ms)) = raw.split_once('/') {
        let limit: u32 = n.trim().parse().ok()?;
        let window: u64 = ms.trim().parse().ok()?;
        if limit == 0 || window == 0 {
            return None;
        }
        Some((limit, Duration::from_millis(window)))
    } else {
        let window: u64 = raw.parse().ok()?;
        if window == 0 {
            return None;
        }
        Some((1, Duration::from_millis(window)))
    }
}

fn classify_reqwest(url: &Url, e: &reqwest::Error) -> NovelaError {
    let msg = e.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("dns")
        || lower.contains("failed to lookup")
        || lower.contains("name or service not known")
        || lower.contains("nodename nor servname")
    {
        NovelaError::Network(format!(
            "DNS failed for {}: {msg}",
            url.host_str().unwrap_or_default()
        ))
    } else if e.is_timeout() {
        NovelaError::Network(format!("timeout for {url}: {msg}"))
    } else {
        NovelaError::Network(format!("{url}: {msg}"))
    }
}

fn charset_from_headers(headers: &BTreeMap<String, String>) -> Option<String> {
    let ct = headers.get("content-type")?;
    ct.split(';').find_map(|part| {
        part.trim()
            .strip_prefix("charset=")
            .map(|s| s.trim_matches('"').to_owned())
    })
}

fn charset_from_meta(bytes: &[u8]) -> Option<String> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).to_ascii_lowercase();
    for marker in ["charset=", "charset ="] {
        if let Some(idx) = head.find(marker) {
            let rest = &head[idx + marker.len()..];
            let name: String = rest
                .trim_start_matches(['"', '\'', ' '])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !name.is_empty() {
                return Some(name);
            }
        }
    }
    None
}

pub fn decode_bytes(bytes: &[u8], charset: Option<&str>) -> String {
    let label = charset.unwrap_or("utf-8");
    let encoding = encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::UTF_8);
    let (text, _, _) = encoding.decode(bytes);
    text.into_owned()
}

pub fn encode_text(text: &str, charset: Option<&str>) -> Vec<u8> {
    let label = charset.unwrap_or("utf-8");
    if label.eq_ignore_ascii_case("utf-8") || label.eq_ignore_ascii_case("utf8") {
        return text.as_bytes().to_vec();
    }
    if let Some(encoding) = encoding_rs::Encoding::for_label(label.as_bytes()) {
        let (bytes, _, _) = encoding.encode(text);
        return bytes.into_owned();
    }
    text.as_bytes().to_vec()
}

pub fn absolutize(base: &str, value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        return base.to_owned();
    }
    if value.starts_with("data:") || value.starts_with("javascript:") {
        return value.to_owned();
    }
    if let Ok(url) = Url::parse(value) {
        return url.to_string();
    }
    if let Ok(base_url) = Url::parse(base) {
        if let Ok(joined) = base_url.join(value) {
            return joined.to_string();
        }
    }
    value.to_owned()
}
