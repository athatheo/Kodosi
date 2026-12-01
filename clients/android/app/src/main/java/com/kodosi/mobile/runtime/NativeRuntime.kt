package com.kodosi.mobile.runtime

import android.content.Context
import java.nio.ByteBuffer

/** The runtime calls these on its own threads. Each call must return quickly, except [onVideoFrame]. */
interface RuntimeCallbacks {
    fun onEvent(json: ByteArray)

    /** The bytes are valid only during the call. */
    fun onTerminalData(sessionId: String, subscriptionId: String, generation: Long, sequence: Long, bytes: ByteBuffer)

    fun onTerminalControl(sessionId: String, subscriptionId: String, generation: Long, json: ByteArray)

    fun onTerminalConnectResult(sessionId: String, subscriptionId: String, generation: Long, result: Int)

    /** The snapshot is valid only during the call. */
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

    /**
     * On the pipe's own thread, in pipe order with its messages; it may wait about a second for a slow decoder, never
     * for the main thread. [region] is null when the frame shows the whole source, and the bytes are valid only during
     * the call. Returns [Ffi.VIDEO_TAKEN], also when the pipe has no decoder now, or [Ffi.VIDEO_FAILED] when the decoder
     * cannot go on.
     */
    fun onVideoFrame(pipe: String, codec: Int, kind: Int, region: FloatArray?, bytes: ByteBuffer): Int

    fun onVideoMessage(pipe: String, json: ByteArray)

    /** True when the pipe's picture is not the stream's newest any more, false when it is again. */
    fun onVideoStale(pipe: String, stale: Boolean)
}

internal object NativeRuntime {
    init {
        System.loadLibrary("kodosi_android")
    }

    @JvmStatic external fun abiVersion(): Int

    @JvmStatic external fun protocolVersion(): Int

    @JvmStatic external fun setEnvironment(name: String, value: ByteArray): Boolean

    // Passes the Android context so the runtime can verify TLS certificates.
    @JvmStatic external fun prepare(context: Context): Int

    @JvmStatic external fun setLanguage(language: String)

    @JvmStatic external fun start(callbacks: RuntimeCallbacks): Long

    @JvmStatic external fun stop(handle: Long)

    @JvmStatic external fun lastStartFailure(): String?

    @JvmStatic external fun sendCommand(handle: Long, json: ByteArray): Int

    @JvmStatic external fun log(level: Int, line: ByteArray): Int

    /** The runtime's decision on a link, as JSON. [computer] is empty for a link of this device. */
    @JvmStatic external fun linkDecision(link: ByteArray, computer: ByteArray): ByteArray?

    /**
     * The key of the item of a session's canvas that a link in its chat opens, empty when the canvas shows nothing of
     * the link. [link] is the link as the words wrote it, [home] the home folder that the canvas names, and [files] and
     * [tabs] hold the keys of the canvas's files and the addresses of its browser's tabs, one in each line.
     */
    @JvmStatic
    external fun canvasLink(link: ByteArray, home: ByteArray, files: ByteArray, tabs: ByteArray): ByteArray?

    /**
     * The blocks of an agent's words, as JSON. [folder] is empty when the session's folder is not known, and
     * [shown] holds the paths of the files that the session's canvas shows, one in each line.
     */
    @JvmStatic external fun prose(text: ByteArray, folder: ByteArray, shown: ByteArray): ByteArray?

    /**
     * The runs of a person's words, as JSON: Markdown within lines only. [names] is a JSON array of the names that the
     * person can mention with `@`, and a run that mentions one holds its place in the array.
     */
    @JvmStatic external fun proseInline(text: ByteArray, names: ByteArray): ByteArray?

    /**
     * How a picture goes to an agent with a chat message, by the rule of every app: 0 when it goes as it is, else
     * the longest side in pixels at which the app encodes it again. [head] holds its first bytes, up to
     * [pictureHeadBytes], [width] and [height] its pixels and [length] its bytes, or -1 when unknown.
     */
    @JvmStatic external fun pictureSide(head: ByteArray, width: Int, height: Int, length: Long): Int

    @JvmStatic external fun pictureHeadBytes(): Int

    /** The quality, out of 100, of a picture that [pictureSide] has the app encode as a JPEG. */
    @JvmStatic external fun pictureQuality(): Int

    /** The bytes that a picture that [pictureSide] has the app encode holds at most. */
    @JvmStatic external fun pictureMaxBytes(): Long

    /** The bytes of a file that a person sends to a session at most. */
    @JvmStatic external fun fileMaxBytes(): Long

    /** The files of one paste into a terminal. */
    @JvmStatic external fun pasteFiles(): Int

    /** The files of one chat message, pictures among them, and their bytes together. */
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

    // Returns once no video callback of the pipe runs and none will come.
    @JvmStatic external fun videoUnwatch(handle: Long, pipe: String): Int
}

object Ffi {
    const val ABI_VERSION = 14
    const val PROTOCOL_VERSION = 130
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
}
