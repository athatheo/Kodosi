package com.kodosi.mobile.canvas

import android.graphics.ImageFormat
import android.hardware.HardwareBuffer
import android.media.ImageReader
import android.media.MediaFormat
import android.os.Handler
import android.os.HandlerThread
import androidx.compose.ui.unit.IntSize
import androidx.test.ext.junit.runners.AndroidJUnit4
import java.nio.ByteBuffer
import java.util.Base64
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class VideoDecoderTest {
    private val thread = HandlerThread("Browser pictures").apply { start() }
    private val pictures = LinkedBlockingQueue<IntSize>()
    private val timestamps = LinkedBlockingQueue<Long>()
    private val reader =
        ImageReader.newInstance(320, 240, ImageFormat.PRIVATE, 2, HardwareBuffer.USAGE_GPU_SAMPLED_IMAGE).apply {
            val take = ImageReader.OnImageAvailableListener { ready ->
                ready.acquireNextImage()?.use {
                    pictures.add(IntSize(it.cropRect.width(), it.cropRect.height()))
                    timestamps.add(it.timestamp)
                }
            }
            setOnImageAvailableListener(take, Handler(thread.looper))
        }

    @After
    fun close() {
        reader.close()
        thread.quitSafely()
    }

    @Test
    fun aDecoderThatFailsAtEachTryMakesWayForTheNextOne() {
        val failing = { codec: VideoCodec, size: IntSize ->
            listOf("c2.kodosi.missing.decoder") + deviceDecoders(codec, size)
        }
        VideoDecoder(reader.surface, {}, rendered = {}, refused = {}, lost = {}, decoders = failing).use { decoder ->
            assertEquals(IntSize(160, 96), stream(decoder, SMALLER, IntSize(160, 96)))
        }
    }

    @Test
    fun aDecoderThatFailsWithTheFullSpeedRequestShowsItsPictureWithoutItAndIsNotAskedAgain() {
        val asked = LinkedBlockingQueue<String>()
        val refusedRequest = { decoder: String ->
            asked.add(decoder)
            mapOf(MediaFormat.KEY_WIDTH to 100_000)
        }
        repeat(2) {
            pictures.clear()
            VideoDecoder(
                reader.surface,
                {},
                rendered = {},
                refused = {},
                lost = {},
                decoders = { _, _ -> listOf(SOFTWARE_H264) },
                fullSpeed = refusedRequest
            ).use { decoder ->
                assertEquals(IntSize(160, 96), stream(decoder, SMALLER, IntSize(160, 96)))
            }
        }
        assertEquals(listOf(SOFTWARE_H264), asked.toList())
    }

    @Test
    fun aBrokenReplacementAndDeltasFromAnotherCodecRequestRecovery() {
        VideoDecoder(reader.surface, {}, rendered = {}, refused = {}, lost = {}).use { decoder ->
            val size = IntSize(160, 96)
            assertEquals(size, stream(decoder, SMALLER, size))
            val truncated = frame(SMALLER).apply { limit(24) }
            assertFalse(decoder.frame(truncated, key = true, VideoCodec.H264))
            assertFalse(decoder.frame(frame(HEVC), key = false, VideoCodec.HEVC))
            assertEquals(size, stream(decoder, SMALLER, size))
        }
    }

    @Test
    fun anHevcRecoveryPictureNeedsTheRetainedReferenceAfterAGap() {
        val size = IntSize(160, 96)
        assumeTrue("No HEVC decoder on this device", deviceDecoders(VideoCodec.HEVC, size).isNotEmpty())
        VideoDecoder(reader.surface, {}, rendered = {}, refused = {}, lost = {}).use { decoder ->
            assertFalse(decoder.frame(frame(RECOVERY), key = false, VideoCodec.HEVC))
            assertEquals(size, stream(decoder, HEVC, size, VideoCodec.HEVC))
            assertTrue(decoder.frame(frame(RECOVERY), key = false, VideoCodec.HEVC))
            assertEquals(size, pictures.poll(5, TimeUnit.SECONDS))
        }
    }

    @Test
    fun aDecoderThatFailsAtEachTryWithNoOtherLeftRefusesTheStreamOnce() {
        val refusals = LinkedBlockingQueue<VideoDecoder>()
        VideoDecoder(
            reader.surface,
            {},
            rendered = {},
            refused = refusals::add,
            lost = {},
            decoders = { _, _ -> listOf("c2.kodosi.missing.decoder") }
        ).use { decoder ->
            decoder.frame(frame(SMALLER), key = true, VideoCodec.H264)
            assertEquals(decoder, refusals.poll(5, TimeUnit.SECONDS))
            assertNull(refusals.poll(1, TimeUnit.SECONDS))
        }
    }

    private fun stream(
        decoder: VideoDecoder,
        keyframe: String,
        size: IntSize,
        codec: VideoCodec = VideoCodec.H264
    ): IntSize? {
        val end = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (System.nanoTime() < end) {
            decoder.frame(frame(keyframe), key = true, codec)
            if (pictures.poll(100, TimeUnit.MILLISECONDS) == size) return size
        }
        return null
    }

    private fun frame(base64: String): ByteBuffer {
        val bytes = Base64.getDecoder().decode(base64)
        return ByteBuffer.allocateDirect(bytes.size).apply {
            put(bytes)
            flip()
        }
    }

    private companion object {
        const val SOFTWARE_H264 = "c2.android.avc.decoder"

        const val SMALLER =
            "AAAAASdCwAyJigiGG8I83AgICB4QCEIwAAAAASjOPIAAAAABJbgAQACX///giigAfHAAEAuOAATn1/ffffffffPBm44Y++aDJf11" +
                "11111110wZ11BlXXXXXXXXXTBnXUGVdddddddddMGddQZV111111110wZ11BlXXXXXXXXXTBnXg="

        // VideoToolbox HEVC frames 0 and 2. Frame 1 was lost, so the encoder recovered from reference 0.
        const val HEVC =
            "AAAAAUABDAP//wFgAAADALAAAAMAAAMAPAAABDAkAAAAAUIBAwFgAAADALAAAAMAAAMAPAAAoBQgYWIBDuRSCC5+E9C+ob1Q" +
                "/qoI9VQT6qoK9VVBfqqqDPVVVBvqqqoO9VVVQf6qqqoEPVVVVSmoCAgIH8IBBAAAAAFEAcBy8FskAAAAASgBrxNsuizbwX/o" +
                "eiCmCnWEkLl5f8Ju7EN7sbt82RK5DCLx2IwpLqDnrwgFlA=="

        const val RECOVERY = "AAAAAQIB0AIVWIJtkhbmF35vrQFDgsCx5l6GziCm4EJlMw=="
    }
}
