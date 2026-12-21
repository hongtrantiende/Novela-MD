use crate::crypto;
use crate::http::{absolutize, decode_bytes, encode_text, RequestSpec, DEFAULT_UA};
use crate::rule;
use crate::shared::{Content, Shared};
use novela_core::{NovelaError, Result};
use rquickjs::{CatchResultExt, Context, Ctx, Function, Object, Runtime, Value as JsValue};
use serde_json::{json, Map, Value};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub struct JsInner {
    _runtime: Runtime,
    context: Context,
    pub shared: Rc<RefCell<Shared>>,
    deadline: Rc<Cell<Option<Instant>>>,
}

impl JsInner {
    pub fn new(shared: Rc<RefCell<Shared>>) -> Result<Self> {
        let runtime = Runtime::new().map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
        runtime.set_memory_limit(256 * 1024 * 1024);
        runtime.set_max_stack_size(8 * 1024 * 1024);
        let deadline = Rc::new(Cell::new(None::<Instant>));
        let deadline2 = deadline.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || {
            deadline2.get().is_some_and(|d| Instant::now() > d)
        })));
        let context = Context::full(&runtime).map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
        let inner = Self {
            _runtime: runtime,
            context,
            shared,
            deadline,
        };
        inner.install_native()?;
        inner.eval_raw(include_str!("prelude.js"))?;
        Ok(inner)
    }

    fn install_native(&self) -> Result<()> {
        let shared = self.shared.clone();
        // The native callback needs to re-enter rule evaluation, which needs
        // this JsInner. It is installed after construction via a weak slot
        // filled in `bind_self`; until then getString reports clearly.
        self.context.with(|ctx| {
            let func = Function::new(ctx.clone(), move |action: String, args: String| -> String {
                let parsed: Value = serde_json::from_str(&args).unwrap_or(json!({}));
                match native_call(&shared, &action, &parsed) {
                    Ok(value) => json!({"ok": true, "value": value}).to_string(),
                    Err(e) => json!({"ok": false, "error": e.to_string()}).to_string(),
                }
            })
            .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            ctx.globals()
                .set("__novela_call", func)
                .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            Ok::<_, NovelaError>(())
        })
    }

    pub fn eval_raw(&self, code: &str) -> Result<Value> {
        self.deadline
            .set(Some(Instant::now() + Duration::from_secs(60)));
        let result = self.context.with(|ctx| {
            let value: JsValue = ctx
                .eval(code)
                .catch(&ctx)
                .map_err(|e| NovelaError::JsRuntime(format!("{e}")))?;
            js_to_json(&ctx, value)
        });
        self.deadline.set(None);
        result
    }

    /// Evaluate source JS with Legado bindings. `result` is the current
    /// segment input; `src` is the original content for this rule.
    pub fn eval(&self, code: &str, result: &Content, src: &Content) -> Result<Value> {
        {
            let mut shared = self.shared.borrow_mut();
            shared.current = result.clone();
            shared.src = src.clone();
        }
        self.set_bindings(result, src)?;
        // Rhino allows a trailing expression as the rule result and also
        // `return` inside function bodies. QuickJS eval matches the former.
        self.eval_raw(code)
    }

    /// Evaluate `loginCheckJs`: `result` is a StrResponse-like object with
    /// body()/url()/code()/headers(), as in Novela-MD3 WebBook.
    pub fn eval_login_check(&self, code: &str, response: Value) -> Result<Value> {
        let content = Content::Text(
            response
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        );
        {
            let mut shared = self.shared.borrow_mut();
            shared.current = content.clone();
            shared.src = content.clone();
        }
        self.set_bindings(&content, &content)?;
        self.context.with(|ctx| {
            let globals = ctx.globals();
            let func: Function = globals
                .get("__makeResponse")
                .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            let obj: JsValue = func
                .call((json_to_js(&ctx, &response)?,))
                .catch(&ctx)
                .map_err(|e| NovelaError::JsRuntime(format!("{e}")))?;
            globals
                .set("result", obj)
                .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            Ok::<_, NovelaError>(())
        })?;
        self.eval_raw(code)
    }

    /// CLI host implementation of `java.evalWebView(url, js)`.
    ///
    /// Android will provide a real WebView through the host capability
    /// bridge. The CLI has no WebView, so it runs the script in a fresh
    /// QuickJS context with a minimal window/document/navigator shim.
    /// This covers self-contained scripts (the measured Sáng Tác Việt
    /// content rule sets its own window stubs, evals a grant-context
    /// script and reads `window.app.reader.chapterkey`); it does not
    /// render DOM or load page resources, and scripts that need real
    /// DOM/layout/network-from-page will fail loudly instead of
    /// returning a fabricated result.
    pub fn eval_webview(&self, url: &str, code: &str) -> Result<String> {
        // Bare context: no Legado prelude (`java`, `Packages`, ...).
        // A real WebView page does not have those globals, and grant
        // scripts fingerprint them as automation.
        let runtime = Runtime::new().map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
        runtime.set_memory_limit(256 * 1024 * 1024);
        runtime.set_max_stack_size(8 * 1024 * 1024);
        let deadline = Instant::now() + Duration::from_secs(30);
        runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() > deadline)));
        let context = Context::full(&runtime).map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
        let origin = url.split('/').take(3).collect::<Vec<_>>().join("/");
        let stub = format!(
            r#"
            globalThis.window = globalThis;
            globalThis.self = globalThis;
            globalThis.location = {{ href: {url:?}, origin: {origin:?}, protocol: {origin:?}.split(':')[0] + ':', host: {origin:?}.split('//')[1] || '', hostname: ({origin:?}.split('//')[1] || '').split(':')[0], pathname: '/' }};
            globalThis.navigator = {{ userAgent: 'Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36', language: 'vi', languages: ['vi'], platform: 'Linux armv8l', hardwareConcurrency: 8, deviceMemory: 8, maxTouchPoints: 5, webdriver: false, plugins: [], mimeTypes: [], onLine: true, cookieEnabled: true, vendor: 'Google Inc.', product: 'Gecko', appName: 'Netscape', appVersion: '5.0' }};
            globalThis.document = {{
              hidden: false, cookie: '', title: '', referrer: '',
              location: globalThis.location,
              createElement: function () {{ return {{ style: {{}}, setAttribute: function () {{}}, appendChild: function () {{}} }}; }},
              getElementById: function () {{ return null; }},
              querySelector: function () {{ return null; }},
              querySelectorAll: function () {{ return []; }},
              addEventListener: function () {{}}, removeEventListener: function () {{}},
              documentElement: {{ style: {{}} }}, body: {{ style: {{}} }}, head: {{ style: {{}} }},
              readyState: 'complete', visibilityState: 'visible', characterSet: 'UTF-8', compatMode: 'CSS1Compat'
            }};
            globalThis.screen = {{ width: 412, height: 915, availWidth: 412, availHeight: 915, colorDepth: 24, pixelDepth: 24 }};
            globalThis.innerWidth = 412; globalThis.innerHeight = 915;
            globalThis.outerWidth = 412; globalThis.outerHeight = 915;
            globalThis.devicePixelRatio = 2.625;
            globalThis.performance = {{ now: function () {{ return Date.now(); }}, timeOrigin: Date.now() }};
            globalThis.history = {{ length: 1, state: null }};
            globalThis.crypto = {{
              getRandomValues: function (a) {{ for (var i = 0; i < a.length; i++) a[i] = Math.floor(Math.random() * 256); return a; }},
              randomUUID: function () {{ return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, function (c) {{ var r = Math.random() * 16 | 0; return (c === 'x' ? r : (r & 3 | 8)).toString(16); }}); }}
            }};
            globalThis.matchMedia = function (q) {{ return {{ matches: false, media: q, addEventListener: function () {{}}, addListener: function () {{}} }}; }};
            globalThis.requestAnimationFrame = function (fn) {{ fn(Date.now()); return 1; }};
            globalThis.cancelAnimationFrame = function () {{}};
            globalThis.getComputedStyle = function () {{ return {{}}; }};
            globalThis.addEventListener = function () {{}};
            globalThis.removeEventListener = function () {{}};
            globalThis.dispatchEvent = function () {{ return true; }};
            globalThis.localStorage = {{ _d: {{}}, getItem: function (k) {{ return this._d[k] || null; }}, setItem: function (k, v) {{ this._d[k] = String(v); }}, removeItem: function (k) {{ delete this._d[k]; }} }};
            globalThis.sessionStorage = globalThis.localStorage;
            globalThis.setTimeout = function (fn) {{ try {{ if (typeof fn === 'function') fn(); }} catch (e) {{}} return 0; }};
            globalThis.clearTimeout = function () {{}};
            globalThis.setInterval = function () {{ return 0; }};
            globalThis.clearInterval = function () {{}};
            if (typeof globalThis.btoa !== 'function') globalThis.btoa = function (input) {{ var chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/='; var str = String(input); var out = ''; var i = 0; while (i < str.length) {{ var c1 = str.charCodeAt(i++) & 255; var c2 = i < str.length ? str.charCodeAt(i++) : NaN; var c3 = i < str.length ? str.charCodeAt(i++) : NaN; var e1 = c1 >> 2; var e2 = ((c1 & 3) << 4) | (isNaN(c2) ? 0 : (c2 >> 4)); var e3 = isNaN(c2) ? 64 : (((c2 & 15) << 2) | (isNaN(c3) ? 0 : (c3 >> 6))); var e4 = isNaN(c3) ? 64 : (c3 & 63); out += chars.charAt(e1) + chars.charAt(e2) + chars.charAt(e3) + chars.charAt(e4); }} return out; }};
            if (typeof globalThis.atob !== 'function') globalThis.atob = function (input) {{ var chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/='; var str = String(input).replace(/[^A-Za-z0-9+\/=]/g, ''); var out = ''; var i = 0; while (i < str.length) {{ var e1 = chars.indexOf(str.charAt(i++)); var e2 = chars.indexOf(str.charAt(i++)); var e3 = chars.indexOf(str.charAt(i++)); var e4 = chars.indexOf(str.charAt(i++)); if (e1 < 0 || e2 < 0) continue; var c1 = (e1 << 2) | (e2 >> 4); var c2 = ((e2 & 15) << 4) | (e3 >> 2); var c3 = ((e3 & 3) << 6) | e4; out += String.fromCharCode(c1); if (e3 !== 64 && e3 >= 0) out += String.fromCharCode(c2); if (e4 !== 64 && e4 >= 0) out += String.fromCharCode(c3); }} return out; }};
            "#
        );
        context.with(|ctx| {
            let _: JsValue = ctx
                .eval(stub.as_str())
                .catch(&ctx)
                .map_err(|e| NovelaError::JsRuntime(format!("{e}")))?;
            let value: JsValue = ctx
                .eval(code)
                .catch(&ctx)
                .map_err(|e| NovelaError::JsRuntime(format!("{e}")))?;
            Ok(value_string(&js_to_json(&ctx, value)?))
        })
    }

    fn set_bindings(&self, result: &Content, src: &Content) -> Result<()> {
        let (source_json, book, chapter, base_url, key, page, title, next_chapter, info_map) = {
            let shared = self.shared.borrow();
            (
                shared.source_json.clone(),
                shared.book.clone(),
                shared.chapter.clone(),
                shared.base_url.clone(),
                shared.key.clone(),
                shared.page,
                shared
                    .chapter
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                shared
                    .chapter
                    .get("nextChapterUrl")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                shared.info_map.clone(),
            )
        };
        self.context.with(|ctx| {
            let globals = ctx.globals();
            let set = |name: &str, value: Value| -> Result<()> {
                globals
                    .set(name, json_to_js(&ctx, &value)?)
                    .map_err(|e| NovelaError::JsRuntime(e.to_string()))
            };
            set("result", content_to_js_value(result))?;
            set("src", content_to_js_value(src))?;
            set("baseUrl", json!(base_url))?;
            set("key", json!(key))?;
            set("page", json!(page))?;
            set("title", json!(title))?;
            set("nextChapterUrl", json!(next_chapter))?;
            set("infoMap", json!(info_map))?;
            // Entity objects with methods, built by prelude factories.
            for (name, factory, data) in [
                ("source", "__makeSource", source_json),
                ("book", "__makeBook", book),
                ("chapter", "__makeChapter", chapter),
            ] {
                let func: Function = globals
                    .get(factory)
                    .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
                let obj: JsValue = func
                    .call((json_to_js(&ctx, &data)?,))
                    .catch(&ctx)
                    .map_err(|e| NovelaError::JsRuntime(format!("{e}")))?;
                globals
                    .set(name, obj)
                    .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            }
            Ok::<_, NovelaError>(())
        })
    }
}

fn content_to_js_value(content: &Content) -> Value {
    match content {
        Content::Text(s) => Value::String(s.clone()),
        Content::Json(v) => v.clone(),
        Content::Groups(groups) => json!(groups),
    }
}

fn json_to_js<'js>(ctx: &Ctx<'js>, value: &Value) -> Result<JsValue<'js>> {
    Ok(match value {
        Value::Null => JsValue::new_null(ctx.clone()),
        Value::Bool(b) => JsValue::new_bool(ctx.clone(), *b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                if i >= i32::MIN as i64 && i <= i32::MAX as i64 {
                    JsValue::new_int(ctx.clone(), i as i32)
                } else {
                    JsValue::new_float(ctx.clone(), i as f64)
                }
            } else {
                JsValue::new_float(ctx.clone(), n.as_f64().unwrap_or(0.0))
            }
        }
        Value::String(s) => rquickjs::String::from_str(ctx.clone(), s)
            .map_err(|e| NovelaError::JsRuntime(e.to_string()))?
            .into_value(),
        Value::Array(items) => {
            let array = rquickjs::Array::new(ctx.clone())
                .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            for (i, item) in items.iter().enumerate() {
                array
                    .set(i, json_to_js(ctx, item)?)
                    .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            }
            array.into_value()
        }
        Value::Object(map) => {
            let object =
                Object::new(ctx.clone()).map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            for (k, v) in map {
                object
                    .set(k.as_str(), json_to_js(ctx, v)?)
                    .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            }
            object.into_value()
        }
    })
}

