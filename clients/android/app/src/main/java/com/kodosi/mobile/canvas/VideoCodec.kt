package com.kodosi.mobile.canvas

import android.media.MediaCodecList
import android.media.MediaFormat
import androidx.compose.ui.unit.IntSize
import com.kodosi.mobile.runtime.fields
import java.nio.ByteBuffer
import kotlinx.serialization.json.JsonObject

internal enum class VideoCodec(val wire: Int, val mime: String) {
    H264(0, MediaFormat.MIMETYPE_VIDEO_AVC),
    HEVC(1, MediaFormat.MIMETYPE_VIDEO_HEVC);

    // Kodosi sends a self-contained keyframe. Stop at its first slice so a
    // large picture does not have to be scanned or copied to read the format.
    fun pictureSize(frame: ByteBuffer): IntSize? {
        val hevc = this == HEVC
        val sps = if (hevc) HEVC_SEQUENCE else H264_SEQUENCE
        val pps = if (hevc) HEVC_PICTURE else H264_PICTURE
        var hasVideoSet = !hevc
        var hasPictureSet = false
        var size: IntSize? = null
        var index = frame.headerFrom(frame.position())
        while (index < frame.limit()) {
            val header = frame[index].toInt()
            val unit = if (hevc) (header shr 1) and 0x3f else header and 0x1f
            val from = index + if (hevc) 2 else 1
            if (from >= frame.limit()) return null
            val slice = if (hevc) unit < 32 else unit == 1 || unit == 5
            if (slice) return size?.takeIf { hasVideoSet && hasPictureSet }
            val next = frame.headerFrom(from)
            if (next == frame.limit()) return null
            var end = next - 3
            while (end > from && frame[end - 1] == 0.toByte()) end--
            if (end <= from) return null
            when (unit) {
                HEVC_VIDEO -> hasVideoSet = true

                pps -> hasPictureSet = true

                sps -> {
                    val bits = Bits(frame, from, end)
                    size = runCatching { if (hevc) bits.hevcSize() else bits.h264Size() }
                        .getOrNull()?.takeIf { it.width > 0 && it.height > 0 } ?: return null
                }
            }
            index = next
        }
        return null
    }

    companion object {
        fun of(wire: Int) = entries.firstOrNull { it.wire == wire }

        val decodable: List<JsonObject> by lazy {
            val decoders = MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.filter { !it.isEncoder }
            entries.mapNotNull { codec ->
                val able = decoders.filter { codec.mime in it.supportedTypes }
                if (able.isEmpty()) {
                    null
                } else {
                    fields(
                        "codec" to codec.name.lowercase(),
                        "hardware" to able.any { it.isHardwareAccelerated },
                        "detail" to true
                    )
                }
            }
        }
    }
}

private const val H264_SEQUENCE = 7
private const val H264_PICTURE = 8
private const val HEVC_VIDEO = 32
private const val HEVC_SEQUENCE = 33
private const val HEVC_PICTURE = 34
private const val GENERAL_PROFILE_TIER_LEVEL = 96
private const val SUB_LAYER_PROFILE = 88
private val profilesWithChromaFormat = setOf(100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135)

private fun ByteBuffer.headerFrom(from: Int): Int {
    var at = from + 2
    while (at < limit()) {
        if (get(at) == 1.toByte() && get(at - 1) == 0.toByte() && get(at - 2) == 0.toByte()) {
            return at + 1
        }
        at++
    }
    return limit()
}

private fun Bits.h264Size(): IntSize {
    val profile = bits(8)
    bits(16)
    ue()
    var chroma = 1
    var separatePlanes = false
    if (profile in profilesWithChromaFormat) {
        chroma = ue()
        if (chroma == 3) separatePlanes = flag()
        ue()
        ue()
        flag()
        if (flag()) repeat(if (chroma == 3) 12 else 8) { if (flag()) skipScalingList(if (it < 6) 16 else 64) }
    }
    ue()
    when (ue()) {
        0 -> ue()

        1 -> {
            flag()
            se()
            se()
            repeat(ue()) { se() }
        }
    }
    ue()
    flag()
    val width = (ue() + 1) * 16
    val mapUnits = ue() + 1
    val framesOnly = flag()
    if (!framesOnly) flag()
    flag()
    val crop = if (flag()) IntArray(4) { ue() } else IntArray(4)
    val subsampled = chroma != 0 && !separatePlanes
    val cropX = if (subsampled && chroma != 3) 2 else 1
    val cropY = (if (framesOnly) 1 else 2) * (if (subsampled && chroma == 1) 2 else 1)
    return IntSize(
        width - cropX * (crop[0] + crop[1]),
        mapUnits * (if (framesOnly) 16 else 32) - cropY * (crop[2] + crop[3])
    )
}

private fun Bits.hevcSize(): IntSize {
    bits(4)
    val subLayers = bits(3)
    flag()
    skip(GENERAL_PROFILE_TIER_LEVEL)
    if (subLayers > 0) {
        // Two presence bits per sublayer, padded to eight pairs.
        val flags = bits(16)
        repeat(subLayers) { index ->
            val pair = flags shr (14 - 2 * index)
            if (pair and 2 != 0) skip(SUB_LAYER_PROFILE)
            if (pair and 1 != 0) skip(8)
        }
    }
    ue()
    val chroma = ue()
    if (chroma == 3) flag()
    val width = ue()
    val height = ue()
    val crop = if (flag()) IntArray(4) { ue() } else IntArray(4)
    val cropX = if (chroma == 1 || chroma == 2) 2 else 1
    val cropY = if (chroma == 1) 2 else 1
    return IntSize(width - cropX * (crop[0] + crop[1]), height - cropY * (crop[2] + crop[3]))
}

private fun Bits.skipScalingList(size: Int) {
    var last = 8
    var next = 8
    repeat(size) {
        if (next != 0) next = (last + se() + 256) % 256
        if (next != 0) last = next
    }
}

private class Bits(private val bytes: ByteBuffer, private var at: Int, private val end: Int) {
    private var zeros = 0
    private var current = 0
    private var left = 0

    private fun nextByte(): Int {
        require(at < end)
        var byte = bytes[at++].toInt() and 0xff
        if (zeros == 2 && byte == 3) {
            // Skip the emulation prevention byte in the encoded parameter set.
            require(at < end)
            byte = bytes[at++].toInt() and 0xff
            zeros = 0
        }
        zeros = if (byte == 0) zeros + 1 else 0
        return byte
    }

    fun bits(count: Int): Int {
        var value = 0
        var remaining = count
        while (remaining > 0) {
            if (left == 0) {
                current = nextByte()
                left = 8
            }
            val take = minOf(remaining, left)
            left -= take
            remaining -= take
            value = (value shl take) or ((current shr left) and ((1 shl take) - 1))
        }
        return value
    }

    fun flag() = bits(1) == 1

    fun ue(): Int {
        var zeros = 0
        while (!flag()) require(++zeros < 31)
        return (1 shl zeros) - 1 + bits(zeros)
    }

    fun se(): Int = ue().let { if (it % 2 == 1) (it + 1) / 2 else -(it / 2) }

    fun skip(count: Int) {
        bits(count)
    }
}
