package dev.hongtrantiende.novelamd

import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject

class MainActivity : ComponentActivity() {
    private lateinit var webService: WebService
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        webService = WebService(applicationContext)
        setContent {
            val context = LocalContext.current
            val scheme = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) dynamicLightColorScheme(context) else lightColorScheme()
            MaterialTheme(colorScheme = scheme) { AppScreen(webService) }
        }
    }
    override fun onDestroy() { webService.stop(); super.onDestroy() }
}

private fun JSONArray.objects(): List<JSONObject> = List(length()) { getJSONObject(it) }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AppScreen(webService: WebService) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var source by remember { mutableStateOf("VN") }
    var keyInput by remember { mutableStateOf("") }
    var hasKey by remember { mutableStateOf(false) }
    var keyword by remember { mutableStateOf("tiên hiệp") }
    var status by remember { mutableStateOf("Đang khởi tạo…") }
    LaunchedEffect(Unit) {
        // Native load + Keystore read happen off the composition path;
        // failures are shown in-app instead of crashing on launch.
        val info = withContext(Dispatchers.IO) {
            runCatching { EngineClient.info() }
                .getOrElse { "Native engine lỗi: ${it.message ?: it.javaClass.simpleName}" }
        }
        hasKey = withContext(Dispatchers.IO) {
            runCatching { SecureStore.loadNvs1Key(context).isNotBlank() }.getOrDefault(false)
        }
        status = info
    }
    var profile by remember { mutableStateOf("") }
    var books by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var selectedBook by remember { mutableStateOf<JSONObject?>(null) }
    var chapters by remember { mutableStateOf<List<JSONObject>>(emptyList()) }
    var readerTitle by remember { mutableStateOf("") }
    var readerText by remember { mutableStateOf("") }
    var running by remember { mutableStateOf(false) }
    var webOn by remember { mutableStateOf(false) }
    var webToken by remember { mutableStateOf("") }

    fun key(): String = SecureStore.loadNvs1Key(context)
    fun run(label: String, block: () -> JSONObject, after: (JSONObject) -> Unit) {
        if (key().isBlank()) { status = "Chưa lưu key NVS1"; return }
        scope.launch {
            running = true; status = "Đang $label…"
            val result = runCatching { withContext(Dispatchers.IO) { block() } }
            running = false
            result.onSuccess { json ->
                status = "$label xong: ${json.optLong("elapsed_ms")} ms, count=${json.opt("count")}, length=${json.opt("length")}"
                profile = json.optJSONArray("profile")?.let { arr -> List(arr.length()) { arr.optString(it) }.joinToString("\n") } ?: ""
                after(json)
            }.onFailure { e -> status = "$label lỗi: ${e.message}"; profile = "" }
        }
    }

    Scaffold(topBar = { TopAppBar(title = { Text("Novela-MD · Sáng Tác Việt") }) }) { padding ->
        LazyColumn(
            Modifier.fillMaxSize().padding(padding),
            contentPadding = PaddingValues(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp)
        ) {
            item {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    FilterChip(selected = source == "VN", onClick = { source = "VN" }, label = { Text("VN") })
                    FilterChip(selected = source == "ZH", onClick = { source = "ZH" }, label = { Text("ZH") })
                    if (running) CircularProgressIndicator(Modifier.size(24.dp))
                }
            }
            item {
                OutlinedTextField(
                    value = keyInput, onValueChange = { keyInput = it },
                    label = { Text(if (hasKey) "Key NVS1 đã lưu (nhập để thay)" else "Nhập key NVS1 hex") },
                    visualTransformation = PasswordVisualTransformation(),
                    modifier = Modifier.fillMaxWidth(), singleLine = true
                )
                Spacer(Modifier.height(8.dp))
                Button(onClick = {
                    if (keyInput.trim().length == 64) {
                        runCatching { SecureStore.saveNvs1Key(context, keyInput) }
                            .onSuccess { keyInput = ""; hasKey = true; status = "Đã lưu key bằng Android Keystore" }
                            .onFailure { status = "Lưu key lỗi: ${it.message ?: it.javaClass.simpleName}" }
                    } else status = "Key phải là 64 ký tự hex"
                }, enabled = keyInput.isNotBlank()) { Text("Lưu key") }
            }
            item {
                OutlinedTextField(keyword, { keyword = it }, label = { Text("Từ khoá Search") }, modifier = Modifier.fillMaxWidth(), singleLine = true)
                Spacer(Modifier.height(8.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Button(enabled = !running, onClick = {
                        run("Search $source", { EngineClient.search(context, source, key(), keyword) }) { json ->
                            books = json.optJSONArray("data")?.objects() ?: emptyList(); chapters = emptyList(); readerText = ""
                        }
                    }) { Text("Search") }
                    Button(enabled = !running, onClick = {
                        run("Explore $source", { val tabs = EngineClient.exploreTabs(context, source, key()); val first = tabs.optJSONArray("data")?.optJSONObject(0); EngineClient.explore(context, source, key(), first?.optString("url") ?: "") }) { json ->
                            books = json.optJSONArray("data")?.objects() ?: emptyList(); chapters = emptyList(); readerText = ""
                        }
                    }) { Text("Explore") }
                }
            }
            item {
                Card(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("Web Service :1122", style = MaterialTheme.typography.titleMedium)
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(onClick = {
                                runCatching {
                                    if (webOn) { webService.stop(); webOn = false; webToken = "" }
                                    else { webToken = webService.start(); webOn = true }
                                }.onFailure { status = "Web Service lỗi: ${it.message ?: it.javaClass.simpleName}" }
                            }) { Text(if (webOn) "Tắt" else "Bật") }
                        }
                        if (webOn) {
                            Text("Token: $webToken")
                            Text("Địa chỉ: " + WebService.localAddresses().joinToString { "http://$it:1122" })
                            Text("curl -H \"Authorization: Bearer $webToken\" \"http://<IP>:1122/search?source=$source&keyword=ti%C3%AAn%20hi%E1%BB%87p\"")
                        }
                    }
                }
            }
            item { Text(status, style = MaterialTheme.typography.bodyMedium) }
            if (profile.isNotBlank()) item { Text(profile, style = MaterialTheme.typography.bodySmall) }
            if (books.isNotEmpty()) {
                item { Text("Sách (${books.size})", style = MaterialTheme.typography.titleMedium) }
                items(books) { book ->
                    Card(Modifier.fillMaxWidth().clickable(enabled = !running) {
                        run("Info+Toc $source", {
                            val info = EngineClient.bookInfo(context, source, key(), book)
                            val infoBook = info.getJSONObject("data")
                            val toc = EngineClient.toc(context, source, key(), infoBook)
                            toc.put("book", infoBook); toc
                        }) { json ->
                            selectedBook = json.getJSONObject("book")
                            chapters = json.optJSONArray("data")?.objects() ?: emptyList(); readerText = ""
                        }
                    }) {
                        Column(Modifier.padding(12.dp)) {
                            Text(book.optString("name"), style = MaterialTheme.typography.titleSmall)
                            Text("${book.optString("author")} · ${book.optString("last_chapter")}", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
            selectedBook?.let { book ->
                item {
                    Text(book.optString("name"), style = MaterialTheme.typography.titleLarge)
                    Text(book.optString("intro"), style = MaterialTheme.typography.bodyMedium)
                    Text("Mục lục: ${chapters.size} chương", style = MaterialTheme.typography.titleMedium)
                }
                items(chapters.take(200)) { chapter ->
                    Text(
                        chapter.optString("title"),
                        Modifier.fillMaxWidth().clickable(enabled = !running) {
                            val idx = chapters.indexOf(chapter)
                            val next = chapters.getOrNull(idx + 1)?.optString("url") ?: ""
                            run("Content $source", { EngineClient.content(context, source, key(), book, chapter, next) }) { json ->
                                val data = json.getJSONObject("data")
                                readerTitle = data.optString("title"); readerText = data.optString("content")
                            }
                        }.padding(vertical = 8.dp)
                    )
                }
            }
            if (readerText.isNotBlank()) {
                item { Text(readerTitle, style = MaterialTheme.typography.titleLarge) }
                item { Text(readerText, style = MaterialTheme.typography.bodyLarge) }
            }
        }
    }
}
