package com.kodosi.mobile.canvas

import android.os.PowerManager
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.VideoRuntime
import com.kodosi.mobile.runtime.VideoSink
import com.kodosi.mobile.sessions.RuntimeSession
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executor
import java.util.concurrent.Executors
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeMark
import kotlin.time.TimeSource
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal const val WINDOW_PIPE = "desktop-window"

class VideoPipes(
    private val commands: CommandSink,
    thread: Executor = Executors.newSingleThreadExecutor { Thread(it, "Kodosi video") },
    private val wifi: StreamingWifi? = null,
    power: PowerManager? = null,
    internal val time: TimeSource = TimeSource.Monotonic
) : Executor by thread,
    VideoSink {
    val dispatcher: CoroutineDispatcher = thread.asCoroutineDispatcher()

    @Volatile
    var runtime: VideoRuntime? = null

    @Volatile
    var paced = false

    private val work = CoroutineScope(SupervisorJob() + dispatcher)
    private val links = mutableListOf<DocumentLink>()
    private val feeds = mutableListOf<VideoFeed>()
    private val watched = ConcurrentHashMap<String, VideoFeed>()

    private val kept = mutableMapOf<Pair<String, String>, VideoFeed>()
    private val showing = mutableSetOf<VideoFeed>()
    private val chosen = mutableMapOf<String, String>()
    private lateinit var lastWake: TimeMark
    private var awake: Job? = null
    private var hot = false

    @Volatile
    internal var heat = PowerManager.THERMAL_STATUS_NONE
        private set

    init {
        power?.addThermalStatusListener { status -> execute { heated(status) } }
    }

    override fun frame(pipe: String, codec: Int, key: Boolean, region: FloatArray?, bytes: ByteBuffer): Boolean {
        val feed = watched[pipe] ?: return true
        val type = VideoCodec.of(codec) ?: return false
        return feed.frame(pipe, type, key, region?.let { FrameRegion(it[0], it[1], it[2], it[3]) }, bytes)
    }

    override fun message(pipe: String, json: ByteArray) {
        watched[pipe]?.message(pipe, json)
    }

    override fun detail(pipe: String, update: ByteArray) {
        watched[pipe]?.detail(pipe, update)
    }

    override fun sound(pipe: String, stream: Int, pcm: ShortArray) {
        (watched[pipe] as? BrowserFeed)?.sound?.value?.receive(stream, pcm)
    }

    override fun stale(pipe: String, stale: Boolean) {
        watched[pipe]?.stale(pipe, stale)
    }

    internal fun shows(feed: VideoFeed, on: Boolean) {
        if (on) showing.add(feed) else showing.remove(feed)
        if (showing.isEmpty()) rest()
    }

    internal fun wake(feed: VideoFeed) {
        if (feed !in showing) return
        lastWake = time.markNow()
        if (awake != null) return
        wifi?.keep(true)
        awake = work.launch {
            while (lastWake.elapsedNow() < QUIET) delay(QUIET - lastWake.elapsedNow())
            awake = null
            wifi?.keep(false)
        }
    }

    private fun rest() {
        val check = awake ?: return
        check.cancel()
        awake = null
        wifi?.keep(false)
    }

    internal fun scale(density: Float) = if (hot) (density / 2).coerceAtLeast(1f) else density

    private fun heated(status: Int) {
        heat = status
        val hotNow = status >= PowerManager.THERMAL_STATUS_SEVERE ||
            (hot && status >= PowerManager.THERMAL_STATUS_MODERATE)
        if (hotNow == hot) return
        hot = hotNow
        feeds.forEach(VideoFeed::rescale)
    }

    internal fun link(feed: VideoFeed, key: String): DocumentLink {
        val watch = object : DocumentLink.Watch {
            override fun watch(pipe: String) {
                watched[pipe] = feed
                runtime?.watchVideo(pipe)
            }

            override fun unwatch(pipe: String) {
                watched.remove(pipe)
                runtime?.unwatchVideo(pipe)
            }
        }
        return DocumentLink(commands, work, feed.session, key, watch) { links.remove(it) }
            .also { link -> execute { links.add(link) } }
    }

    internal fun restart(pipe: String) {
        runtime?.restartVideo(pipe)
    }

    fun receive(event: RuntimeEvent) {
        if (event.type !in LIFECYCLE) return
        execute { links.toList().forEach { it.receive(event) } }
    }

    fun renewPipes() = execute { links.toList().forEach(DocumentLink::renewAfterLoss) }

    fun choose(session: String, part: String) = execute {
        // The outgoing view can still be watching when the dock receives a tap.
        chosen[session] = part
        feeds.firstOrNull { it.session == session && it.part == part }?.chosen()
    }

    fun forget(session: String) = execute { chosen -= session }

    internal fun takeChoice(feed: VideoFeed) = chosen.remove(feed.session, feed.part)

    internal fun follow(feed: VideoFeed) {
        feeds += feed
    }

    internal fun unfollow(feed: VideoFeed) {
        feeds -= feed
    }

    fun screen(session: String): ScreenFeed =
        kept.getOrPut(session to SCREEN) { ScreenFeed(this, session, work, VideoCodec.decodable) } as ScreenFeed

    internal fun window(session: String, run: String): ScreenFeed {
        val key = session to WINDOW_PIPE
        val current = kept[key] as? ScreenFeed
        if (current != null && current.run == run) return current
        current?.let(::drop)
        return ScreenFeed(this, session, work, VideoCodec.decodable, run).also { kept[key] = it }
    }

    fun browser(session: String): BrowserFeed =
        kept.getOrPut(session to BROWSER) { BrowserFeed(this, session, work, VideoCodec.decodable) } as BrowserFeed

    fun keep(sessions: List<RuntimeSession>) {
        if (kept.isEmpty()) return
        val byId = sessions.associateBy { it.id }
        kept.entries.removeAll { (key, feed) ->
            val session = byId[key.first]
            val gone = when (key.second) {
                SCREEN -> session?.canvas?.screen == null
                WINDOW_PIPE -> session?.hasDesktopRun != true
                BROWSER -> session?.canvas?.browser == null
                else -> true
            }
            if (gone) drop(feed)
            gone
        }
    }

    fun trim() = kept.values.forEach(VideoFeed::freeStill)

    private fun drop(feed: VideoFeed) {
        feed.close()
        feed.freeStill()
    }

    fun reset() {
        kept.values.forEach(::drop)
        kept.clear()
        execute {
            links.toList().forEach(DocumentLink::close)
            chosen.clear()
        }
    }

    private companion object {
        val QUIET = 5.seconds
        const val SCREEN = "screen"
        const val BROWSER = "browser"
        val LIFECYCLE = setOf("document.opened", "document.lost", "document.closed")
    }
}