fn js_to_json(ctx: &Ctx<'_>, value: JsValue<'_>) -> Result<Value> {
    if value.is_null() || value.is_undefined() {
        return Ok(Value::Null);
    }
    if let Some(b) = value.as_bool() {
        return Ok(json!(b));
    }
    if let Some(i) = value.as_int() {
        return Ok(json!(i));
    }
    if let Some(f) = value.as_float() {
        if f.is_finite() && f.fract() == 0.0 && f.abs() < 9_007_199_254_740_992.0 {
            return Ok(json!(f as i64));
        }
        return Ok(serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number));
    }
    if let Some(s) = value.as_string() {
        return Ok(Value::String(
            s.to_string()
                .map_err(|e| NovelaError::JsRuntime(e.to_string()))?,
        ));
    }
    if let Some(array) = value.as_array() {
        let mut out = Vec::new();
        for item in array.iter::<JsValue>() {
            out.push(js_to_json(
                ctx,
                item.map_err(|e| NovelaError::JsRuntime(e.to_string()))?,
            )?);
        }
        return Ok(Value::Array(out));
    }
    if let Some(object) = value.as_object() {
        // Java wrapper unwrapping.
        for key in ["__javaMap", "_v", "_html", "_body"] {
            if let Ok(inner) = object.get::<_, JsValue>(key) {
                if !inner.is_undefined() && !inner.is_null() {
                    if key == "_body" {
                        continue;
                    }
                    return js_to_json(ctx, inner);
                }
            }
        }
        let mut map = Map::new();
        for key in object.keys::<String>() {
            let key = key.map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            let inner: JsValue = object
                .get(key.as_str())
                .map_err(|e| NovelaError::JsRuntime(e.to_string()))?;
            if inner.is_function() || inner.is_undefined() {
                continue;
            }
            map.insert(key, js_to_json(ctx, inner)?);
        }
        return Ok(Value::Object(map));
    }
    // BigInt and other primitives: stringify.
    let text: String = ctx
        .eval(format!(
            "String({})",
            serde_json::to_string(&value_to_debug(&value)).unwrap_or_default()
        ))
        .unwrap_or_default();
    Ok(Value::String(text))
}

