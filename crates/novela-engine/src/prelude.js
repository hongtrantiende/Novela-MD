// Legado/Rhino compatibility prelude for QuickJS.
// Host access goes through __novela_call(action, jsonArgs) -> jsonResult.
// Binary data crosses the bridge as {__bytes:[0..255]}; Java byte arrays are
// exposed to source JS as signed-byte arrays like Rhino.
(function () {
  'use strict';
  function call(action, args) {
    var raw = __novela_call(action, JSON.stringify(args || {}));
    var out = JSON.parse(raw);
    if (!out.ok) throw new Error(out.error || ('UnsupportedApi: ' + action));
    return revive(out.value);
  }
  function revive(v) {
    if (v && typeof v === 'object') {
      if (Array.isArray(v.__bytes)) return v.__bytes.map(function (b) { return b > 127 ? b - 256 : b; });
      if (Array.isArray(v)) return v.map(revive);
      var o = {};
      for (var k in v) o[k] = revive(v[k]);
      return o;
    }
    return v;
  }
  function bytesOf(v) {
    if (v == null) return [];
    if (typeof v === 'string') return utf8Bytes(v);
    if (v instanceof Uint8Array) return Array.from(v);
    if (Array.isArray(v)) return v.map(function (b) { return b & 255; });
    if (v && v.__bytes) return v.__bytes;
    if (v && typeof v.getBytes === 'function') return bytesOf(v.getBytes('UTF-8'));
    return utf8Bytes(String(v));
  }
  function signed(bytes) { return bytes.map(function (b) { return b > 127 ? b - 256 : b; }); }
  function utf8Bytes(str) { var e = unescape(encodeURIComponent(String(str))); var out = []; for (var i = 0; i < e.length; i++) out.push(e.charCodeAt(i)); return out; }
  function utf8(bytes) { var b = bytesOf(bytes); var s = ''; for (var i = 0; i < b.length; i++) s += String.fromCharCode(b[i]); try { return decodeURIComponent(escape(s)); } catch (e) { return s; } }
  function unsupported(name) { return function () { throw new Error('UnsupportedApi: ' + name); }; }
  function headersArg(h) {
    if (!h) return {};
    if (typeof h === 'string') { try { return JSON.parse(h); } catch (e) { return {}; } }
    if (h && h.__javaMap) return h.__javaMap;
    if (h instanceof Map) { var o = {}; h.forEach(function (v, k) { o[k] = String(v); }); return o; }
    var out = {};
    for (var k in h) if (typeof h[k] !== 'function') out[k] = String(h[k]);
    return out;
  }
  function response(r) {
    if (!r) return r;
    r.body = function () { return this._body; };
    r.statusCode = function () { return this.status; };
    r.code = function () { return this.status; };
    r.message = function () { return this._message || ''; };
    r.url = function () { return this._url; };
    r.headers = function () { return this._headers; };
    r.header = function (n) { return this._headers[String(n).toLowerCase()] || null; };
    r.cookies = function () { return this._cookies || {}; };
    r.isSuccessful = function () { return this.status >= 200 && this.status < 300; };
    r.raw = function () { return this; };
    r.callTime = function () { return this._callTime || 0; };
    return r;
  }
  function http(method, url, body, headers, follow, throwHttp, timeout, useSourceHeaders) {
    url = String(url);
    headers = headersArg(headers);
    // Legado URL options: https://host/path,{"method":"POST","body":"..."}
    var optAt = url.indexOf(',{');
    if (optAt > 0) {
      try {
        var options = JSON.parse(url.slice(optAt + 1));
        url = url.slice(0, optAt);
        if (options.method) method = String(options.method).toUpperCase();
        if (body == null && options.body != null) {
          body = typeof options.body === 'string' ? options.body : JSON.stringify(options.body);
        }
        if (options.headers) {
          var oh = headersArg(options.headers);
          for (var k in oh) headers[k] = oh[k];
        }
        if (options.webView) throw new Error('UnsupportedApi: webView URL option (Android WebView host capability)');
      } catch (e) {
        if (String(e).indexOf('UnsupportedApi') >= 0) throw e;
      }
    }
    if (!/^https?:\/\//i.test(url) && typeof globalThis.baseUrl === 'string' && globalThis.baseUrl) {
      try { url = call('absolutize', { base: globalThis.baseUrl, value: url }); } catch (e) {}
    }
    var r = call('http', {
      method: method, url: url, body: body == null ? null : String(body),
      headers: headers, follow: !!follow, throwHttp: !!throwHttp,
      timeout: timeout || 30000, useSourceHeaders: !!useSourceHeaders
    });
    r._body = r.body; r._url = r.url; r._headers = r.headers; r._cookies = r.cookies;
    return response(r);
  }

  class JavaString {
    constructor(v) { this._v = v == null ? '' : String(v); }
    getBytes(charset) { return signed(call('strToBytes', { text: this._v, charset: charset || 'UTF-8' })); }
    toString() { return this._v; }
    valueOf() { return this._v; }
    length() { return this._v.length; }
    equals(o) { return this._v === String(o); }
    substring(a, b) { return this._v.substring(a, b); }
    charAt(i) { return this._v.charAt(i); }
    indexOf(s) { return this._v.indexOf(String(s)); }
    replace(a, b) { return this._v.split(String(a)).join(String(b)); }
    split(s) { return this._v.split(String(s)); }
    trim() { return this._v.trim(); }
    toLowerCase() { return this._v.toLowerCase(); }
    toUpperCase() { return this._v.toUpperCase(); }
    startsWith(s) { return this._v.startsWith(String(s)); }
    endsWith(s) { return this._v.endsWith(String(s)); }
    contains(s) { return this._v.indexOf(String(s)) >= 0; }
    isEmpty() { return this._v.length === 0; }
    static valueOf(v) { return String(v); }
    static format(fmt) {
      var args = Array.prototype.slice.call(arguments, 1), i = 0;
      return String(fmt).replace(/%[sd]/g, function () { return String(args[i++]); });
    }
  }
  class ArrayList extends Array {
    add(v) { this.push(v); return true; }
    addAll(list) { var self = this; Array.from(list || []).forEach(function (v) { self.push(v); }); return true; }
    get(i) { return this[i]; }
    set(i, v) { var old = this[i]; this[i] = v; return old; }
    size() { return this.length; }
    isEmpty() { return this.length === 0; }
    contains(v) { return this.indexOf(v) >= 0; }
    remove(v) {
      if (typeof v === 'number') return this.splice(v, 1)[0];
      var i = this.indexOf(v); if (i >= 0) this.splice(i, 1); return i >= 0;
    }
    clear() { this.length = 0; }
    toArray() { return Array.from(this); }
    iterator() { var i = 0, self = this; return { hasNext: function () { return i < self.length; }, next: function () { return self[i++]; } }; }
  }
  class HashMap {
    constructor(other) { this.__javaMap = {}; if (other) { var m = headersArg(other); for (var k in m) this.__javaMap[k] = m[k]; } }
    put(k, v) { var old = this.__javaMap[k]; this.__javaMap[k] = v; return old; }
    get(k) { return this.__javaMap[k]; }
    containsKey(k) { return k in this.__javaMap; }
    containsValue(v) { return Object.values(this.__javaMap).indexOf(v) >= 0; }
    remove(k) { var old = this.__javaMap[k]; delete this.__javaMap[k]; return old; }
    clear() { this.__javaMap = {}; }
    size() { return Object.keys(this.__javaMap).length; }
    isEmpty() { return this.size() === 0; }
    keySet() { return new Set(Object.keys(this.__javaMap)); }
    values() { return Object.values(this.__javaMap); }
    entrySet() { return Object.entries(this.__javaMap).map(function (e) { return { getKey: function () { return e[0]; }, getValue: function () { return e[1]; } }; }); }
    putAll(m) { var o = headersArg(m); for (var k in o) this.__javaMap[k] = o[k]; }
    toString() { return JSON.stringify(this.__javaMap); }
  }
  class SecretKeySpec { constructor(key, alg) { this._key = bytesOf(key); this._alg = alg; } getEncoded() { return signed(this._key); } getAlgorithm() { return this._alg; } }
  class IvParameterSpec { constructor(iv) { this._iv = bytesOf(iv); } getIV() { return signed(this._iv); } }
  class GCMParameterSpec { constructor(bits, iv) { this._bits = bits; this._iv = bytesOf(iv); } getIV() { return signed(this._iv); } }
  class MessageDigest {
    constructor(alg) { this._alg = alg; this._data = []; }
    update(data) { this._data = this._data.concat(bytesOf(data)); }
    digest(data) { if (data != null) this.update(data); return signed(call('digest', { alg: this._alg, data: this._data })); }
    reset() { this._data = []; }
    static getInstance(alg) { return new MessageDigest(alg); }
  }
  class Mac {
    constructor(alg) { this._alg = alg; this._key = []; this._data = []; }
    init(key) { this._key = key && key._key ? key._key : bytesOf(key); }
    update(data) { this._data = this._data.concat(bytesOf(data)); }
    doFinal(data) { if (data != null) this.update(data); return signed(call('hmac', { alg: this._alg, key: this._key, data: this._data })); }
    static getInstance(alg) { return new Mac(alg); }
  }
  class Cipher {
    constructor(transformation) { this._t = transformation; this._mode = 1; this._key = []; this._iv = []; }
    init(mode, key, params) {
      this._mode = mode;
      this._key = key && key._key ? key._key : bytesOf(key);
      this._iv = params && params._iv ? params._iv : [];
    }
    doFinal(data) {
      return signed(call('cipher', {
        transformation: this._t, encrypt: this._mode === 1,
        key: this._key, iv: this._iv, data: bytesOf(data)
      }));
    }
    update(data) { return this.doFinal(data); }
    static getInstance(t) { return new Cipher(t); }
  }
  Cipher.ENCRYPT_MODE = 1; Cipher.DECRYPT_MODE = 2;
  var Base64 = {
    getEncoder: function () { return { encode: function (b) { return signed(call('base64EncodeBytes', { data: bytesOf(b) })); }, encodeToString: function (b) { return call('base64Encode', { data: bytesOf(b) }); }, withoutPadding: function () { return this; }, withUrlEncoder: function () { return this; } }; },
    getUrlEncoder: function () { return Base64.getEncoder(); },
    getMimeEncoder: function () { return Base64.getEncoder(); },
    getDecoder: function () { return { decode: function (s) { return signed(call('base64Decode', { text: typeof s === 'string' ? s : utf8(s) })); } }; },
    getUrlDecoder: function () { return Base64.getDecoder(); },
    getMimeDecoder: function () { return Base64.getDecoder(); }
  };
  var AndroidBase64 = {
    DEFAULT: 0, NO_PADDING: 1, NO_WRAP: 2, URL_SAFE: 8,
    encodeToString: function (b) { return call('base64Encode', { data: bytesOf(b) }); },
    encode: function (b) { return signed(call('base64EncodeBytes', { data: bytesOf(b) })); },
    decode: function (s) { return signed(call('base64Decode', { text: typeof s === 'string' ? s : utf8(s) })); }
  };
  class JavaURL {
    constructor(base, spec) {
      var u = spec == null ? new URL(String(base)) : new URL(String(spec), String(base));
      this._u = u;
    }
    toString() { return this._u.toString(); }
    toExternalForm() { return this._u.toString(); }
    getProtocol() { return this._u.protocol.replace(':', ''); }
    getHost() { return this._u.hostname; }
    getPort() { return this._u.port ? Number(this._u.port) : -1; }
    getPath() { return this._u.pathname; }
    getQuery() { return this._u.search ? this._u.search.slice(1) : null; }
    getFile() { return this._u.pathname + this._u.search; }
    getRef() { return this._u.hash ? this._u.hash.slice(1) : null; }
    openConnection() { return new HttpURLConnection(this._u.toString()); }
    openStream() { return signed(call('httpBytes', { url: this._u.toString() })); }
  }
  class HttpURLConnection {
    constructor(url) { this._url = url; this._method = 'GET'; this._headers = {}; this._body = null; }
    setRequestMethod(m) { this._method = m; }
    setRequestProperty(k, v) { this._headers[k] = String(v); }
    addRequestProperty(k, v) { this._headers[k] = String(v); }
    setDoOutput() {}
    setDoInput() {}
    setConnectTimeout() {}
    setReadTimeout() {}
    setInstanceFollowRedirects() {}
    getOutputStream() { var self = this; return { write: function (b) { self._body = utf8(b); }, flush: function () {}, close: function () {} }; }
    _run() { if (!this._resp) this._resp = http(this._method, this._url, this._body, this._headers, true, false); return this._resp; }
    getResponseCode() { return this._run().status; }
    getHeaderField(n) { return this._run().header(n); }
    getInputStream() { return signed(call('strToBytes', { text: this._run().body(), charset: 'UTF-8' })); }
    getErrorStream() { return this.getInputStream(); }
    disconnect() {}
  }
  class BigInteger {
    constructor(v, radix) {
      if (typeof v === 'number') this._v = BigInt(v);
      else if (Array.isArray(v)) { var hex = bytesOf(v).map(function (b) { return b.toString(16).padStart(2, '0'); }).join(''); this._v = BigInt('0x' + (hex || '0')); }
      else this._v = BigInt(String(v), radix);
    }
    toString(radix) { return this._v.toString(radix || 10); }
    add(o) { return BigInteger.valueOf(this._v + BigInt(String(o))); }
    subtract(o) { return BigInteger.valueOf(this._v - BigInt(String(o))); }
    multiply(o) { return BigInteger.valueOf(this._v * BigInt(String(o))); }
    modPow(e, m) {
      var b = this._v % BigInt(String(m)), exp = BigInt(String(e)), mod = BigInt(String(m)), r = 1n;
      while (exp > 0n) { if (exp & 1n) r = r * b % mod; b = b * b % mod; exp >>= 1n; }
      return BigInteger.valueOf(r);
    }
    toByteArray() { var hex = this._v.toString(16); if (hex.length % 2) hex = '0' + hex; var out = []; for (var i = 0; i < hex.length; i += 2) out.push(parseInt(hex.substr(i, 2), 16)); return signed(out); }
    static valueOf(v) { var b = new BigInteger(0); b._v = BigInt(v); return b; }
  }
  BigInteger.ONE = BigInteger.valueOf(1); BigInteger.ZERO = BigInteger.valueOf(0); BigInteger.TEN = BigInteger.valueOf(10);
  class ByteArrayOutputStream {
    constructor() { this._data = []; }
    write(b) { if (typeof b === 'number') this._data.push(b & 255); else this._data = this._data.concat(bytesOf(b)); }
    toByteArray() { return signed(this._data); }
    toString(charset) { return call('bytesToStr', { data: this._data, charset: charset || 'UTF-8' }); }
    size() { return this._data.length; }
    close() {}
  }
  function elements(list) {
    var out = Array.from(list || []);
    out.attr = function (n) { return out.length ? out[0].attr(n) : ''; };
    out.text = function () { return out.map(function (e) { return e.text(); }).join(' '); };
    out.html = function () { return out.length ? out[0].html() : ''; };
    out.outerHtml = function () { return out.map(function (e) { return e.outerHtml(); }).join(''); };
    out.first = function () { return out[0] || null; };
    out.last = function () { return out[out.length - 1] || null; };
    out.size = function () { return out.length; };
    out.isEmpty = function () { return out.length === 0; };
    out.toArray = function () { return Array.from(out); };
    out.iterator = function () { var i = 0; return { hasNext: function () { return i < out.length; }, next: function () { return out[i++]; } }; };
    return out;
  }
  function element(html) {
    return {
      _html: html,
      html: function () { return call('elementHtml', { html: html }); },
      outerHtml: function () { return html; },
      text: function () { return call('elementText', { html: html }); },
      ownText: function () { return call('elementText', { html: html }); },
      attr: function (n) { return call('elementAttr', { html: html, name: String(n) }); },
      select: function (sel) { return elements(call('elementSelect', { html: html, selector: String(sel) }).map(element)); },
      getElementsByTag: function (t) { return this.select(t); },
      getElementsByClass: function (c) { return this.select('.' + c); },
      getElementById: function (id) { var r = this.select('#' + id); return r[0] || null; },
      tagName: function () { return call('elementTag', { html: html }); },
      toString: function () { return html; }
    };
  }
  var Jsoup = {
    parse: function (html, base) { return element(String(html)); },
    connect: function (url) {
      var req = { _url: String(url), _method: 'GET', _headers: {}, _data: {}, _body: null,
        header: function (k, v) { this._headers[k] = String(v); return this; },
        headers: function (h) { this._headers = headersArg(h); return this; },
        data: function (k, v) { if (typeof k === 'object') { var o = headersArg(k); for (var x in o) this._data[x] = o[x]; } else this._data[k] = String(v); return this; },
        requestBody: function (b) { this._body = String(b); return this; },
        method: function (m) { this._method = String(m && m._name ? m._name : m); return this; },
        ignoreContentType: function () { return this; }, ignoreHttpErrors: function () { return this; },
        followRedirects: function () { return this; }, timeout: function () { return this; },
        userAgent: function (ua) { this._headers['User-Agent'] = String(ua); return this; },
        referrer: function (r) { this._headers.Referer = String(r); return this; },
        cookie: function (k, v) { this._headers.Cookie = k + '=' + v; return this; },
        cookies: function () { return this; },
        execute: function () {
          var body = this._body;
          if (body == null && Object.keys(this._data).length) body = Object.entries(this._data).map(function (e) { return encodeURIComponent(e[0]) + '=' + encodeURIComponent(e[1]); }).join('&');
          return http(this._method, this._url, body, this._headers, false, false);
        },
        get: function () { this._method = 'GET'; var r = this.execute(); return element(r.body()); },
        post: function () { this._method = 'POST'; var r = this.execute(); return element(r.body()); }
      };
      return req;
    }
  };
  function OkRequestBuilder() { this._url = ''; this._headers = {}; this._method = 'GET'; this._body = null; }
  OkRequestBuilder.prototype.url = function (u) { this._url = String(u); return this; };
  OkRequestBuilder.prototype.header = function (k, v) { this._headers[k] = String(v); return this; };
  OkRequestBuilder.prototype.addHeader = OkRequestBuilder.prototype.header;
  OkRequestBuilder.prototype.get = function () { this._method = 'GET'; return this; };
  OkRequestBuilder.prototype.post = function (b) { this._method = 'POST'; this._body = b && b._body != null ? b._body : String(b || ''); return this; };
  OkRequestBuilder.prototype.method = function (m, b) { this._method = m; if (b) this._body = b._body != null ? b._body : String(b); return this; };
  OkRequestBuilder.prototype.build = function () { return { _url: this._url, _headers: this._headers, _method: this._method, _body: this._body }; };
  function OkClientBuilder() { this._timeout = 30000; }
  ['connectTimeout','readTimeout','writeTimeout','callTimeout','followRedirects','followSslRedirects','retryOnConnectionFailure','cookieJar','addInterceptor','addNetworkInterceptor','dns','proxy','sslSocketFactory','hostnameVerifier'].forEach(function (m) {
    OkClientBuilder.prototype[m] = function () { return this; };
  });
  OkClientBuilder.prototype.build = function () { return new OkClient(); };
  function OkClient() {}
  OkClient.prototype.newCall = function (req) {
    return { execute: function () {
      var r = http(req._method || 'GET', req._url, req._body, req._headers, true, false);
      return {
        code: function () { return r.status; }, isSuccessful: function () { return r.isSuccessful(); },
        header: function (n) { return r.header(n); }, headers: function () { return r.headers(); },
        body: function () { var text = r.body(); return { string: function () { return text; }, bytes: function () { return signed(call('strToBytes', { text: text, charset: 'UTF-8' })); }, close: function () {} }; },
        close: function () {}
      };
    } };
  };

  globalThis.Packages = {
    java: {
      lang: {
        String: JavaString,
        Integer: { parseInt: function (s) { return parseInt(s, 10); }, valueOf: function (s) { return parseInt(s, 10); }, toString: function (n, r) { return Number(n).toString(r || 10); } },
        Long: { parseLong: function (s) { return Number(s); }, valueOf: function (s) { return Number(s); }, toString: function (n, r) { return Number(n).toString(r || 10); } },
        Double: { parseDouble: function (s) { return parseFloat(s); }, valueOf: function (s) { return parseFloat(s); } },
        Boolean: { parseBoolean: function (s) { return String(s) === 'true'; } },
        Math: Math,
        Thread: { sleep: function (ms) { call('sleep', { ms: Number(ms) }); } },
        System: { currentTimeMillis: function () { return Date.now(); }, nanoTime: function () { return Date.now() * 1000000; } },
        StringBuilder: class { constructor(v) { this._v = v == null ? '' : String(v); } append(v) { this._v += String(v); return this; } toString() { return this._v; } length() { return this._v.length; } }
      },
      util: {
        ArrayList: ArrayList, HashMap: HashMap, LinkedHashMap: HashMap,
        Arrays: {
          copyOf: function (a, n) { var out = Array.from(a).slice(0, n); while (out.length < n) out.push(0); return out; },
          copyOfRange: function (a, from, to) { return Array.from(a).slice(from, to); },
          asList: function () { var l = new ArrayList(); Array.prototype.forEach.call(arguments, function (v) { l.push(v); }); return l; },
          toString: function (a) { return '[' + Array.from(a).join(', ') + ']'; },
          sort: function (a) { Array.from(a).sort(); }
        },
        Base64: Base64,
        UUID: { randomUUID: function () { var u = call('uuid', {}); return { toString: function () { return u; } }; }, fromString: function (s) { return { toString: function () { return String(s); } }; } },
        Date: Date,
        concurrent: { TimeUnit: { SECONDS: { toMillis: function (n) { return n * 1000; } }, MILLISECONDS: { toMillis: function (n) { return n; } } } },
        zip: {
          Inflater: class { constructor(nowrap) { this._nowrap = nowrap; } setInput(b) { this._data = bytesOf(b); } inflate(out) { var r = call('zlib', { data: this._data, compress: false }); for (var i = 0; i < Math.min(out.length, r.length); i++) out[i] = r[i] > 127 ? r[i] - 256 : r[i]; return r.length; } end() {} },
          Deflater: class { setInput(b) { this._data = bytesOf(b); } finish() {} deflate(out) { var r = call('zlib', { data: this._data, compress: true }); for (var i = 0; i < Math.min(out.length, r.length); i++) out[i] = r[i] > 127 ? r[i] - 256 : r[i]; return r.length; } end() {} },
          GZIPInputStream: class { constructor(b) { this._data = call('gzip', { data: bytesOf(b), compress: false }); } readAllBytes() { return signed(this._data); } close() {} },
          GZIPOutputStream: class { constructor(out) { this._out = out; this._data = []; } write(b) { this._data = this._data.concat(bytesOf(b)); } finish() { var r = call('gzip', { data: this._data, compress: true }); if (this._out) this._out.write(signed(r)); } close() { this.finish(); } }
        }
      },
      security: { MessageDigest: MessageDigest, SecureRandom: class { nextInt(n) { return Math.floor(Math.random() * (n || 2147483647)); } nextBytes(b) { for (var i = 0; i < b.length; i++) b[i] = Math.floor(Math.random() * 256) - 128; } } },
      net: {
        URL: JavaURL, HttpURLConnection: HttpURLConnection,
        URLEncoder: { encode: function (s, enc) { return call('encodeURI', { text: String(s), charset: enc || 'UTF-8' }); } },
        URLDecoder: { decode: function (s) { return decodeURIComponent(String(s).replace(/\+/g, ' ')); } }
      },
      nio: {
        charset: { Charset: { forName: function (n) { return { name: function () { return n; } }; }, defaultCharset: function () { return { name: function () { return 'UTF-8'; } }; } } },
        ByteBuffer: { allocate: function (n) { return { _data: new Array(n).fill(0), put: function (b) { this._data = bytesOf(b); return this; }, array: function () { return signed(this._data); }, flip: function () { return this; } }; }, wrap: function (b) { return { _data: bytesOf(b), array: function () { return signed(this._data); } }; } }
      },
      io: {
        ByteArrayOutputStream: ByteArrayOutputStream,
        ByteArrayInputStream: class { constructor(b) { this._data = bytesOf(b); } readAllBytes() { return signed(this._data); } close() {} },
        InputStreamReader: class { constructor(stream, charset) { this._text = call('bytesToStr', { data: bytesOf(stream), charset: charset || 'UTF-8' }); } },
        BufferedReader: class { constructor(reader) { this._lines = String(reader && reader._text != null ? reader._text : reader).split(/\r?\n/); this._i = 0; } readLine() { return this._i < this._lines.length ? this._lines[this._i++] : null; } close() {} }
      },
      math: { BigInteger: BigInteger }
    },
    javax: { crypto: { Cipher: Cipher, Mac: Mac, spec: { SecretKeySpec: SecretKeySpec, IvParameterSpec: IvParameterSpec, GCMParameterSpec: GCMParameterSpec } } },
    android: { util: { Base64: AndroidBase64 } },
    org: {
      jsoup: { Jsoup: Jsoup, Connection: { Method: { GET: { _name: 'GET' }, POST: { _name: 'POST' }, DELETE: { _name: 'DELETE' }, PUT: { _name: 'PUT' }, HEAD: { _name: 'HEAD' } } } },
      greenrobot: { eventbus: { EventBus: { getDefault: function () { return { post: function () {} }; } } } }
    },
    okhttp3: {
      Request: { Builder: OkRequestBuilder },
      RequestBody: { create: function (a, b) { return { _body: String(b == null ? a : b) }; } },
      MediaType: { parse: function (s) { return String(s); }, get: function (s) { return String(s); } },
      OkHttpClient: Object.assign(OkClient, { Builder: OkClientBuilder })
    },
    io: { legado: { app: { constant: { EventBus: {} } } } },
    cn: { hutool: { crypto: { SecureUtil: {}, digest: { DigestUtil: {} } }, core: { codec: { Base64: { encode: function (s) { return call('base64Encode', { data: bytesOf(s) }); }, decodeStr: function (s) { return utf8(call('base64Decode', { text: String(s) })); } } } } } }
  };

  globalThis.java = {
    ajax: function (url, timeout) {
      try { return http('GET', url, null, {}, true, false, timeout, true).body(); }
      catch (e) { return String(e && e.stack || e); }
    },
    ajaxAll: function (urls) {
      return Array.from(urls || []).map(function (u) {
        try { return http('GET', u, null, {}, true, false, null, true); }
        catch (e) { return response({ status: 0, _body: String(e), _url: String(u), _headers: {}, _cookies: {} }); }
      });
    },
    ajaxTestAll: function (urls) { return this.ajaxAll(urls); },
    connect: function (url, headerJson, timeout) {
      try { return http('GET', url, null, headersArg(headerJson), true, false, timeout, true); }
      catch (e) { return response({ status: 0, _body: String(e && e.stack || e), _url: String(url), _headers: {}, _cookies: {} }); }
    },
    get: function (url, headers, timeout) {
      if (headers == null || typeof headers === 'number') return call('getVar', { key: String(url) });
      return http('GET', url, null, headers, false, true, timeout);
    },
    head: function (url, headers, timeout) { return http('HEAD', url, null, headers, false, true, timeout); },
    post: function (url, body, headers, timeout) { return http('POST', url, body, headers, false, true, timeout); },
    put: function (k, v) { call('putVar', { key: String(k), value: v == null ? '' : String(v) }); return v; },
    getString: function (rule, content) { return call('getString', { rule: String(rule), content: content == null ? null : String(content) }); },
    getStringList: function (rule, content) { return call('getStringList', { rule: String(rule), content: content == null ? null : String(content) }); },
    getElement: function (rule) { var r = call('getElements', { rule: String(rule) }); return r.length ? element(r[0]) : null; },
    getElements: function (rule) { return elements(call('getElements', { rule: String(rule) }).map(element)); },
    log: function (msg) { call('log', { message: String(msg) }); return msg; },
    logType: function (msg) { return this.log(msg); },
    toast: function (msg) { call('log', { message: '[toast] ' + String(msg) }); },
    longToast: function (msg) { call('log', { message: '[toast] ' + String(msg) }); },
    base64Encode: function (v) { return call('base64Encode', { data: bytesOf(v) }); },
    base64Decode: function (s, charset) { return call('bytesToStr', { data: call('base64Decode', { text: String(s) }), charset: typeof charset === 'string' ? charset : 'UTF-8' }); },
    base64DecodeToByteArray: function (s) { return signed(call('base64Decode', { text: String(s) })); },
    hexEncodeToString: function (b) { return bytesOf(b).map(function (x) { return x.toString(16).padStart(2, '0'); }).join(''); },
    hexDecodeToByteArray: function (s) { return signed(call('hexDecode', { text: String(s) })); },
    hexDecodeToString: function (s) { return utf8(call('hexDecode', { text: String(s) })); },
    md5Encode: function (s) { return call('digestHex', { alg: 'MD5', data: bytesOf(s) }); },
    md5Encode16: function (s) { return this.md5Encode(s).substr(8, 16); },
    digestHex: function (data, alg) { return call('digestHex', { alg: alg, data: bytesOf(data) }); },
    digestBase64Str: function (data, alg) { return call('base64Encode', { data: call('digest', { alg: alg, data: bytesOf(data) }) }); },
    HMacHex: function (data, alg, key) { return call('hmacHex', { alg: alg, key: bytesOf(key), data: bytesOf(data) }); },
    HMacBase64: function (data, alg, key) { return call('base64Encode', { data: call('hmac', { alg: alg, key: bytesOf(key), data: bytesOf(data) }) }); },
    strToBytes: function (s, charset) { return signed(call('strToBytes', { text: String(s), charset: charset || 'UTF-8' })); },
    bytesToStr: function (b, charset) { return call('bytesToStr', { data: bytesOf(b), charset: charset || 'UTF-8' }); },
    createSymmetricCrypto: function (transformation, key, iv) {
      var k = bytesOf(key), v = iv == null ? [] : bytesOf(iv);
      function crypt(enc, data) { return call('cipher', { transformation: transformation, encrypt: enc, key: k, iv: v, data: bytesOf(data) }); }
      return {
        encrypt: function (d) { return signed(crypt(true, d)); },
        decrypt: function (d) { return signed(crypt(false, d)); },
        encryptBase64: function (d) { return call('base64Encode', { data: crypt(true, d) }); },
        encryptHex: function (d) { return crypt(true, d).map(function (x) { return x.toString(16).padStart(2, '0'); }).join(''); },
        decryptStr: function (d) { return utf8(crypt(false, typeof d === 'string' ? call('base64Decode', { text: d }) : d)); }
      };
    },
    aesBase64DecodeToString: function (data, key, transformation, iv) {
      var plain = call('cipher', { transformation: transformation || 'AES/ECB/PKCS5Padding', encrypt: false, key: bytesOf(key), iv: iv ? bytesOf(iv) : [], data: call('base64Decode', { text: String(data) }) });
      return utf8(plain);
    },
    aesEncrypt: function (data, key, iv, mode) { return call('aesFork', { data: String(data), key: String(key), iv: iv == null ? '' : String(iv), mode: mode || '', encrypt: true }); },
    aesDecrypt: function (data, key, iv, mode) { return call('aesFork', { data: String(data), key: String(key), iv: iv == null ? '' : String(iv), mode: mode || '', encrypt: false }); },
    encodeURI: function (s, enc) { return call('encodeURI', { text: String(s), charset: enc || 'UTF-8' }); },
    timeFormat: function (t) { return new Date(Number(t)).toISOString().replace('T', ' ').substr(0, 19); },
    timeFormatUTC: function (t) { return new Date(Number(t)).toISOString(); },
    randomUUID: function () { return call('uuid', {}); },
    androidId: function () { return 'novela-md'; },
    getWebViewUA: function () { return call('userAgent', {}); },
    getCookie: function (tag, key) { return call('cookieGet', { url: String(tag), key: key || null }); },
    getSource: function () { return globalThis.source; },
    sleep: function (ms) { call('sleep', { ms: Number(ms) }); },
    toURL: function (url, base) { return call('absolutize', { base: base || String(globalThis.baseUrl || ''), value: String(url) }); },
    htmlFormat: function (s) { return String(s); },
    t2s: function (s) { return String(s); },
    s2t: function (s) { return String(s); },
    toNumChapter: function (s) { var m = String(s).match(/\d+/); return m ? Number(m[0]) : 0; },
    getThemeMode: function () { return 'light'; },
    getThemeConfig: function () { return {}; },
    getReadBookConfig: function () { return '{}'; },
    getReadBookConfigMap: function () { return {}; },
    refreshExplore: function () {}, refreshTocUrl: function () {}, refreshContent: function () {}, refreshBookToc: function () {},
    reLoginView: function () {}, reUiView: function () {}, upLoginData: function () {}, setContent: function () {},
    searchBook: function () {}, openUrl: function () {}, open: function () {},
    webView: unsupported('java.webView (Android WebView host capability)'),
    webViewGetSource: unsupported('java.webViewGetSource (Android WebView host capability)'),
    webViewGetOverrideUrl: unsupported('java.webViewGetOverrideUrl (Android WebView host capability)'),
    evalWebView: function (url, js) { return call('evalWebView', { url: String(url), js: String(js) }); },
    startBrowser: unsupported('java.startBrowser (browser host capability)'),
    startBrowserAwait: unsupported('java.startBrowserAwait (browser host capability)'),
    getVerificationCode: unsupported('java.getVerificationCode (verification UI host capability)'),
    showBrowser: unsupported('java.showBrowser (browser host capability)')
  };
  // Unknown java.* members fail loudly with their name.
  globalThis.java = new Proxy(globalThis.java, {
    get: function (target, prop) {
      if (prop in target) return target[prop];
      if (typeof prop === 'string') return unsupported('java.' + prop);
      return undefined;
    }
  });

  // Rhino exposes package roots directly as well as through Packages.
  // `java` is also the JsExtensions binding in Legado, so package members are
  // attached to that object without replacing its API methods.
  globalThis.java.lang = Packages.java.lang;
  globalThis.java.util = Packages.java.util;
  globalThis.java.net = Packages.java.net;
  globalThis.java.io = Packages.java.io;
  globalThis.java.security = Packages.java.security;
  globalThis.java.nio = Packages.java.nio;
  globalThis.java.math = Packages.java.math;
  globalThis.javax = Packages.javax;
  globalThis.android = Packages.android;
  globalThis.org = Packages.org;
  globalThis.okhttp3 = Packages.okhttp3;
  globalThis.cn = Packages.cn;

  globalThis.cookie = {
    getCookie: function (url) { return call('cookieGet', { url: String(url), key: null }); },
    setCookie: function (url, c) { call('cookieSet', { url: String(url), cookie: String(c) }); },
    replaceCookie: function (url, c) { call('cookieSet', { url: String(url), cookie: String(c) }); },
    removeCookie: function (url) { call('cookieRemove', { url: String(url) }); },
    getKey: function (url, key) { return call('cookieGet', { url: String(url), key: String(key) }); },
    cookieToMap: function (c) { var o = {}; String(c).split(';').forEach(function (p) { var i = p.indexOf('='); if (i > 0) o[p.slice(0, i).trim()] = p.slice(i + 1).trim(); }); return o; },
    mapToCookie: function (m) { return Object.entries(headersArg(m)).map(function (e) { return e[0] + '=' + e[1]; }).join('; '); }
  };
  globalThis.cache = {
    put: function (k, v) { call('cachePut', { key: String(k), value: String(v) }); },
    get: function (k) { return call('cacheGet', { key: String(k) }); },
    delete: function (k) { call('cacheDelete', { key: String(k) }); },
    putMemory: function (k, v) { this.put(k, v); },
    getFromMemory: function (k) { return this.get(k); },
    deleteMemory: function (k) { this.delete(k); }
  };
})();

