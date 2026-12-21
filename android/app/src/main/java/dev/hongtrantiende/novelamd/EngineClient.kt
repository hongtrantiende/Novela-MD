package dev.hongtrantiende.novelamd

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import uniffi.novela_android.bookInfo
import uniffi.novela_android.content
import uniffi.novela_android.explore
import uniffi.novela_android.exploreTabs
import uniffi.novela_android.nativeInfo
import uniffi.novela_android.search
import uniffi.novela_android.toc

object EngineClient {
    // Lazy + crash-safe: never load native code during class init or
    // composition. A load failure must surface as an in-app error,
    // not kill the process on launch.
    @Volatile private var loaded = false
    @Volatile private var loadError: String? = null

    @Synchronized
    fun ensureLoaded() {
        if (loaded) return
        loadError?.let { throw IllegalStateException(it) }
        try {
            System.loadLibrary("novela_android")
            loaded = true
        } catch (t: Throwable) {
            val msg = "Không nạp được thư viện native novela_android: " +
                (t.message ?: t.javaClass.simpleName)
            loadError = msg
            throw IllegalStateException(msg, t)
        }
    }

    fun info(): String = try {
        ensureLoaded()
        nativeInfo()
    } catch (t: Throwable) {
        "Native engine lỗi: ${t.message ?: t.javaClass.simpleName}"
    }

    fun sources(context: Context): JSONArray {
        val text = context.assets.open("sangtacviet-sources.json").bufferedReader().use { it.readText() }
        return JSONArray(text)
    }

    fun sourceJson(context: Context, code: String): String {
        val arr = sources(context)
        for (i in 0 until arr.length()) {
            val s = arr.getJSONObject(i)
            val name = s.optString("bookSourceName")
            if ((code == "VN" && name.contains("(VN)")) || (code == "ZH" && name.contains("(ZH)"))) {
                return s.toString()
            }
        }
        error("Không tìm thấy nguồn $code")
    }

    fun search(context: Context, code: String, key: String, keyword: String, page: Int = 1): JSONObject {
        ensureLoaded()
        return JSONObject(search(sourceJson(context, code), key, keyword, page.toUInt()))
    }

    fun exploreTabs(context: Context, code: String, key: String): JSONObject {
        ensureLoaded()
        return JSONObject(exploreTabs(sourceJson(context, code), key))
    }

    fun explore(context: Context, code: String, key: String, tabUrl: String, page: Int = 1): JSONObject {
        ensureLoaded()
        return JSONObject(explore(sourceJson(context, code), key, tabUrl, page.toUInt()))
    }

    fun bookInfo(context: Context, code: String, key: String, book: JSONObject): JSONObject {
        ensureLoaded()
        return JSONObject(bookInfo(sourceJson(context, code), key, book.toString()))
    }

    fun toc(context: Context, code: String, key: String, book: JSONObject): JSONObject {
        ensureLoaded()
        return JSONObject(toc(sourceJson(context, code), key, book.toString()))
    }

    fun content(
        context: Context,
        code: String,
        key: String,
        book: JSONObject,
        chapter: JSONObject,
        nextChapterUrl: String = ""
    ): JSONObject {
        ensureLoaded()
        return JSONObject(
            content(sourceJson(context, code), key, book.toString(), chapter.toString(), nextChapterUrl)
        )
    }
}