fn value_to_debug(value: &JsValue<'_>) -> String {
    format!("{value:?}")
}

fn arg_str(args: &Value, key: &str) -> String {
    args.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
fn arg_bytes(args: &Value, key: &str) -> Vec<u8> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|v| v.as_i64().unwrap_or(0) as u8).collect())
        .unwrap_or_default()
}
fn bytes_value(bytes: Vec<u8>) -> Value {
    json!({"__bytes": bytes})
}

thread_local! {
    static CURRENT_JS: RefCell<Option<Rc<JsInner>>> = const { RefCell::new(None) };
}

pub fn set_current_js(js: Rc<JsInner>) {
    CURRENT_JS.with(|slot| *slot.borrow_mut() = Some(js));
}
pub fn current_js() -> Option<Rc<JsInner>> {
    CURRENT_JS.with(|slot| slot.borrow().clone())
}

fn native_call(shared: &Rc<RefCell<Shared>>, action: &str, args: &Value) -> Result<Value> {
    match action {
        "evalWebView" => {
            let js = current_js().ok_or_else(|| {
                NovelaError::JsRuntime("java.evalWebView called outside engine".into())
            })?;
            Ok(json!(js.eval_webview(
                &arg_str(args, "url"),
                &arg_str(args, "js")
            )?))
        }
        "http" => {
            let headers: BTreeMap<String, String> = args
                .get("headers")
                .and_then(Value::as_object)
                .map(|m| {
                    m.iter()
                        .map(|(k, v)| (k.clone(), value_string(v)))
                        .collect()
                })
                .unwrap_or_default();
            let mut headers = headers;
            if args
                .get("useSourceHeaders")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                if let Ok(source_headers) = crate::engine::header_map(shared) {
                    for (k, v) in source_headers {
                        headers.entry(k).or_insert(v);
                    }
                }
            }
            let spec = RequestSpec {
                method: arg_str(args, "method"),
                url: arg_str(args, "url"),
                headers,
                body: args
                    .get("body")
                    .and_then(Value::as_str)
                    .map(|s| s.as_bytes().to_vec()),
                follow_redirects: args.get("follow").and_then(Value::as_bool).unwrap_or(true),
                timeout_ms: args
                    .get("timeout")
                    .and_then(Value::as_u64)
                    .unwrap_or(30_000),
                ..Default::default()
            };
            let resp = shared.borrow_mut().http.execute(spec)?;
            if args
                .get("throwHttp")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                && resp.status >= 400
            {
                return Err(NovelaError::HttpStatus {
                    status: resp.status,
                    url: resp.url,
                });
            }
            Ok(json!({
                "status": resp.status, "url": resp.url, "headers": resp.headers,
                "body": resp.body, "cookies": resp.cookies
            }))
        }
        "httpBytes" => {
            let spec = RequestSpec {
                url: arg_str(args, "url"),
                ..Default::default()
            };
            let resp = shared.borrow_mut().http.execute(spec)?;
            Ok(bytes_value(resp.bytes))
        }
        "getString" | "getStringList" | "getElements" => {
            let js = current_js().ok_or_else(|| {
                NovelaError::JsRuntime("java.getString called outside engine".into())
            })?;
            let (content, base) = {
                let shared = shared.borrow();
                let content = match args.get("content").and_then(Value::as_str) {
                    Some(text) => Content::Text(text.to_owned()),
                    None => shared.current.clone(),
                };
                (content, shared.base_url.clone())
            };
            let rule_text = arg_str(args, "rule");
            match action {
                "getString" => Ok(json!(rule::eval_string(
                    &js, &content, &base, &rule_text, false
                )?)),
                "getStringList" => Ok(json!(rule::eval_list(
                    &js, &content, &base, &rule_text, false
                )?)),
                _ => {
                    let items = rule::eval_elements(&js, &content, &base, &rule_text)?;
                    Ok(json!(items.iter().map(Content::text).collect::<Vec<_>>()))
                }
            }
        }
        "getVar" => {
            let key = arg_str(args, "key");
            let shared = shared.borrow();
            let value = match key.as_str() {
                "bookName" => shared
                    .book
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                "title" => shared
                    .chapter
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                _ => shared
                    .chapter_vars
                    .get(&key)
                    .or_else(|| shared.book_vars.get(&key))
                    .or_else(|| shared.vars.get(&key))
                    .or_else(|| shared.source_vars.get(&key))
                    .cloned()
                    .unwrap_or_default(),
            };
            Ok(json!(value))
        }
        "putVar" => {
            let mut shared = shared.borrow_mut();
            shared
                .vars
                .insert(arg_str(args, "key"), arg_str(args, "value"));
            Ok(Value::Null)
        }
        "sourceGet" => Ok(json!(shared
            .borrow()
            .source_vars
            .get(&arg_str(args, "key"))
            .cloned()
            .unwrap_or_default())),
        "sourcePut" => {
            shared
                .borrow_mut()
                .source_vars
                .insert(arg_str(args, "key"), arg_str(args, "value"));
            Ok(Value::Null)
        }
        "sourceVariable" => {
            let mut shared = shared.borrow_mut();
            if arg_str(args, "op") == "set" {
                shared.source_variable = arg_str(args, "value");
                shared.header_map_cache = None;
            }
            Ok(json!(shared.source_variable))
        }
        "loginInfo" => {
            let mut shared = shared.borrow_mut();
            match arg_str(args, "op").as_str() {
                "put" => shared.login_info = arg_str(args, "value"),
                "remove" => shared.login_info.clear(),
                "map" => {
                    return Ok(
                        serde_json::from_str(&shared.login_info).unwrap_or_else(|_| json!({}))
                    )
                }
                _ => {}
            }
            Ok(json!(shared.login_info))
        }
        "loginHeader" => {
            let mut shared = shared.borrow_mut();
            match arg_str(args, "op").as_str() {
                "put" => {
                    shared.login_header = arg_str(args, "value");
                    shared.header_map_cache = None;
                }
                "remove" => {
                    shared.login_header.clear();
                    shared.header_map_cache = None;
                }
                _ => {}
            }
            Ok(json!(shared.login_header))
        }
        "headerMap" => Ok(json!(crate::engine::header_map(shared)?)),
        "bookVariable" | "chapterVariable" => {
            let mut shared = shared.borrow_mut();
            let map = if action == "bookVariable" {
                &mut shared.book_vars
            } else {
                &mut shared.chapter_vars
            };
            if arg_str(args, "op") == "put" {
                map.insert(arg_str(args, "key"), arg_str(args, "value"));
            }
            Ok(json!(map
                .get(&arg_str(args, "key"))
                .cloned()
                .unwrap_or_default()))
        }
        "cookieGet" => {
            let shared = shared.borrow();
            let url = arg_str(args, "url");
            match args.get("key").and_then(Value::as_str) {
                Some(key) => Ok(json!(shared.http.get_cookie_key(&url, key))),
                None => Ok(json!(shared.http.get_cookie(&url))),
            }
        }
        "cookieSet" => {
            shared
                .borrow_mut()
                .http
                .set_cookie(&arg_str(args, "url"), &arg_str(args, "cookie"));
            Ok(Value::Null)
        }
        "cookieRemove" => {
            shared
                .borrow_mut()
                .http
                .remove_cookie(&arg_str(args, "url"));
            Ok(Value::Null)
        }
        "cachePut" => {
            shared
                .borrow_mut()
                .cache
                .insert(arg_str(args, "key"), arg_str(args, "value"));
            Ok(Value::Null)
        }
        "cacheGet" => Ok(json!(shared
            .borrow()
            .cache
            .get(&arg_str(args, "key"))
            .cloned()
            .unwrap_or_default())),
        "cacheDelete" => {
            shared.borrow_mut().cache.remove(&arg_str(args, "key"));
            Ok(Value::Null)
        }
        "log" => {
            shared.borrow_mut().logs.push(arg_str(args, "message"));
            Ok(Value::Null)
        }
        "sleep" => {
            let ms = args
                .get("ms")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .min(10_000);
            std::thread::sleep(Duration::from_millis(ms));
            Ok(Value::Null)
        }
        "uuid" => Ok(json!(uuid::Uuid::new_v4().to_string())),
        "userAgent" => Ok(json!(DEFAULT_UA)),
        "absolutize" => Ok(json!(absolutize(
            &arg_str(args, "base"),
            &arg_str(args, "value")
        ))),
        "base64Encode" => Ok(json!(crypto::base64_encode(&arg_bytes(args, "data")))),
        "base64EncodeBytes" => Ok(bytes_value(
            crypto::base64_encode(&arg_bytes(args, "data")).into_bytes(),
        )),
        "base64Decode" => Ok(bytes_value(crypto::base64_decode_lenient(&arg_str(
            args, "text",
        ))?)),
        "hexDecode" => Ok(bytes_value(
            hex::decode(arg_str(args, "text").trim())
                .map_err(|e| NovelaError::ParseRule(e.to_string()))?,
        )),
        "digest" => Ok(bytes_value(crypto::digest(
            &arg_str(args, "alg"),
            &arg_bytes(args, "data"),
        )?)),
        "digestHex" => Ok(json!(hex::encode(crypto::digest(
            &arg_str(args, "alg"),
            &arg_bytes(args, "data"),
        )?))),
        "hmac" => Ok(bytes_value(crypto::hmac(
            &arg_str(args, "alg"),
            &arg_bytes(args, "key"),
            &arg_bytes(args, "data"),
        )?)),
        "hmacHex" => Ok(json!(hex::encode(crypto::hmac(
            &arg_str(args, "alg"),
            &arg_bytes(args, "key"),
            &arg_bytes(args, "data"),
        )?))),
        "cipher" => Ok(bytes_value(crypto::cipher_crypt(
            &arg_str(args, "transformation"),
            args.get("encrypt").and_then(Value::as_bool).unwrap_or(true),
            &arg_bytes(args, "key"),
            &arg_bytes(args, "iv"),
            &arg_bytes(args, "data"),
        )?)),
        "gzip" => Ok(bytes_value(crypto::gzip(
            &arg_bytes(args, "data"),
            args.get("compress")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )?)),
        "zlib" => Ok(bytes_value(crypto::zlib(
            &arg_bytes(args, "data"),
            args.get("compress")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        )?)),
        "strToBytes" => Ok(bytes_value(encode_text(
            &arg_str(args, "text"),
            Some(&arg_str(args, "charset")),
        ))),
        "bytesToStr" => Ok(json!(decode_bytes(
            &arg_bytes(args, "data"),
            Some(&arg_str(args, "charset")),
        ))),
        "encodeURI" => Ok(json!(form_encode(
            &arg_str(args, "text"),
            &arg_str(args, "charset")
        ))),
        "aesFork" => aes_fork(args),
        "elementHtml" => Ok(json!(rule::element_inner_html(&arg_str(args, "html")))),
        "elementText" => Ok(json!(rule::element_text(&arg_str(args, "html")))),
        "elementAttr" => Ok(json!(rule::element_attr(
            &arg_str(args, "html"),
            &arg_str(args, "name")
        ))),
        "elementTag" => Ok(json!(rule::element_tag(&arg_str(args, "html")))),
        "elementSelect" => Ok(json!(rule::element_select(
            &arg_str(args, "html"),
            &arg_str(args, "selector")
        ))),
        other => Err(NovelaError::UnsupportedApi(other.to_owned())),
    }
}