globalThis.__makeResponse = function (data) {
  var r = Object.assign({}, data);
  r._body = data.body; r._url = data.url; r._headers = data.headers || {}; r._cookies = data.cookies || {};
  r.body = function () { return this._body; };
  r.statusCode = function () { return this.status; };
  r.code = function () { return this.status; };
  r.message = function () { return this._message || ''; };
  r.url = function () { return this._url; };
  r.headers = function () { return this._headers; };
  r.header = function (n) { return this._headers[String(n).toLowerCase()] || null; };
  r.cookies = function () { return this._cookies || {}; };
  r.isSuccessful = function () { return this.status >= 200 && this.status < 300; };
  r.raw = function () { return this; };
  r.callTime = function () { return this._callTime || 0; };
  return r;
};

// Entity factories installed by Rust after the prelude.
globalThis.__makeSource = function (data) {
  var s = Object.assign({}, data);
  s.get = function (k) { return JSON.parse(__novela_call('sourceGet', JSON.stringify({ key: String(k) }))).value; };
  s.put = function (k, v) { __novela_call('sourcePut', JSON.stringify({ key: String(k), value: v == null ? '' : String(v) })); return v; };
  s.getVariable = function () { return JSON.parse(__novela_call('sourceVariable', JSON.stringify({ op: 'get' }))).value; };
  s.setVariable = function (v) { __novela_call('sourceVariable', JSON.stringify({ op: 'set', value: v == null ? '' : String(v) })); };
  s.getLoginInfoMap = function () { var m = JSON.parse(__novela_call('loginInfo', JSON.stringify({ op: 'map' }))).value || {}; if (!m.get) m.get = function (k) { return m[k]; }; if (!m.containsKey) m.containsKey = function (k) { return k in m; }; return m; };
  s.getLoginInfo = function () { return JSON.parse(__novela_call('loginInfo', JSON.stringify({ op: 'get' }))).value || ''; };
  s.putLoginInfo = function (v) { __novela_call('loginInfo', JSON.stringify({ op: 'put', value: typeof v === 'string' ? v : JSON.stringify(v) })); };
  s.removeLoginInfo = function () { __novela_call('loginInfo', JSON.stringify({ op: 'remove' })); };
  s.getLoginHeader = function () { return JSON.parse(__novela_call('loginHeader', JSON.stringify({ op: 'get' }))).value || ''; };
  s.putLoginHeader = function (v) { __novela_call('loginHeader', JSON.stringify({ op: 'put', value: typeof v === 'string' ? v : JSON.stringify(v) })); };
  s.removeLoginHeader = function () { __novela_call('loginHeader', JSON.stringify({ op: 'remove' })); };
  s.getHeaderMap = function () { var m = JSON.parse(__novela_call('headerMap', JSON.stringify({}))).value || {}; if (!m.get) m.get = function (k) { return m[k]; }; if (!m.containsKey) m.containsKey = function (k) { return k in m; }; return m; };
  s.login = function () { throw new Error('UnsupportedApi: source.login (login UI host capability)'); };
  s.refreshExplore = function () {};
  s.evalJS = function (code) { return eval(String(code)); };
  s.getKey = function () { return s.bookSourceUrl; };
  return s;
};
globalThis.__makeBook = function (data) {
  var b = Object.assign({}, data || {});
  b.putVariable = function (k, v) { __novela_call('bookVariable', JSON.stringify({ op: 'put', key: String(k), value: v == null ? '' : String(v) })); return v; };
  b.getVariable = function (k) { return JSON.parse(__novela_call('bookVariable', JSON.stringify({ op: 'get', key: String(k) }))).value; };
  b.putBigVariable = b.putVariable; b.getBigVariable = b.getVariable;
  return b;
};
globalThis.__makeChapter = function (data) {
  var c = Object.assign({}, data || {});
  c.putVariable = function (k, v) { __novela_call('chapterVariable', JSON.stringify({ op: 'put', key: String(k), value: v == null ? '' : String(v) })); return v; };
  c.getVariable = function (k) { return JSON.parse(__novela_call('chapterVariable', JSON.stringify({ op: 'get', key: String(k) }))).value; };
  c.putBigVariable = c.putVariable; c.getBigVariable = c.getVariable;
  return c;
};
