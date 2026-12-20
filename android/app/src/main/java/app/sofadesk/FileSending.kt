package app.sofadesk

import android.content.ContentValues
import android.content.Context
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import app.sofadesk.core.Remote
import app.sofadesk.core.SendProgress
import app.sofadesk.core.SendResult
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.withContext

/** One line of results on a sending screen; `ok` is null for plain notes. */
data class ShareLine(val text: String, val ok: Boolean? = null)

/**
 * Sending files to the PC, shared by the Send tab and the Share menu.
 *
 * Android gives apps a stream for each chosen file, not a path, so each one
 * is copied to the app's cache under its own name first, sent, and deleted.
 */
object FileSending {
    private fun scratchDir(context: Context): File =
        File(context.cacheDir, "share").apply { mkdirs() }

    /** Deletes the copies made for sending. */
    fun cleanUp(context: Context) {
        scratchDir(context).deleteRecursively()
    }

    /** Copies chosen or shared content to a file named as the other app named it. Blocking. */
    fun copyToScratch(context: Context, uri: Uri): File {
        val resolver = context.contentResolver
        var name: String? = null
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) name = c.getString(0)
        }
        val safe = (name ?: uri.lastPathSegment ?: "shared file")
            .substringAfterLast('/')
            .ifBlank { "shared file" }
        val dir = File(scratchDir(context), System.nanoTime().toString()).apply { mkdirs() }
        val file = File(dir, safe)
        resolver.openInputStream(uri).use { input ->
            requireNotNull(input) { "the file could not be opened" }
            file.outputStream().use { input.copyTo(it) }
        }
        return file
    }

    /** Where files from the PC are received before being moved to Downloads. */
    fun incomingDir(context: Context): File =
        File(context.cacheDir, "incoming").apply { mkdirs() }

    /**
     * Moves a received file into the phone's Downloads/SofaDesk folder, where
     * the Files app and other apps can see it. Blocking. Returns where it went.
     */
    fun moveToDownloads(context: Context, file: File): String {
        try {
            if (Build.VERSION.SDK_INT >= 29) {
                val resolver = context.contentResolver
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, file.name)
                    put(MediaStore.Downloads.RELATIVE_PATH, Environment.DIRECTORY_DOWNLOADS + "/SofaDesk")
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val uri = requireNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)) {
                    "could not create the file in Downloads"
                }
                requireNotNull(resolver.openOutputStream(uri)) { "could not write to Downloads" }.use { out ->
                    file.inputStream().use { it.copyTo(out) }
                }
                values.clear()
                values.put(MediaStore.Downloads.IS_PENDING, 0)
                resolver.update(uri, values, null, null)
                return "Downloads/SofaDesk"
            }
            // Older Android: the app's own Downloads folder (no permission needed).
            val dir = File(context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), "SofaDesk").apply { mkdirs() }
            var target = File(dir, file.name)
            var n = 1
            while (target.exists()) {
                target = File(dir, "${file.nameWithoutExtension} (${n++})" +
                    if (file.extension.isEmpty()) "" else ".${file.extension}")
            }
            file.copyTo(target)
            return dir.path
        } finally {
            file.delete()
        }
    }

    /** Writes text to `Shared text <date and time>.txt`. Blocking. */
    fun textToScratch(context: Context, text: String): File {
        val stamp = SimpleDateFormat("yyyy-MM-dd HH-mm-ss", Locale.US).format(Date())
        return File(scratchDir(context), "Shared text $stamp.txt").apply { writeText(text) }
    }

    /**
     * The name and size (in bytes, null if unknown) of chosen content,
     * without copying it. Blocking.
     */
    fun describe(context: Context, uri: Uri): Pair<String, Long?> {
        var name: String? = null
        var size: Long? = null
        runCatching {
            context.contentResolver.query(
                uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null,
            )?.use { c ->
                if (c.moveToFirst()) {
                    name = c.getString(0)
                    if (!c.isNull(1)) size = c.getLong(1)
                }
            }
        }
        val shown = (name ?: uri.lastPathSegment ?: "file").substringAfterLast('/').ifBlank { "file" }
        return shown to size
    }

    /** The fraction (0 to 1) that `sent` is of `total`. */
    fun fraction(sent: Long, total: Long): Float =
        if (total <= 0L) 1f else (sent.toFloat() / total.toFloat()).coerceIn(0f, 1f)

    /**
     * Sends one file on the Rust thread. [onProgress] gets the bytes sent and
     * the file's size, from a background thread. Once every byte is out, the
     * PC still has to check the file before this returns.
     */
    suspend fun send(remote: Remote, file: File, pcName: String, onProgress: (Long, Long) -> Unit): ShareLine {
        val name = file.name
        val progress = object : SendProgress {
            override fun progress(sent: ULong, total: ULong) {
                onProgress(sent.toLong(), total.toLong())
            }
        }
        val result = withContext(Core.thread) { runCatching { remote.sendFile(file.absolutePath, progress) } }
        return result.fold(
            { outcome ->
                when (outcome) {
                    is SendResult.Delivered -> ShareLine("$name arrived on $pcName.", true)
                    is SendResult.Rejected -> ShareLine("$pcName declined $name: ${outcome.reason}", false)
                    is SendResult.Damaged -> ShareLine("$name arrived damaged; try again.", false)
                }
            },
            { ShareLine("$name was not sent: ${it.message}", false) },
        )
    }
}
