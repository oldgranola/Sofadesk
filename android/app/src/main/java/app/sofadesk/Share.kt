package app.sofadesk

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.OpenableColumns
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import app.sofadesk.core.Device
import app.sofadesk.core.SendProgress
import app.sofadesk.core.SendResult
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What another app shared with SofaDesk. */
sealed interface Shared {
    /** A web link: opens in the PC's browser. */
    data class Link(val url: String) : Shared

    /** Other text: saved on the PC as a .txt file. */
    data class Text(val text: String) : Shared

    /** Files (photos, documents): saved on the PC. */
    data class Files(val uris: List<Uri>) : Shared
}

/** Opened from Android's Share menu. Sends what was shared to a paired PC. */
class ShareActivity : ComponentActivity() {
    private val model: ShareViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        if (savedInstanceState == null) model.start(readShared(intent))
        setContent {
            val colors = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()
            MaterialTheme(colorScheme = colors) {
                Surface(Modifier.fillMaxSize().safeDrawingPadding()) {
                    ShareScreen(model, onDone = { finish() })
                }
            }
        }
    }
}

private fun readShared(intent: Intent?): Shared? {
    intent ?: return null
    val uris: List<Uri> = when (intent.action) {
        Intent.ACTION_SEND -> listOfNotNull(intent.streamExtra())
        Intent.ACTION_SEND_MULTIPLE -> intent.streamListExtra()
        else -> return null
    }
    if (uris.isNotEmpty()) return Shared.Files(uris)
    val text = intent.getStringExtra(Intent.EXTRA_TEXT)?.trim().orEmpty()
    if (text.isEmpty()) return null
    // Apps often share "Page title https://...": send just the link.
    val link = Regex("""https?://\S+""").find(text)?.value
    return if (link != null && text.length - link.length < 300) Shared.Link(link) else Shared.Text(text)
}

private fun Intent.streamExtra(): Uri? =
    if (Build.VERSION.SDK_INT >= 33) {
        getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
    } else {
        @Suppress("DEPRECATION")
        getParcelableExtra(Intent.EXTRA_STREAM)
    }

private fun Intent.streamListExtra(): List<Uri> =
    if (Build.VERSION.SDK_INT >= 33) {
        getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java).orEmpty()
    } else {
        @Suppress("DEPRECATION")
        getParcelableArrayListExtra<Uri>(Intent.EXTRA_STREAM).orEmpty()
    }

/** One line on the sending screen. */
data class ShareLine(val text: String, val ok: Boolean? = null)

class ShareViewModel(app: Application) : AndroidViewModel(app) {
    private var shared: Shared? = null

    /** Paired PCs to choose from, when there is more than one and none was used last. */
    var choices by mutableStateOf<List<Device>>(emptyList())
        private set
    var target by mutableStateOf("")
        private set
    /** The file being sent and how far along (0 to 1), or null. */
    var current by mutableStateOf<Pair<String, Float>?>(null)
        private set
    val lines = mutableStateListOf<ShareLine>()
    var finished by mutableStateOf(false)
        private set

    fun start(item: Shared?) {
        if (item == null) {
            finish("Nothing to send: the other app shared nothing SofaDesk can use.", false)
            return
        }
        shared = item
        viewModelScope.launch {
            val paired = withContext(Core.thread) {
                runCatching { Core.get(getApplication()).paired() }
            }.getOrElse {
                finish("Could not start: ${it.message}", false)
                return@launch
            }
            val last = Core.lastDevice(getApplication())
            when {
                paired.isEmpty() -> finish("No PC is paired yet. Open SofaDesk and pair your PC first.", false)
                paired.size == 1 -> send(paired.first())
                else -> paired.firstOrNull { it.id == last }?.let { send(it) } ?: run { choices = paired }
            }
        }
    }

