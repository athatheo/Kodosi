package com.kodosi.mobile

import android.content.ContentResolver
import android.content.Context
import android.content.res.AssetFileDescriptor
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.util.Size
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.runtime.UuidV7
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import kotlin.math.roundToInt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

internal object AgentPictures {
    private val HEAD: Int by lazy { NativeRuntime.pictureHeadBytes() }
    private val MOST_PICTURE_BYTES: Long by lazy { NativeRuntime.pictureMaxBytes() }

    fun file(context: Context): File = File(SentFiles.folder(context), "picture-${UuidV7.generate()}")

    suspend fun decodes(file: File): Boolean = withContext(Dispatchers.IO) {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.path, bounds)
        bounds.outWidth > 0 && bounds.outHeight > 0
    }

    suspend fun decodes(context: Context, uri: Uri): Boolean = withContext(Dispatchers.IO) {
        val resolver = context.contentResolver
        try {
            resolver.getType(uri)?.startsWith("image/") == true && bounds(resolver, uri) != null
        } catch (_: Exception) {
            false
        }
    }

    suspend fun ready(context: Context, uri: Uri, file: File) {
        withContext(Dispatchers.IO) {
            SentFiles.keep(context)
            val resolver = context.contentResolver
            try {
                val head = resolver.openInputStream(uri)?.use { it.readNBytes(HEAD) } ?: unreadable(context)
                val length = try {
                    resolver.openAssetFileDescriptor(uri, "r")?.use { it.length }
                } catch (_: IOException) {
                    null
                } ?: AssetFileDescriptor.UNKNOWN_LENGTH
                val bounds = bounds(resolver, uri) ?: unreadable(context)
                val longest = NativeRuntime.pictureSide(head, bounds.width, bounds.height, length)
                if (longest == 0) {
                    resolver.openInputStream(uri)?.use { input -> file.outputStream().use { input.copyTo(it) } }
                        ?: unreadable(context)
                } else {
                    encode(ImageDecoder.createSource(resolver, uri), longest, file)
                }
            } catch (_: IOException) {
                unreadable(context)
            } catch (_: SecurityException) {
                unreadable(context)
            }
        }
    }

    private fun encode(source: ImageDecoder.Source, longest: Int, file: File) {
        var bitmap = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
            decoder.scale(info.size, longest.toFloat() / maxOf(info.size.width, info.size.height))
        }
        var png = bitmap.hasAlpha()
        try {
            while (true) {
                val encoded = ByteArrayOutputStream()
                if (png) {
                    bitmap.compress(Bitmap.CompressFormat.PNG, 100, encoded)
                } else {
                    bitmap.compress(Bitmap.CompressFormat.JPEG, NativeRuntime.pictureQuality(), encoded)
                }
                if (encoded.size() <= MOST_PICTURE_BYTES || minOf(bitmap.width, bitmap.height) < 4) {
                    file.outputStream().use(encoded::writeTo)
                    return
                }
                if (png && bitmap.covers()) {
                    png = false
                } else {
                    val smaller = Bitmap.createScaledBitmap(bitmap, bitmap.width * 3 / 4, bitmap.height * 3 / 4, true)
                    bitmap.recycle()
                    bitmap = smaller
                }
            }
        } finally {
            bitmap.recycle()
        }
    }

    private fun Bitmap.covers(): Boolean {
        val row = IntArray(width)
        return (0 until height).all { y ->
            getPixels(row, 0, width, 0, y, width, 1)
            row.all { pixel -> pixel ushr 24 == 0xFF }
        }
    }

    private fun bounds(resolver: ContentResolver, uri: Uri): Size? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        return if (bounds.outWidth > 0 && bounds.outHeight > 0) Size(bounds.outWidth, bounds.outHeight) else null
    }

    fun unreadable(context: Context): Nothing = throw RuntimeFailure(context.getString(R.string.picture_unreadable))
}

internal fun ImageDecoder.scale(size: Size, scale: Float) {
    if (scale >= 1f) return
    setTargetSize(
        (size.width * scale).roundToInt().coerceAtLeast(1),
        (size.height * scale).roundToInt().coerceAtLeast(1)
    )
}
