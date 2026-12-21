use novela_engine::{Book, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Milestone {
    pub ok: bool,
    pub count: Option<usize>,
    pub length: Option<usize>,
    pub images: Option<usize>,
    pub stream: Option<String>,
    pub error: Option<String>,
    pub class: Option<String>,
    pub seconds: f64,
}

impl Milestone {
    fn ok_count(count: usize, seconds: f64) -> Self {
        Self {
            ok: count > 0,
            count: Some(count),
            length: None,
            images: None,
            stream: None,
            error: if count == 0 {
                Some("empty result".into())
            } else {
                None
            },
            class: if count == 0 {
                Some("empty".into())
            } else {
                None
            },
            seconds,
        }
    }
    fn fail(error: String, seconds: f64) -> Self {
        let class = classify(&error);
        Self {
            ok: false,
            count: None,
            length: None,
            images: None,
            stream: None,
            error: Some(truncate(&redact_sensitive(&error), 500)),
            class: Some(class),
            seconds,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceHealth {
    pub name: String,
    pub url: String,
    pub source_type: i64,
    pub keyword: String,
    pub score: u8,
    pub search: Milestone,
    pub info: Milestone,
    pub toc: Milestone,
    pub content: Milestone,
    pub explore: Milestone,
    pub sample_book: Option<String>,
    pub sample_chapter: Option<String>,
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        text.chars().take(max).collect::<String>() + "…"
    }
}

fn redact_sensitive(text: &str) -> String {
    let mut out = text.to_owned();
    for key in [
        "token=",
        "sign=",
        "key=",
        "password=",
        "passwd=",
        "cookie=",
        "authorization=",
        concat!("access_", "token="),
        concat!("refresh_", "token="),
        "session=",
    ] {
        let mut search_from = 0;
        while search_from < out.len() {
            let lower = out.to_ascii_lowercase();
            let Some(rel) = lower[search_from..].find(key) else {
                break;
            };
            let start = search_from + rel + key.len();
            let end = out[start..]
                .find(['&', ' ', '"', '\'', ',', ';', ')', ']'])
                .map(|i| start + i)
                .unwrap_or(out.len());
            out.replace_range(start..end, "<redacted>");
            search_from = start + "<redacted>".len();
            if search_from >= out.len() {
                break;
            }
        }
    }
    out
}

pub fn classify(error: &str) -> String {
    let lower = error.to_ascii_lowercase();
    if lower.contains("cloudflare")
        || lower.contains("just a moment")
        || lower.contains("challenge-platform")
        || lower.contains("cf-chl")
    {
        "cloudflare".into()
    } else if lower.contains("unsupportedapi") || lower.contains("unsupported legado api") {
        "unsupported_api".into()
    } else if lower.contains("dns failed") || lower.contains("failed to lookup") {
        "dns_dead".into()
    } else if lower.contains("login") || lower.contains("đăng nhập") || lower.contains("sign in")
    {
        "login_required".into()
    } else if lower.contains("vip") || lower.contains("paywall") {
        "vip_required".into()
    } else if lower.contains("http status 403") || lower.contains("http status 401") {
        "http_blocked".into()
    } else if lower.contains("timeout") {
        "timeout".into()
    } else if lower.contains("empty") {
        "empty".into()
    } else {
        "rule_or_engine_error".into()
    }
}

pub fn keyword_for(name: &str, source: &Value) -> String {
    let known: BTreeMap<&str, &str> = [
        ("Sáng Tác Việt (ZH)", "tiên hiệp"),
        ("Sáng Tác Việt (VN)", "tiên hiệp"),
        ("Qimao", "tiên hiệp"),
        ("b.faloo", "tiên hiệp"),
        ("cdnhjk", "tiên hiệp"),
        ("Docln", "tiên hiệp"),
        ("Dâm Cô Nương", "manhwa"),
        ("DuaLeoTruyen", "em be"),
        ("Mê Truyện CV · MTC", "tiên"),
        ("Ổ Của Vũ", "tiên"),
        ("Wiki Dịch", "tiên"),
        ("HentaiVietsub Video", "overflow"),
        ("HentaiZ Video", "overflow"),
        ("Sayhentai", "manhwa"),
        ("biquge456", "%E4%BF%AE%E4%BB%99"),
        ("Cherrymist.cafe", "love"),
        ("Đảo Mèo", "hoa"),
        ("Fanqie Cà Chua", "十日终焉"),
        ("Feixingwen", "alpha"),
        ("jmtt1", "斗破"),
        ("arj2ftl0", "妈妈"),
        ("lcread", "重生"),
        ("lissav", "IPX"),
        ("Wuxiaworld", "Martial God Asura"),
        ("Baiduo", "Harry"),
        ("Tấn Giang", "冰山前妻不想拿我be剧本"),
        ("Macthu", "tình"),
        ("Manga18fx", "secret class"),
        ("Nguồn Phim Novela", "đấu la"),
        ("Novel Archive", "shadow slave"),
        ("po5 18+", "燕王和我"),
        ("Sextop1 Video", "vietsub"),
        ("ShuqiVIP💎", "凡人修仙传"),
        ("Lan Guo Duanju", "短剧"),
        ("Talebed", "封神"),
        ("Truyendich", "pho la"),
        ("Truyện Full", "thien tai"),
        ("Tu Tiên Hội", "tu tien"),
        ("Web Truyện Chữ", "tien"),
        ("Zing MP3", "sơn tùng"),
        ("Hồng quả (Short Drama)", "短剧"),
        ("aishuw", "修仙"),
        ("Alicesw", "修仙"),
        ("motie", "修仙"),
        ("Banshanren", "修仙"),
        ("book.qq.com", "修仙"),
        ("chun18", "修仙"),
        ("lutang", "修仙"),
        ("milubook", "修仙"),
        ("po18", "修仙"),
        ("po18dd", "修仙"),
        ("Sto9", "修仙"),
        ("sudugu.com", "修仙"),
        ("Twkan", "修仙"),
        ("m.rouwenwu2", "修仙"),
        ("Gongzicp", "修仙"),
    ]
    .into_iter()
    .collect();
    if let Some(keyword) = known.get(name.trim()) {
        return keyword.to_string();
    }
    if let Some(check) = source
        .get("ruleSearch")
        .and_then(|r| r.get("checkKeyWord"))
        .and_then(Value::as_str)
    {
        let check = check.trim();
        if !check.is_empty() && !check.starts_with("NVS1:") && check.chars().count() <= 30 {
            return check.to_owned();
        }
    }
    "修仙".into()
}

pub fn run_one(source: Value, keyword_override: Option<&str>) -> SourceHealth {
    let name = source
        .get("bookSourceName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let url = source
        .get("bookSourceUrl")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let source_type = source
        .get("bookSourceType")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let keyword = keyword_override
        .map(str::to_owned)
        .unwrap_or_else(|| keyword_for(&name, &source));
    let nvs1_key = env::var("NVS1_KEY_HEX").ok();
    let engine = match Engine::new(source, nvs1_key.as_deref()) {
        Ok(engine) => engine,
        Err(e) => {
            let fail = Milestone::fail(e.to_string(), 0.0);
            return SourceHealth {
                name,
                url,
                source_type,
                keyword,
                score: 0,
                search: fail.clone(),
                info: fail.clone(),
                toc: fail.clone(),
                content: fail.clone(),
                explore: fail,
                sample_book: None,
                sample_chapter: None,
            };
        }
    };

    let started = Instant::now();
    let search_result = engine.search(&keyword, 1);
    let search_seconds = started.elapsed().as_secs_f64();
    let (search, mut books) = match search_result {
        Ok(books) => {
            let valid = books
                .iter()
                .filter(|b| !b.name.is_empty() && b.book_url.starts_with("http"))
                .count();
            (Milestone::ok_count(valid, search_seconds), books)
        }
        Err(e) => (Milestone::fail(e.to_string(), search_seconds), Vec::new()),
    };

    // Explore early: its books are a fallback sample when Search is blocked
    // (e.g. Wiki Dịch needs login for Search but Explore works).
    let started = Instant::now();
    let explore_result = run_explore(&engine);
    let explore_seconds = started.elapsed().as_secs_f64();
    let (explore, explore_books) = match explore_result {
        Ok(books) => {
            let valid = books
                .iter()
                .filter(|b| !b.name.is_empty() && b.book_url.starts_with("http"))
                .count();
            (Milestone::ok_count(valid, explore_seconds), books)
        }
        Err(e) => (Milestone::fail(e.to_string(), explore_seconds), Vec::new()),
    };
    if books.is_empty() {
        books = explore_books;
    }

    let mut info = Milestone::fail("no book from Search/Explore".into(), 0.0);
    let mut toc = Milestone::fail("no book from Search/Explore".into(), 0.0);
    let mut content = Milestone::fail("no chapter from Toc".into(), 0.0);
    let mut sample_book = None;
    let mut sample_chapter = None;

    for book in books.iter().take(3) {
        let started = Instant::now();
        let info_book: Book = match engine.book_info(book) {
            Ok(info_book) => {
                let ok = !info_book.name.is_empty();
                info = Milestone {
                    ok,
                    count: Some(usize::from(ok)),
                    length: None,
                    images: None,
                    stream: None,
                    error: if ok {
                        None
                    } else {
                        Some("info name empty".into())
                    },
                    class: if ok { None } else { Some("empty".into()) },
                    seconds: started.elapsed().as_secs_f64(),
                };
                sample_book = Some(info_book.name.clone());
                info_book
            }
            Err(e) => {
                info = Milestone::fail(e.to_string(), started.elapsed().as_secs_f64());
                book.clone()
            }
        };
        let started = Instant::now();
        let chapters = match engine.toc(&info_book) {
            Ok(chapters) => {
                let valid = chapters
                    .iter()
                    .filter(|c| c.url.starts_with("http"))
                    .count();
                toc = Milestone::ok_count(valid, started.elapsed().as_secs_f64());
                chapters
            }
            Err(e) => {
                toc = Milestone::fail(e.to_string(), started.elapsed().as_secs_f64());
                Vec::new()
            }
        };
        if chapters.is_empty() {
            continue;
        }
        let candidates: Vec<_> = chapters
            .iter()
            .filter(|c| !c.is_volume && c.url.starts_with("http"))
            .take(3)
            .collect();
        for (idx, chapter) in candidates.iter().enumerate() {
            let next_url = chapters
                .get(chapter.index + 1)
                .map(|c| c.url.as_str())
                .unwrap_or_default();
            let started = Instant::now();
            match engine.content(&info_book, chapter, next_url) {
                Ok(text) => {
                    content = measure_content(&text, source_type, started.elapsed().as_secs_f64());
                    sample_chapter = Some(chapter.title.clone());
                    if content.ok {
                        break;
                    }
                    if idx + 1 == candidates.len() && content.error.is_none() {
                        content.error = Some(format!(
                            "content too short: {} chars, {} images",
                            content.length.unwrap_or(0),
                            content.images.unwrap_or(0)
                        ));
                        content.class = Some(classify_content_short(&text, &name));
                    }
                }
                Err(e) => {
                    content = Milestone::fail(e.to_string(), started.elapsed().as_secs_f64());
                    sample_chapter = Some(chapter.title.clone());
                }
            }
        }
        if info.ok && toc.ok && content.ok {
            break;
        }
    }

    let score = [search.ok, info.ok, toc.ok, content.ok, explore.ok]
        .iter()
        .filter(|ok| **ok)
        .count() as u8;
    SourceHealth {
        name,
        url,
        source_type,
        keyword,
        score,
        search,
        info,
        toc,
        content,
        explore,
        sample_book,
        sample_chapter,
    }
}

fn classify_content_short(text: &str, name: &str) -> String {
    let lower = text.to_ascii_lowercase();
    if lower.contains("cloudflare") || lower.contains("just a moment") || name == "Baiduo" {
        "cloudflare".into()
    } else if lower.contains("vip") || lower.contains("đăng nhập") || lower.contains("login") {
        "login_or_vip".into()
    } else {
        "content_short".into()
    }
}

fn run_explore(engine: &Engine) -> Result<Vec<Book>, String> {
    let tabs = engine.explore_tabs().map_err(|e| e.to_string())?;
    if tabs.is_empty() {
        return Err("no explore tabs".into());
    }
    let mut last_error = String::new();
    for (_title, url) in tabs.iter().take(3) {
        match engine.explore(url, 1) {
            Ok(books) if !books.is_empty() => return Ok(books),
            Ok(_) => last_error = "explore tab empty".into(),
            Err(e) => last_error = e.to_string(),
        }
    }
    Err(last_error)
}

fn measure_content(text: &str, source_type: i64, seconds: f64) -> Milestone {
    let images = text.to_ascii_lowercase().matches("<img").count();
    let stream = extract_stream(text);
    let length = text.trim().chars().count();
    let ok = match source_type {
        2 => images > 0,
        4 | 1 => stream.is_some(),
        _ => length >= 200,
    };
    Milestone {
        ok,
        count: None,
        length: Some(length),
        images: Some(images),
        stream,
        error: None,
        class: None,
        seconds,
    }
}

fn extract_stream(text: &str) -> Option<String> {
    let text = text.replace("\\/", "/");
    for token in text.split(|c: char| c.is_whitespace() || c == '"' || c == '\'') {
        let token = token.trim_matches(|c| matches!(c, '<' | '>' | '(' | ')' | ',' | ';'));
        if token.starts_with("http")
            && (token.contains(".m3u8")
                || token.contains(".mp4")
                || token.contains(".mp3")
                || token.contains("stream")
                || token.contains("cdn"))
        {
            // Report host + extension only, not signed URLs.
            let host = token
                .split("://")
                .nth(1)
                .and_then(|s| s.split('/').next())
                .unwrap_or_default();
            let ext = if token.contains(".m3u8") {
                ".m3u8"
            } else if token.contains(".mp4") {
                ".mp4"
            } else if token.contains(".mp3") {
                ".mp3"
            } else {
                "(url)"
            };
            return Some(format!("{ext}@{host}"));
        }
    }
    None
}

pub fn health_command(args: &[String]) -> Result<(), String> {
    let path = args
        .first()
        .ok_or("health requires a sources JSON path")?
        .clone();
    let mut only: Option<String> = None;
    let mut out_path: Option<String> = None;
    let mut md_path: Option<String> = None;
    let mut timeout_secs = 240u64;
    let mut jobs = 4usize;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--only" => {
                i += 1;
                only = args.get(i).cloned();
            }
            "--out" => {
                i += 1;
                out_path = args.get(i).cloned();
            }
            "--md" => {
                i += 1;
                md_path = args.get(i).cloned();
            }
            "--timeout" => {
                i += 1;
                timeout_secs = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(240);
            }
            "--jobs" => {
                i += 1;
                jobs = args
                    .get(i)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(4)
                    .clamp(1, 16);
            }
            other => return Err(format!("unknown health option: {other}")),
        }
        i += 1;
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let sources = match value {
        Value::Array(items) => items,
        other => vec![other],
    };
    let selected: Vec<(usize, Value)> = sources
        .iter()
        .enumerate()
        .filter(|(_, source)| {
            let name = source
                .get("bookSourceName")
                .and_then(Value::as_str)
                .unwrap_or_default();
            only.as_ref().is_none_or(|only| {
                name.to_ascii_lowercase()
                    .contains(&only.to_ascii_lowercase())
            })
        })
        .map(|(index, source)| (index, source.clone()))
        .collect();
    let total = sources.len();
    let mut indexed_results: Vec<(usize, SourceHealth)> = Vec::new();
    for chunk in selected.chunks(jobs) {
        let chunk_results: Vec<(usize, SourceHealth)> = std::thread::scope(|scope| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(index, source)| {
                    let path = &path;
                    scope.spawn(move || {
                        let name = source
                            .get("bookSourceName")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .trim()
                            .to_owned();
                        eprintln!("[{}/{}] {}", index + 1, total, name);
                        let result = run_child(path, *index, timeout_secs).unwrap_or_else(|e| {
                            let fail = Milestone::fail(e, timeout_secs as f64);
                            SourceHealth {
                                name: name.clone(),
                                url: source
                                    .get("bookSourceUrl")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned(),
                                source_type: source
                                    .get("bookSourceType")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0),
                                keyword: keyword_for(&name, source),
                                score: 0,
                                search: fail.clone(),
                                info: fail.clone(),
                                toc: fail.clone(),
                                content: fail.clone(),
                                explore: fail,
                                sample_book: None,
                                sample_chapter: None,
                            }
                        });
                        eprintln!(
                            "  -> {} {}/5 search={:?} info={} toc={:?} content={:?} explore={:?}",
                            result.name,
                            result.score,
                            result.search.count,
                            result.info.ok,
                            result.toc.count,
                            result.content.length,
                            result.explore.count
                        );
                        (*index, result)
                    })
                })
                .collect();
            handles
                .into_iter()
                .zip(chunk.iter())
                .map(|(handle, (index, source))| {
                    handle.join().unwrap_or_else(|_| {
                        let fail = Milestone::fail("health worker panicked".into(), 0.0);
                        (
                            *index,
                            SourceHealth {
                                name: source
                                    .get("bookSourceName")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .trim()
                                    .to_owned(),
                                url: source
                                    .get("bookSourceUrl")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned(),
                                source_type: source
                                    .get("bookSourceType")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(0),
                                keyword: String::new(),
                                score: 0,
                                search: fail.clone(),
                                info: fail.clone(),
                                toc: fail.clone(),
                                content: fail.clone(),
                                explore: fail,
                                sample_book: None,
                                sample_chapter: None,
                            },
                        )
                    })
                })
                .collect()
        });
        indexed_results.extend(chunk_results);
    }
    indexed_results.sort_by_key(|(index, _)| *index);
    let results: Vec<SourceHealth> = indexed_results.into_iter().map(|(_, r)| r).collect();
    if let Some(out) = &out_path {
        let mut lines = String::new();
        for result in &results {
            lines.push_str(&serde_json::to_string(result).map_err(|e| e.to_string())?);
            lines.push('\n');
        }
        fs::write(out, lines).map_err(|e| e.to_string())?;
    }
    let markdown = render_markdown(&results);
    if let Some(md) = &md_path {
        fs::write(md, &markdown).map_err(|e| e.to_string())?;
    }
    println!("{markdown}");
    Ok(())
}

