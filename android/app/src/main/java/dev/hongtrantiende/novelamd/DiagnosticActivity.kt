package dev.hongtrantiende.novelamd

import android.app.Activity
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.view.ViewGroup
import android.widget.Button
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import kotlin.concurrent.thread

/**
 * Launcher for the v3 diagnostic build.
 *
 * This activity deliberately uses only android.app.Activity and platform
 * widgets: no ComponentActivity, Compose, AndroidX Startup, Keystore, JNA,
 * or Rust native library is touched until the user presses a button. If
 * this screen opens, the APK/manifest/dex basics are sound and any later
 * failure is isolated to the layer named by the button that was pressed.
 */
class DiagnosticActivity : Activity() {
    private lateinit var status: TextView

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(48, 48, 48, 48)
        }
        root.addView(TextView(this).apply {
            text = "Novela-MD Test v3"
            textSize = 24f
        })
        root.addView(TextView(this).apply {
            text = "Màn hình chẩn đoán đã mở được.\n" +
                "Android ${Build.VERSION.RELEASE} (SDK ${Build.VERSION.SDK_INT}) · " +
                "${Build.MANUFACTURER} ${Build.MODEL}\n" +
                "ABI: ${Build.SUPPORTED_ABIS.joinToString()}"
            textSize = 16f
            setPadding(0, 24, 0, 24)
        })

        root.addView(Button(this).apply {
            text = "Mở giao diện Compose / Sáng Tác Việt"
            setOnClickListener {
                startActivity(Intent(this@DiagnosticActivity, MainActivity::class.java))
            }
        })
        root.addView(Button(this).apply {
            text = "Kiểm tra thư viện native Rust"
            setOnClickListener { checkNative() }
        })
        root.addView(Button(this).apply {
            text = "Xoá log crash cũ"
            setOnClickListener {
                CrashLog.clear(this@DiagnosticActivity)
                status.text = "Đã xoá log crash cũ."
            }
        })

        status = TextView(this).apply {
            textSize = 14f
            setPadding(0, 32, 0, 0)
            setTextIsSelectable(true)
        }
        root.addView(status)

        setContentView(ScrollView(this).apply {
            addView(root, ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            ))
        })

        val previousCrash = CrashLog.read(this)
        status.text = if (previousCrash.isBlank()) {
            "Chưa có log crash.\nLog sẽ nằm tại:\n${CrashLog.file(this).absolutePath}"
        } else {
            "Log crash lần trước (${CrashLog.file(this).absolutePath}):\n\n$previousCrash"
        }
    }

    private fun checkNative() {
        status.text = "Đang nạp thư viện native Rust…"
        thread(name = "novela-native-check") {
            val result = runCatching { EngineClient.info() }
                .getOrElse { "Native engine lỗi: ${it.message ?: it.javaClass.simpleName}" }
            runOnUiThread { status.text = result }
        }
    }
}
