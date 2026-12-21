package dev.hongtrantiende.novelamd

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.Inet4Address
import java.net.NetworkInterface
import java.net.ServerSocket
import java.net.Socket
import java.net.URLDecoder
import java.security.SecureRandom
import java.util.Collections
import kotlin.concurrent.thread

class WebService(private val context: Context) {
    @Volatile private var running = false
    private var server: ServerSocket? = null
    var token: String = ""
        private set
    val port = 1122

    fun start(): String {
        if (running) return token
        token = ByteArray(18).also { SecureRandom().nextBytes(it) }
            .joinToString("") { "%02x".format(it) }
        server = ServerSocket(port)
        running = true
        thread(name = "novela-web-service", isDaemon = true) {
            while (running) {
                try {
                    val socket = server?.accept() ?: break
                    thread(isDaemon = true) { handle(socket) }
                } catch (_: Exception) {
                    if (running) Thread.sleep(100)
                }
            }
        }
        return token
    }

    fun stop() {
        running = false
        try { server?.close() } catch (_: Exception) {}
        server = null
        token = ""
    }

    fun isRunning(): Boolean = running

    private fun handle(socket: Socket) {
        socket.use { s ->
            val started = System.nanoTime()
            try {
                val reader = BufferedReader(InputStreamReader(s.getInputStream(), Charsets.UTF_8))
                val requestLine = reader.readLine() ?: return
                val parts = requestLine.split(" ")
                if (parts.size < 2) return respond(s, 400, error("bad request", started))
                val method = parts[0].uppercase()
                val rawPath = parts[1]
                val headers = mutableMapOf<String, String>()
                while (true) {
                    val line = reader.readLine() ?: break
                    if (line.isEmpty()) break
                    val idx = line.indexOf(':')
                    if (idx > 0) headers[line.substring(0, idx).trim().lowercase()] = line.substring(idx + 1).trim()
                }
                val length = headers["content-length"]?.toIntOrNull() ?: 0
                val bodyChars = CharArray(length)
                if (length > 0) reader.read(bodyChars, 0, length)
                val body = String(bodyChars)
                val supplied = headers["authorization"]?.removePrefix("Bearer ")?.trim()
                    ?: headers["x-novela-token"]
                if (supplied != token) {
                    return respond(s, 401, error("missing or invalid token", started))
                }
                val path = rawPath.substringBefore('?')
                val query = parseQuery(rawPath.substringAfter('?', ""))
                val jsonBody = if (body.isBlank()) JSONObject() else JSONObject(body)
                fun param(name: String, default: String = ""): String =
                    jsonBody.optString(name, query[name] ?: default)
                val code = param("source", "VN").uppercase()
                val key = SecureStore.loadNvs1Key(context)
                if (path != "/health" && path != "/getBookSources" && key.isBlank()) {
                    return respond(s, 400, error("NVS1 key has not been saved in the app", started))
                }
                val result: JSONObject = when (path) {
                    "/health" -> JSONObject()
                        .put("ok", true)
                        .put("service", "Novela-MD Web Service")
                        .put("native", EngineClient.info())
                        .put("elapsed_ms", elapsed(started))
                    "/getBookSources" -> {
                        val arr = EngineClient.sources(context)
                        val out = JSONArray()
                        for (i in 0 until arr.length()) {
                            val src = arr.getJSONObject(i)
                            out.put(JSONObject()
                                .put("bookSourceName", src.optString("bookSourceName"))
                                .put("bookSourceUrl", src.optString("bookSourceUrl"))
                                .put("bookSourceType", src.optInt("bookSourceType")))
                        }
                        JSONObject().put("ok", true).put("count", out.length())
                            .put("elapsed_ms", elapsed(started)).put("data", out)
                    }
                    "/search" -> EngineClient.search(context, code, key, param("keyword", "tiên hiệp"), param("page", "1").toIntOrNull() ?: 1)
                    "/exploreTabs" -> EngineClient.exploreTabs(context, code, key)
                    "/explore" -> EngineClient.explore(context, code, key, param("tab_url"), param("page", "1").toIntOrNull() ?: 1)
                    "/bookInfo" -> EngineClient.bookInfo(context, code, key, jsonBody.getJSONObject("book"))
                    "/toc" -> EngineClient.toc(context, code, key, jsonBody.getJSONObject("book"))
                    "/content" -> EngineClient.content(
                        context, code, key,
                        jsonBody.getJSONObject("book"),
                        jsonBody.getJSONObject("chapter"),
                        jsonBody.optString("next_chapter_url", "")
                    )
                    else -> return respond(s, 404, error("unknown endpoint $method $path", started))
                }
                result.put("source", code)
                respond(s, 200, result)
            } catch (e: Throwable) {
                respond(s, 500, error(e.message ?: e.javaClass.simpleName, started))
            }
        }
    }

    private fun elapsed(started: Long): Long = (System.nanoTime() - started) / 1_000_000

    private fun error(message: String, started: Long): JSONObject = JSONObject()
        .put("ok", false)
        .put("elapsed_ms", elapsed(started))
        .put("error", message)

    private fun parseQuery(query: String): Map<String, String> {
        if (query.isBlank()) return emptyMap()
        return query.split('&').mapNotNull {
            val p = it.split('=', limit = 2)
            if (p.isEmpty()) null else URLDecoder.decode(p[0], "UTF-8") to URLDecoder.decode(p.getOrElse(1) { "" }, "UTF-8")
        }.toMap()
    }

    private fun respond(socket: Socket, status: Int, json: JSONObject) {
        val body = json.toString().toByteArray(Charsets.UTF_8)
        val reason = when (status) { 200 -> "OK"; 400 -> "Bad Request"; 401 -> "Unauthorized"; 404 -> "Not Found"; else -> "Internal Server Error" }
        val head = "HTTP/1.1 $status $reason\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: ${body.size}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        socket.getOutputStream().apply { write(head.toByteArray()); write(body); flush() }
    }

    companion object {
        fun localAddresses(): List<String> {
            val out = mutableListOf<String>()
            try {
                for (iface in Collections.list(NetworkInterface.getNetworkInterfaces())) {
                    if (!iface.isUp || iface.isLoopback) continue
                    for (addr in Collections.list(iface.inetAddresses)) {
                        if (addr is Inet4Address && !addr.isLoopbackAddress) out += addr.hostAddress ?: continue
                    }
                }
            } catch (_: Exception) {}
            return out.distinct()
        }
    }
}