pub fn value_string(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if f.fract() == 0.0 {
                    format!("{f:.0}")
                } else {
                    f.to_string()
                }
            } else {
                n.to_string()
            }
        }
        other => other.to_string(),
    }
}

fn form_encode(text: &str, charset: &str) -> String {
    let bytes = encode_text(text, Some(charset));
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

fn aes_fork(args: &Value) -> Result<Value> {
    let data = arg_str(args, "data");
    let key_raw = arg_str(args, "key");
    let iv_raw = arg_str(args, "iv");
    let mode = arg_str(args, "mode");
    let encrypt = args.get("encrypt").and_then(Value::as_bool).unwrap_or(true);
    let key = fork_key_bytes(&key_raw);
    let iv = fork_key_bytes(&iv_raw);
    let transformation = if !mode.is_empty() {
        mode
    } else if iv.is_empty() {
        "AES/ECB/PKCS5Padding".into()
    } else {
        "AES/CBC/PKCS5Padding".into()
    };
    let input = if encrypt {
        data.as_bytes().to_vec()
    } else {
        crypto::base64_decode_lenient(&data).unwrap_or_else(|_| data.as_bytes().to_vec())
    };
    match crypto::cipher_crypt(&transformation, encrypt, &key, &iv, &input) {
        Ok(out) => Ok(json!(if encrypt {
            crypto::base64_encode(&out)
        } else {
            String::from_utf8_lossy(&out).into_owned()
        })),
        Err(e) => Ok(json!(e.to_string())),
    }
}

fn fork_key_bytes(raw: &str) -> Vec<u8> {
    if (raw.len() == 16 || raw.len() == 32) && raw.chars().all(|c| c.is_ascii_hexdigit()) {
        hex::decode(raw).unwrap_or_else(|_| raw.as_bytes().to_vec())
    } else {
        raw.as_bytes().to_vec()
    }
}
