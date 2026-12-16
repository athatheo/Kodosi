package com.kodosi.mobile.runtime

import android.content.Context
import java.nio.ByteBuffer

/** Called on the runtime's threads, where only [onVideoFrame] may block, and buffers are valid only during the call. */
interface RuntimeCallbacks {
    fun onEvent(json: ByteArray)

    fun onTerminalData(sessionId: String, subscriptionId: String, generation: Long, sequence: Long, bytes: ByteBuffer)

    fun onTerminalControl(sessionId: String, subscriptionId: String, generation: Long, json: ByteArray)

    fun onTerminalConnectResult(sessionId: String, subscriptionId: String, generation: Long, result: Int)

    fun onTerminalCheckpoint(
        sessionId: String,
        subscriptionId: String,
        generation: Long,
        nextSequence: Long,
        rows: Int,
        cols: Int,
        console: Boolean,
        snapshot: ByteBuffer
    ): Int

    fun onVideoFrame(pipe: String, codec: Int, kind: Int, region: FloatArray?, bytes: ByteBuffer): Int

    fun onVideoMessage(pipe: String, json: ByteArray)

    fun onVideoDetail(pipe: String, update: ByteArray)

    fun onVideoSound(pipe: String, stream: Int, pcm: ShortArray)

    fun onVideoStale(pipe: String, stale: Boolean)

    fun onTalkSound(wave: Long, kind: Int, sentence: Long, samples: FloatArray)
}

internal object NativeRuntime {
    init {
        System.loadLibrary("kodosi_android")
    }

    @JvmStatic external fun abiVersion(): Int

    @JvmStatic external fun protocolVersion(): Int

    @JvmStatic external fun setEnvironment(name: String, value: ByteArray): Boolean

    @JvmStatic external fun prepare(context: Context): Int

    @JvmStatic external fun setLanguage(language: String)

    @JvmStatic external fun start(callbacks: RuntimeCallbacks): Long

    @JvmStatic external fun stop(handle: Long)

    @JvmStatic external fun lastStartFailure(): String?

    @JvmStatic external fun failureWords(code: Int): String?

    @JvmStatic external fun sendCommand(handle: Long, json: ByteArray): Int

    @JvmStatic external fun log(level: Int, line: ByteArray): Int

    @JvmStatic external fun linkDecision(link: ByteArray, computer: ByteArray): ByteArray?

    @JvmStatic
    external fun canvasLink(link: ByteArray, home: ByteArray, files: ByteArray, tabs: ByteArray): ByteArray?

    @JvmStatic external fun prose(text: ByteArray, folder: ByteArray, shown: ByteArray): ByteArray?

    @JvmStatic external fun proseWritten(text: ByteArray, folder: ByteArray, shown: ByteArray, drawn: Int): ByteArray?

    @JvmStatic external fun proseInline(text: ByteArray, names: ByteArray): ByteArray?

    @JvmStatic external fun pictureSide(head: ByteArray, width: Int, height: Int, length: Long): Int

    @JvmStatic external fun pictureHeadBytes(): Int

    @JvmStatic external fun pictureQuality(): Int

    @JvmStatic external fun pictureMaxBytes(): Long

    @JvmStatic external fun fileMaxBytes(): Long

    @JvmStatic external fun pasteFiles(): Int

    @JvmStatic external fun messageFiles(): Int

    @JvmStatic external fun messageBytes(): Long

    @JvmStatic
    external fun terminalConnect(handle: Long, sessionId: String, subscriptionId: String, generation: Long): Int

    @JvmStatic
    external fun terminalDisconnect(handle: Long, sessionId: String, subscriptionId: String, generation: Long): Int

    @JvmStatic external fun terminalInput(
        handle: Long,
        sessionId: String,
        incarnationId: String,
        subscriptionId: String,
        generation: Long,
        bytes: ByteArray
    ): Int

    @JvmStatic external fun videoWatch(handle: Long, pipe: String): Int

    @JvmStatic external fun videoRestart(handle: Long, pipe: String): Int

    @JvmStatic external fun videoUnwatch(handle: Long, pipe: String): Int

    @JvmStatic external fun talkHear(handle: Long, samples: FloatArray, count: Int): Int

    @JvmStatic
    external fun talkWords(
        handle: Long,
        done: ByteArray,
        pending: ByteArray,
        from: Double,
        to: Double,
        settled: Boolean
    ): Int

    @JvmStatic external fun talkSounded(handle: Long, sentence: Long, ended: Boolean): Int
}

object Ffi {
    const val ABI_VERSION = 19
    const val PROTOCOL_VERSION = 152
    const val OK = 0
    const val RUNTIME_STOPPED = 5
    const val BUSY = 6
    const val SESSION_NOT_FOUND = 7
    const val STALE_SUBSCRIPTION = 8
    const val CHECKPOINT_REJECTED = 9
    const val LOG_WARNING = 1
    const val LOG_ERROR = 2
    const val VIDEO_TAKEN = 0
    const val VIDEO_FAILED = 1
    const val VIDEO_KEY = 1
    const val TALK_MICROPHONE_RATE = 16_000
    const val TALK_VOICE_RATE = 24_000
    const val TALK_SOUND = 0
    const val TALK_SENTENCE_END = 1
    const val TALK_HUSH = 2
}
