package com.kodosi.mobile

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Process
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
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

internal object SentFiles {
    val MOST_BYTES: Long by lazy { NativeRuntime.fileMaxBytes() }

    val MOST_PASTED: Int by lazy { NativeRuntime.pasteFiles() }

    private const val MOST_NAME_BYTES = 255

    private val SHOWN = arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)

    fun hasReadGrant(context: Context, uri: Uri): Boolean {
        val authority = uri.authority
        if (uri.scheme != ContentResolver.SCHEME_CONTENT || authority.isNullOrEmpty()) return false
        if (uri.encodedAuthority != authority || '@' in authority ||
            authority == "${context.packageName}.files"
        ) {
            return false
        }
        val provider = context.packageManager.resolveContentProvider(authority, 0)
        if (provider?.applicationInfo?.uid == Process.myUid()) return false
        val read = Intent.FLAG_GRANT_READ_URI_PERMISSION
        return context.checkUriPermission(uri, Process.myPid(), Process.myUid(), read) ==
            PackageManager.PERMISSION_GRANTED
    }

    fun folder(context: Context) = File(context.cacheDir, "sent-files")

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

    suspend fun copy(
        context: Context,
        uri: Uri,
        most: Long = MOST_BYTES,
        refusal: String = context.getString(R.string.file_too_large, MOST_BYTES shr 20)
    ): File {
        val folder = File(folder(context), UuidV7.generate())
        try {
            return withContext(Dispatchers.IO) {
                keep(context)
                copyInto(context, uri, folder, most, refusal)
            }
        } catch (failure: Exception) {
            withContext(NonCancellable + Dispatchers.IO) { folder.deleteRecursively() }
            if (failure is RuntimeFailure || failure is CancellationException) throw failure
            throw RuntimeFailure(context.getString(R.string.file_unreadable))
        }
    }

    private suspend fun copyInto(context: Context, uri: Uri, folder: File, most: Long, refusal: String): File {
        val resolver = context.contentResolver
        val metadata = try {
            resolver.query(uri, SHOWN, null, null, null)?.use { cursor ->
                if (!cursor.moveToFirst()) return@use null
                fun column(name: String) = cursor.getColumnIndex(name).takeIf { it >= 0 && !cursor.isNull(it) }
                column(OpenableColumns.DISPLAY_NAME)?.let(cursor::getString) to
                    column(OpenableColumns.SIZE)?.let(cursor::getLong)
            }
        } catch (_: UnsupportedOperationException) {
            null
        } catch (_: IllegalArgumentException) {
            null
        }
        val (shown, size) = metadata ?: (null to null)
        if (size != null && size > most) throw RuntimeFailure(refusal)
        val file = File(folder, fileName(shown) { resolver.getType(uri) })
        folder.mkdir()
        val input = resolver.openInputStream(uri) ?: throw IOException("$uri has no content")
        input.use { from ->
            file.outputStream().use { to ->
                val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                var copied = 0L
                while (true) {
                    currentCoroutineContext().ensureActive()
                    val read = from.read(buffer)
                    if (read < 0) break
                    copied += read
                    if (copied > most) throw RuntimeFailure(refusal)
                    to.write(buffer, 0, read)
                }
            }
        }
        return file
    }

    suspend fun <T> withCopy(context: Context, uri: Uri, use: suspend (File) -> T): T {
        val file = copy(context, uri)
        try {
            return use(file)
        } finally {
            discard(file)
        }
    }

    suspend fun discard(file: File) {
        withContext(NonCancellable + Dispatchers.IO) { file.parentFile?.deleteRecursively() }
    }

    private fun fileName(shown: String?, type: () -> String?): String {
        val name = shown.orEmpty().replace('/', '_').replace('\u0000', '_').clippedUtf8(MOST_NAME_BYTES)
        if (name.isNotEmpty() && name != "." && name != "..") return name
        return type()?.let(MimeTypeMap.getSingleton()::getExtensionFromMimeType)?.let { "file.$it" } ?: "file"
    }
}
