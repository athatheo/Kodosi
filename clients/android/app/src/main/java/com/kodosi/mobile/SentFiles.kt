package com.kodosi.mobile

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.UuidV7
import com.kodosi.mobile.runtime.clippedUtf8
import java.io.File
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/**
 * Files on their way to a session's computer, from a paste or a drop into a terminal, a chat message, or the canvas.
 * A file there keeps the name of the file that the runtime reads, so each one goes as a copy in a folder of its own,
 * under the name that the person knows it by.
 */
internal object SentFiles {
    /** The bytes of one file at most. */
    val MOST_BYTES: Long by lazy { NativeRuntime.fileMaxBytes() }

    /** The files of one paste into a terminal. */
    val MOST_PASTED: Int by lazy { NativeRuntime.pasteFiles() }

    /** The bytes of a name that the file systems of Android take. */
    private const val MOST_NAME_BYTES = 255

    private val SHOWN = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)

    /** The folder of the files on their way, which [keep] makes. */
    fun folder(context: Context) = File(context.cacheDir, "sent-files")

    /** Makes [folder], empty at its first use in each run of the app, as no file waits from one run to the next. */
    fun keep(context: Context): File = synchronized(this) {
        val folder = folder(context)
        if (!cleared) {
            folder.deleteRecursively()
            cleared = true
        }
        folder.mkdirs()
        folder
    }

    private var cleared = false

    /**
     * Copies the file at [uri] under its own name into a folder of its own, which [discard] deletes. A file of more
     * than [most] bytes does not go, and [refusal] says why.
     */
    suspend fun copy(
        context: Context,
        uri: Uri,
        most: Long = MOST_BYTES,
        refusal: String = context.getString(R.string.file_too_large, MOST_BYTES shr 20)
    ): File = withContext(Dispatchers.IO) {
        val resolver = context.contentResolver
        val folder = File(keep(context), UuidV7.generate())
        try {
            val (shown, size) = resolver.query(uri, SHOWN, null, null, null)?.use { cursor ->
                if (!cursor.moveToFirst()) return@use null
                fun column(name: String) = cursor.getColumnIndex(name).takeIf { it >= 0 && !cursor.isNull(it) }
                column(OpenableColumns.DISPLAY_NAME)?.let(cursor::getString) to
                    column(OpenableColumns.SIZE)?.let(cursor::getLong)
            } ?: (null to null)
            if (size != null && size > most) throw RuntimeFailure(refusal)
            val file = File(folder, fileName(shown) { resolver.getType(uri) })
            folder.mkdir()
            val input = resolver.openInputStream(uri) ?: throw IOException("$uri has no content")
            input.use { from ->
                file.outputStream().use { to ->
                    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                    var copied = 0L
                    while (true) {
                        ensureActive()
                        val read = from.read(buffer)
                        if (read < 0) break
                        copied += read
                        if (copied > most) throw RuntimeFailure(refusal)
                        to.write(buffer, 0, read)
                    }
                }
            }
            file
        } catch (failure: Exception) {
            folder.deleteRecursively()
            // Any app provides the file, and its failures say nothing to the person.
            if (failure is RuntimeFailure || failure is CancellationException) throw failure
            throw RuntimeFailure(context.getString(R.string.file_unreadable))
        }
    }

    /** Gives [use] a copy of the file at [uri], as [copy] makes it, and deletes the copy once [use] returns. */
    suspend fun <T> withCopy(context: Context, uri: Uri, use: suspend (File) -> T): T {
        val file = copy(context, uri)
        try {
            return use(file)
        } finally {
            discard(file)
        }
    }

    /** Deletes a copy that [copy] made, with its folder. */
    suspend fun discard(file: File) {
        withContext(NonCancellable + Dispatchers.IO) { file.parentFile?.deleteRecursively() }
    }

    /**
     * The name that a file of the [shown] name takes on this device, or one of the [type] of its content when it shows
     * none.
     */
    private fun fileName(shown: String?, type: () -> String?): String {
        val name = shown.orEmpty().replace('/', '_').replace('\u0000', '_').clippedUtf8(MOST_NAME_BYTES)
        if (name.isNotEmpty() && name != "." && name != "..") return name
        return type()?.let(MimeTypeMap.getSingleton()::getExtensionFromMimeType)?.let { "file.$it" } ?: "file"
    }
}
