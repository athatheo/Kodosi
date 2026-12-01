package com.kodosi.mobile.chat

import android.graphics.ImageDecoder
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import com.kodosi.mobile.scale
import java.io.File
import kotlin.math.sqrt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext

/**
 * The chats' pictures that this device shows, decoded from the files that the runtime keeps of them at about the sizes
 * that views show them, as many as fit in [MOST_BYTES]. Names come from the pictures' content, so a decoded picture
 * never goes stale. Views that want the same picture at the same size at once share its decoding.
 */
internal class ChatPictureCache {
    private data class Key(val name: String, val small: Boolean, val side: Int)

    private val images = LinkedHashMap<Key, ImageBitmap>(16, 0.75f, true)
    private val decoding = HashMap<Key, CompletableDeferred<ImageBitmap>>()

    /** The picture [name], or its small copy, at about [side] pixels on its longer side, when it is at hand. */
    fun shown(name: String, small: Boolean, side: Int): ImageBitmap? = images[key(name, small, side)]

    /** The picture [name], or its small copy, decoded from its [file] at about [side] pixels on its longer side. */
    suspend fun image(name: String, small: Boolean, side: Int, file: suspend () -> File): ImageBitmap {
        val key = key(name, small, side)
        images[key]?.let { return it }
        return decoding.shared(key) {
            val source = file()
            withContext(Decoding) { decode(source, key.side) }.also { keep(key, it) }
        }
    }

    fun clear() {
        images.clear()
    }

    private fun keep(key: Key, image: ImageBitmap) {
        images[key] = image
        var bytes = images.values.sumOf { it.bytes }
        val oldest = images.values.iterator()
        while (bytes > MOST_BYTES && images.size > 1) {
            bytes -= oldest.next().bytes
            oldest.remove()
        }
    }

    /** The key of the least side that the cache keeps from [side], up to the longest that it keeps of the picture. */
    private fun key(name: String, small: Boolean, side: Int): Key {
        val most = if (small) SMALL_SIDE else FULL_SIDE
        var kept = LEAST_SIDE
        while (kept < side && kept < most) kept *= 2
        return Key(name, small, kept)
    }
}

private const val LEAST_SIDE = 64

/** The longer side of the small copy that the runtime makes of a picture. */
private const val SMALL_SIDE = 512
private const val FULL_SIDE = 4096
private const val MOST_PIXELS = 6_000_000f
private const val MOST_BYTES = 64L shl 20

private val Decoding = Dispatchers.Default.limitedParallelism(2)

/**
 * The picture in [file] upright, at most [side] pixels on its longer side, [MOST_PIXELS] in all, and its own size.
 */
private fun decode(file: File, side: Int): ImageBitmap =
    ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
        val size = info.size
        val fits = side.toFloat() / maxOf(size.width, size.height)
        val holds = sqrt(MOST_PIXELS / (size.width.toFloat() * size.height))
        decoder.scale(size, minOf(fits, holds))
    }.asImageBitmap()

private val ImageBitmap.bytes: Long get() = width.toLong() * height * 4

/**
 * The result of [work] for [key], which the callers that ask for the same key while it runs share. When the caller
 * that runs it leaves, one of those that still wait runs it again.
 */
internal suspend fun <K, T> MutableMap<K, CompletableDeferred<T>>.shared(key: K, work: suspend () -> T): T {
    while (true) {
        val running = get(key)
        if (running == null) {
            val mine = CompletableDeferred<T>()
            put(key, mine)
            // The waiting callers go on as soon as the work completes, so they must find it gone by then.
            val result = try {
                work()
            } catch (failure: Throwable) {
                remove(key)
                mine.completeExceptionally(failure)
                throw failure
            }
            remove(key)
            mine.complete(result)
            return result
        }
        try {
            return running.await()
        } catch (_: CancellationException) {
            currentCoroutineContext().ensureActive()
        }
    }
}
