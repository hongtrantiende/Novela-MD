package dev.hongtrantiende.novelamd

import android.content.Context
import android.os.Build
import java.io.File
import java.io.PrintWriter
import java.io.StringWriter
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Plain-framework crash capture. This file intentionally has no AndroidX,
 * Compose, JNA, or native dependencies so it can run before every risky
 * startup layer and still leave a readable stack trace behind.
 */
object CrashLog {
    const val FILE_NAME = "crash-latest.txt"

    fun install(context: Context) {
        val appContext = context.applicationContext
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            runCatching { write(appContext, thread, error) }
            if (previous != null) {
                previous.uncaughtException(thread, error)
            } else {
                android.os.Process.killProcess(android.os.Process.myPid())
                kotlin.system.exitProcess(10)
            }
        }
    }

    fun file(context: Context): File {
        val external = runCatching { context.getExternalFilesDir(null) }.getOrNull()
        return File(external ?: context.filesDir, FILE_NAME)
    }

    fun read(context: Context): String = runCatching {
        file(context).takeIf { it.isFile }?.readText().orEmpty()
    }.getOrDefault("")

    fun clear(context: Context) {
        runCatching { file(context).delete() }
        runCatching { File(context.filesDir, FILE_NAME).delete() }
    }

    private fun write(context: Context, thread: Thread, error: Throwable) {
        val trace = StringWriter().also { error.printStackTrace(PrintWriter(it)) }.toString()
        val stamp = SimpleDateFormat("yyyy-MM-dd HH:mm:ss Z", Locale.US).format(Date())
        val text = buildString {
            appendLine("Novela-MD crash")
            appendLine("time=$stamp")
            appendLine("thread=${thread.name}")
            appendLine("device=${Build.MANUFACTURER} ${Build.MODEL}")
            appendLine("android=${Build.VERSION.RELEASE} sdk=${Build.VERSION.SDK_INT}")
            appendLine("abi=${Build.SUPPORTED_ABIS.joinToString()}")
            appendLine()
            append(trace)
        }
        // Write both locations: external files is user-visible in a file
        // manager; internal files is the fallback if external storage is
        // unavailable during process death.
        runCatching { file(context).apply { parentFile?.mkdirs() }.writeText(text) }
        runCatching { File(context.filesDir, FILE_NAME).writeText(text) }
    }
}
