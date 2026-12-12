package com.kodosi.mobile.canvas

import androidx.compose.ui.unit.IntSize
import java.nio.ByteBuffer
import java.util.Base64
import org.junit.Assert.assertEquals
import org.junit.Test

class VideoCodecTest {
    @Test
    fun anHevcKeyframeGivesTheSizeOfItsPicturesAfterTheCrop() {
        assertEquals(IntSize(64, 64), VideoCodec.HEVC.pictureSize(ByteBuffer.wrap(HEVC_KEYFRAME)))
        assertEquals(null, VideoCodec.H264.pictureSize(ByteBuffer.wrap(HEVC_KEYFRAME)))
    }

    @Test
    fun aKeyframeNeedsItsOwnParameterSetsAndPicture() {
        val frame = Base64.getDecoder().decode(
            "AAAAASdCwAyJigiGG8I83AgICB4QCEIwAAAAASjOPIAAAAABJbgAQACX///giigAfHAAEAuOAATn1/ffffffffPBm44Y++aDJf11" +
                "11111110wZ11BlXXXXXXXXXTBnXUGVdddddddddMGddQZV111111110wZ11BlXXXXXXXXXTBnXg="
        )
        val order = listOf(VideoCodec.H264 to frame, VideoCodec.HEVC to HEVC_KEYFRAME)
        for ((codec, bytes) in order) {
            val units = (0..bytes.size - 4).filter {
                bytes[it] == 0.toByte() && bytes[it + 1] == 0.toByte() &&
                    bytes[it + 2] == 0.toByte() && bytes[it + 3] == 1.toByte()
            }
            val size = if (codec == VideoCodec.H264) IntSize(160, 96) else IntSize(64, 64)
            assertEquals(size, codec.pictureSize(ByteBuffer.wrap(bytes)))
            for ((index, start) in units.withIndex()) {
                val end = units.getOrNull(index + 1) ?: bytes.size
                val partial = bytes.copyOfRange(0, start) + bytes.copyOfRange(end, bytes.size)
                assertEquals("$codec missing unit $index", null, codec.pictureSize(ByteBuffer.wrap(partial)))
            }
            val direct = ByteBuffer.allocateDirect(bytes.size + 7)
            direct.position(7)
            direct.put(bytes)
            direct.position(7)
            assertEquals(size, codec.pictureSize(direct))
            assertEquals(7, direct.position())
        }
    }

    private companion object {
        val HEVC_KEYFRAME = listOf(
            0x00, 0x00, 0x00, 0x01, 0x40, 0x01, 0x0C, 0x03, 0xFF, 0xFF, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0xB0, 0x00,
            0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3C, 0x00, 0x00, 0x04, 0x30, 0x24, 0x00, 0x00, 0x00, 0x01, 0x42, 0x01,
            0x03, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0xB0, 0x00, 0x00, 0x03, 0x00, 0x00, 0x03, 0x00, 0x3C, 0x00, 0x00,
            0xA0, 0x14, 0x20, 0x41, 0xC1, 0x8F, 0x88, 0x04, 0x3B, 0x91, 0x48, 0x20, 0xB9, 0xF8, 0x4F, 0x42, 0xFA, 0x86,
            0xF5, 0x43, 0xFA, 0xA8, 0x23, 0xD5, 0x50, 0x4F, 0xAA, 0xA8, 0x2B, 0xD5, 0x55, 0x05, 0xFA, 0xAA, 0xA8, 0x33,
            0xD5, 0x55, 0x50, 0x6F, 0xAA, 0xAA, 0xA8, 0x3B, 0xD5, 0x55, 0x55, 0x07, 0xFA, 0xAA, 0xAA, 0xA8, 0x10, 0xF5,
            0x55, 0x55, 0x54, 0xA6, 0xA0, 0x20, 0x20, 0x20, 0x7F, 0x08, 0x04, 0x10, 0x00, 0x00, 0x00, 0x01, 0x44, 0x01,
            0xC0, 0x72, 0xF0, 0x5B, 0x24, 0x00, 0x00, 0x00, 0x01, 0x28, 0x01, 0xAF, 0x0A, 0xDA, 0x34, 0x70, 0x41
        ).map { it.toByte() }.toByteArray()
    }
}