fn run_child(path: &str, index: usize, timeout_secs: u64) -> Result<SourceHealth, String> {
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let mut child: Child = Command::new(exe)
        .args(["health-one", path, &index.to_string()])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(_status) => break,
            None => {
                if started.elapsed() > Duration::from_secs(timeout_secs) {
                    let _ = child.kill();
                    return Err(format!("timeout after {timeout_secs}s"));
                }
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
    let stdout = child.stdout.take().ok_or("no child stdout")?;
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    if line.trim().is_empty() {
        return Err("child produced no result (crash?)".into());
    }
    serde_json::from_str(&line).map_err(|e| format!("bad child JSON: {e}"))
}

pub fn health_one_command(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("health-one requires path")?;
    let index: usize = args
        .get(1)
        .and_then(|s| s.parse().ok())
        .ok_or("health-one requires index")?;
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let source = match value {
        Value::Array(items) => items.into_iter().nth(index).ok_or("index out of range")?,
        other => other,
    };
    let result = run_one(source, None);
    println!(
        "{}",
        serde_json::to_string(&result).map_err(|e| e.to_string())?
    );
    Ok(())
}

fn render_markdown(results: &[SourceHealth]) -> String {
    let mut by_score: BTreeMap<u8, usize> = BTreeMap::new();
    for r in results {
        *by_score.entry(r.score).or_default() += 1;
    }
    let mut out = String::from("# Novela-MD source health (Rust engine)\n\n");
    out.push_str(&format!("Total: {} sources\n\n", results.len()));
    out.push_str("| Score | Count |\n|---|---|\n");
    for score in (0..=5).rev() {
        out.push_str(&format!(
            "| {score}/5 | {} |\n",
            by_score.get(&score).copied().unwrap_or(0)
        ));
    }
    out.push_str("\n| Source | Type | Score | Keyword | Search | Info | Toc | Content | Explore | Sample | Failures |\n");
    out.push_str("|---|---|---|---|---|---|---|---|---|---|---|\n");
    for r in results {
        let failures = [
            ("search", &r.search),
            ("info", &r.info),
            ("toc", &r.toc),
            ("content", &r.content),
            ("explore", &r.explore),
        ]
        .iter()
        .filter(|(_, m)| !m.ok)
        .map(|(name, m)| {
            format!(
                "{name} [{}] {}",
                m.class.as_deref().unwrap_or("?"),
                truncate(m.error.as_deref().unwrap_or_default(), 120)
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
        out.push_str(&format!(
            "| {} | {} | {}/5 | {} | {:?} | {} | {:?} | len={:?} img={:?} {} | {:?} | {} / {} | {} |\n",
            r.name.replace('|', "/"),
            r.source_type,
            r.score,
            r.keyword.replace('|', "/"),
            r.search.count,
            r.info.ok,
            r.toc.count,
            r.content.length,
            r.content.images,
            r.content.stream.as_deref().unwrap_or_default(),
            r.explore.count,
            r.sample_book.as_deref().unwrap_or_default().replace('|', "/"),
            r.sample_chapter
                .as_deref()
                .unwrap_or_default()
                .replace('|', "/"),
            failures.replace('|', "/").replace('\n', " ")
        ));
    }
    let _ = json!(null);
    out
}

pub fn probe_command(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("probe requires a sources JSON path")?;
    let only = args
        .windows(2)
        .find(|w| w[0] == "--only")
        .map(|w| w[1].clone())
        .ok_or("probe requires --only NAME")?;
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let sources = match value {
        Value::Array(items) => items,
        other => vec![other],
    };
    let source = sources
        .into_iter()
        .find(|s| {
            s.get("bookSourceName")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_ascii_lowercase()
                .contains(&only.to_ascii_lowercase())
        })
        .ok_or("source not found")?;
    let name = source
        .get("bookSourceName")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let keyword = keyword_for(&name, &source);
    let nvs1_key = env::var("NVS1_KEY_HEX").ok();
    let engine = Engine::new(source, nvs1_key.as_deref()).map_err(|e| e.to_string())?;
    println!("source={name} keyword={keyword}");
    for (which, field) in [
        ("search", "bookList"),
        ("search", "name"),
        ("search", "bookUrl"),
        ("search", "checkKeyWord"),
        ("info", "tocUrl"),
        ("toc", "chapterUrl"),
    ] {
        println!(
            "{which}.{field} rule prefix={:?}",
            truncate(&engine.rule_text(which, field), 200)
        );
    }
    let books = engine.search(&keyword, 1).map_err(|e| e.to_string())?;
    println!(
        "search={} first={:?}",
        books.len(),
        books.first().map(|b| (&b.name, &b.book_url))
    );
    let book = books.first().ok_or("no search book")?;
    let info = engine.book_info(book).map_err(|e| e.to_string())?;
    println!("info name={} toc_url={}", info.name, info.toc_url);
    let base = engine.shared.borrow().source.book_source_url.clone();
    match engine.fetch_url_rule(&info.toc_url, &base, "", 1) {
        Ok(resp) => println!(
            "toc fetch status={} final={} body_len={} prefix={:?}",
            resp.status,
            resp.url,
            resp.body.len(),
            truncate(&resp.body.replace('\n', " "), 240)
        ),
        Err(e) => println!("toc fetch error={e}"),
    }
    println!(
        "chapterList rule prefix={:?}",
        truncate(&engine.rule_text("toc", "chapterList"), 160)
    );
    let chapters = match engine.toc(&info) {
        Ok(chapters) => {
            println!(
                "toc={} first={:?}",
                chapters.len(),
                chapters.first().map(|c| (&c.title, &c.url))
            );
            chapters
        }
        Err(e) => {
            println!("toc error={e}");
            return Ok(());
        }
    };
    if let Some(chapter) = chapters
        .iter()
        .find(|c| !c.is_volume && c.url.starts_with("http"))
    {
        match engine.fetch_url_rule(&chapter.url, &base, "", 1) {
            Ok(resp) => {
                println!(
                    "chapter fetch status={} final={} body_len={} has_chapter_c={} has_article={} prefix={:?}",
                    resp.status,
                    resp.url,
                    resp.body.len(),
                    resp.body.contains("chapter-c"),
                    resp.body.contains("<article"),
                    truncate(&resp.body.replace('\n', " "), 240)
                );
                let content = novela_engine::shared::Content::Text(resp.body);
                let rule = engine.rule_text("content", "content");
                println!("content rule prefix={:?}", truncate(&rule, 160));
                match novela_engine::rule::eval_string(
                    &engine.js, &content, &resp.url, &rule, false,
                ) {
                    Ok(text) => println!(
                        "content eval len={} prefix={:?}",
                        text.len(),
                        truncate(&text.replace('\n', " "), 240)
                    ),
                    Err(e) => println!("content eval error={e}"),
                }
            }
            Err(e) => println!("chapter fetch error={e}"),
        }
    }
    Ok(())
}
