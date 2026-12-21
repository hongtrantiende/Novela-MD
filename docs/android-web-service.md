# Android test APK + Web Service

Build: `scripts/build_android.sh` (JDK 17, Android SDK/NDK, Rust arm64 target).
The APK bundles only the encrypted Sáng Tác Việt VN/ZH source JSON. The NVS1
key is entered once in the app and stored encrypted with Android Keystore; it
is not embedded in the APK or repository.

The v3 test APK opens on a plain-framework diagnostic screen first (no
Compose, AndroidX Startup, Keystore, JNA, or Rust native code runs until a
button is pressed). From there, open the Compose UI or test the native
library explicitly. Uncaught Java/Kotlin crashes are written to
`Android/data/dev.hongtrantiende.novelamd/files/crash-latest.txt` and shown
on the diagnostic screen at next launch.

Web Service is off by default. Turning it on in the app starts port 1122 and
shows a fresh pairing token plus LAN/Tailscale addresses. Every endpoint
requires `Authorization: Bearer <token>` (or `X-Novela-Token`). There is no
CORS reflection and no write/delete API.

```bash
curl -H "Authorization: Bearer TOKEN" "http://PHONE_IP:1122/health"
curl -H "Authorization: Bearer TOKEN" "http://PHONE_IP:1122/getBookSources"
curl -H "Authorization: Bearer TOKEN" "http://PHONE_IP:1122/search?source=VN&keyword=ti%C3%AAn%20hi%E1%BB%87p"
curl -H "Authorization: Bearer TOKEN" "http://PHONE_IP:1122/exploreTabs?source=VN"
curl -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{"source":"VN","book":{...}}' "http://PHONE_IP:1122/bookInfo"
curl -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{"source":"VN","book":{...}}' "http://PHONE_IP:1122/toc"
curl -H "Authorization: Bearer TOKEN" -H "Content-Type: application/json" \
  -d '{"source":"VN","book":{...},"chapter":{...},"next_chapter_url":""}' \
  "http://PHONE_IP:1122/content"
```

Responses include `ok`, `elapsed_ms`, `count`/`length`, `data`, and a redacted
`profile` list (HTTP host/path/status/bytes/ms, content page fetch/rule ms).