    fun send(device: Device) {
        val item = shared ?: return
        choices = emptyList()
        target = device.name
        viewModelScope.launch {
            val app = getApplication<Application>()
            val remote = withContext(Core.thread) {
                runCatching { Core.get(app).connect(device.id) }
            }.getOrElse {
                finish("Could not reach ${device.name}: ${it.message}", false)
                return@launch
            }
            Core.setLastDevice(app, device.id)
            try {
                when (item) {
                    is Shared.Link -> {
                        val result = withContext(Core.thread) { runCatching { remote.openUrl(item.url) } }
                        lines += result.fold(
                            { ShareLine("Opened on ${device.name}: ${item.url}", true) },
                            { ShareLine("Could not open the link: ${it.message}", false) },
                        )
                    }
                    is Shared.Text -> {
                        val stamp = SimpleDateFormat("yyyy-MM-dd HH-mm-ss", Locale.US).format(Date())
                        val file = withContext(Dispatchers.IO) {
                            scratchDir().resolve("Shared text $stamp.txt").apply { writeText(item.text) }
                        }
                        sendFile(remote, file)
                    }
                    is Shared.Files -> for (uri in item.uris) {
                        val file = withContext(Dispatchers.IO) { runCatching { copyToScratch(uri) } }
                            .getOrElse {
                                lines += ShareLine("Could not read a shared file: ${it.message}", false)
                                null
                            }
                        if (file != null) sendFile(remote, file)
                    }
                }
            } finally {
                withContext(Core.thread) { remote.disconnect(); remote.destroy() }
                withContext(Dispatchers.IO) { scratchDir().deleteRecursively() }
            }
            finished = true
        }
    }

    private suspend fun sendFile(remote: app.sofadesk.core.Remote, file: File) {
        val name = file.name
        current = name to 0f
        val progress = object : SendProgress {
            override fun progress(sent: ULong, total: ULong) {
                val fraction = if (total == 0uL) 1f else sent.toFloat() / total.toFloat()
                viewModelScope.launch { current = name to fraction }
            }
        }
        val result = withContext(Core.thread) { runCatching { remote.sendFile(file.absolutePath, progress) } }
        current = null
        lines += result.fold(
            { outcome ->
                when (outcome) {
                    is SendResult.Delivered -> ShareLine("$name arrived on $target.", true)
                    is SendResult.Rejected -> ShareLine("$target declined $name: ${outcome.reason}", false)
                    is SendResult.Damaged -> ShareLine("$name arrived damaged; try again.", false)
                }
            },
            { ShareLine("$name was not sent: ${it.message}", false) },
        )
    }

    private fun scratchDir(): File =
        File(getApplication<Application>().cacheDir, "share").apply { mkdirs() }

    /** Copies shared content to a file named as the other app named it. */
    private fun copyToScratch(uri: Uri): File {
        val resolver = getApplication<Application>().contentResolver
        var name: String? = null
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) name = c.getString(0)
        }
        val safe = (name ?: uri.lastPathSegment ?: "shared file")
            .substringAfterLast('/')
            .ifBlank { "shared file" }
        val dir = File(scratchDir(), System.nanoTime().toString()).apply { mkdirs() }
        val file = File(dir, safe)
        resolver.openInputStream(uri).use { input ->
            requireNotNull(input) { "the other app did not provide the file" }
            file.outputStream().use { input.copyTo(it) }
        }
        return file
    }

    private fun finish(message: String, ok: Boolean) {
        lines += ShareLine(message, ok)
        finished = true
    }
}

@Composable
private fun ShareScreen(model: ShareViewModel, onDone: () -> Unit) {
    Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text("Send to PC", style = MaterialTheme.typography.headlineSmall)
        if (model.choices.isNotEmpty()) {
            Text("Which PC?")
            LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                items(model.choices, key = { it.id }) { device ->
                    Card(Modifier.fillMaxWidth().clickable { model.send(device) }) {
                        Text(device.name, Modifier.padding(16.dp), style = MaterialTheme.typography.titleMedium)
                    }
                }
            }
        } else if (model.target.isNotEmpty() && !model.finished) {
            Text("Sending to ${model.target}...")
        }
        model.current?.let { (name, fraction) ->
            Text(name)
            LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
        }
        model.lines.forEach { line ->
            Text(
                line.text,
                color = if (line.ok == false) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
        }
        if (model.finished) {
            Button(onClick = onDone) { Text("Done") }
        }
    }
}
