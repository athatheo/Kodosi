package com.kodosi.mobile.notes

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.RectF
import android.view.InputDevice
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.LifecycleStartEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.LocalEpaper
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.UndimmedOnPaper
import com.kodosi.mobile.ui.ViewHost
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.floatOrNull

@Composable
fun NotesScreen(model: AppModel, lower: () -> Unit) {
    val title = stringResource(R.string.my_notes)
    Box(
        Modifier.fillMaxSize().background(KodosiTheme.colors.lifted).safeDrawingPadding()
            .semantics { paneTitle = title }
    ) {
        NotesView(model, frame = "fill", shown = true, lower = lower)
    }
}

/** Shows the page over the dimmed app, where it draws its own sheet with its tabs hanging beside it. */
@Composable
fun NotesDesk(model: AppModel, lowered: () -> Unit) {
    var lowering by remember { mutableStateOf(false) }
    val done by rememberUpdatedState(lowered)
    val title = stringResource(R.string.my_notes)
    LaunchedEffect(lowering) {
        if (lowering) {
            delay(FALL_MILLIS)
            done()
        }
    }
    Dialog(
        onDismissRequest = { lowering = true },
        properties = DialogProperties(usePlatformDefaultWidth = false, decorFitsSystemWindows = false)
    ) {
        UndimmedOnPaper()
        Box(Modifier.fillMaxSize().safeDrawingPadding().semantics { paneTitle = title }) {
            NotesView(model, frame = "desk", shown = !lowering) { lowering = true }
        }
    }
}

@Composable
private fun NotesView(model: AppModel, frame: String, shown: Boolean, lower: () -> Unit) {
    val context = LocalContext.current
    val colors = KodosiTheme.colors
    val still = reducedMotion()
    val paper = LocalEpaper.current
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val lowering by rememberUpdatedState(lower)
    val page = remember(frame) { model.notes.open(frame) }
    DisposableEffect(page) {
        page.bind(context)
        page.lower = { lowering() }
        onDispose { page.leave() }
    }
    if (shown) {
        LifecycleStartEffect(page) {
            page.show()
            onStopOrDispose { page.hide() }
        }
    }
    if (page.stopped || page.problem != null) {
        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Column(
                Modifier.padding(24.dp)
                    .raised(colors, RoundedCornerShape(Radius.sheet), elevation = Elevation.FLOATING)
                    .padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp)
            ) {
                ErrorNote(stringResource(R.string.did_not_work))
                KodosiTextButton(onClick = page::retry) { Text(stringResource(R.string.try_again)) }
            }
        }
    } else {
        key(page.web) {
            AndroidView(
                factory = { context -> if (page.stylus) InkLayer(context, page.web, page) else page.web },
                modifier = Modifier.fillMaxSize(),
                update = {
                    page.paper = paper
                    page.booxFastPen = preferences.booxFastPen
                    page.restyle(colors, still, paper)
                }
            )
        }
    }
}

internal class NotesPages(
    private val context: Context,
    private val commands: CommandSink,
    private val scope: CoroutineScope
) {
    private val pages = mutableSetOf<NotesPage>()

    fun open(frame: String): NotesPage =
        NotesPage(context, scope, frame, ::send) { pages.remove(it) }.also { pages.add(it) }

    fun receive(event: RuntimeEvent) {
        if (event.type != "notes.frame") return
        val frame = event.string("frame") ?: return
        pages.toList().forEach { it.deliver(frame) }
    }

    fun renewAfterLoss() = pages.toList().forEach(NotesPage::renew)

    fun reset() = pages.toList().forEach(NotesPage::abandon)

    private fun send(frame: String) = commands.perform("notes.send", fields("frame" to frame))
}

internal class NotesPage(
    context: Context,
    scope: CoroutineScope,
    private val frame: String,
    private val send: (String) -> Unit,
    private val gone: (NotesPage) -> Unit
) : ViewHost(context, scope, name = "notes", bundle = "notes", zoom = 100) {
    var lower: () -> Unit = {}
    private var shown = false
    private var leaving: Job? = null

    /** Whether the device has a pencil, whose strokes this app draws over the page while the pencil moves. */
    val stylus = InputDevice.getDeviceIds().any {
        InputDevice.getDevice(it)?.supportsSource(InputDevice.SOURCE_STYLUS) ==
            true
    }
    var paper = false
    var booxFastPen = false

    /** Where the page lets this app draw the pencil's strokes, while it does. */
    var ink: InkState? = null
        private set
    var layer: InkLayer? = null

    // The page scales its boxes along with its text, which the WebView's own text zoom would not do.
    override fun options() = listOfNotNull(
        "frame: ${JsonPrimitive(frame)}",
        "scale: ${context.resources.configuration.fontScale}",
        """close: () => tell("close")""",
        """copy: text => tell("copy", text)""",
        """ink: state => tell("ink", state)""".takeIf { stylus },
        """drawn: stroke => tell("drawn", stroke)""".takeIf { stylus }
    ).joinToString()

    override fun receive(message: JsonObject) {
        when (message.string("type")) {
            "frame" -> message.string("data")?.let(send)

            "close" -> lower()

            "copy" -> message.string("data")?.let(::copy)

            "left" -> if (leaving != null) close()

            "ink" -> {
                ink = message.string("data")?.let(InkState::of)
                layer?.inked()
            }

            "drawn" -> message.number("data")?.let { layer?.dry(it.toInt()) }
        }
    }

    override fun unloaded() {
        ink = null
    }

    fun penDown(x: Float, y: Float) = call("pen.down(${text(x)}, ${text(y)})")

    /** Hands the page a finished stroke, from pixels of the view in [points] to the page's CSS pixels. */
    fun penUp(number: Int, points: List<PenPoint>, straight: Boolean, scale: Float) {
        val flat = points.joinToString(",") { "${text(it.x / scale)},${text(it.y / scale)},${text(it.p, 3)}" }
        call("pen.up($number, [$flat], $straight)")
    }

    fun penCancel() = call("pen.cancel()")

    private fun text(value: Number, places: Int = 1) = "%.${places}f".format(Locale.ROOT, value.toDouble())

    override fun booted() {
        if (shown) call("show()")
    }

    override fun reloaded(crashed: Boolean) {
        if (leaving != null) close()
    }

    fun deliver(message: String) = call("deliver(${JsonPrimitive(message)})")

    fun show() {
        if (shown) return
        shown = true
        call("show()")
    }

    fun hide() {
        if (!shown) return
        shown = false
        call("hide()")
    }

    // The page may be waiting for a reply that was lost. Hiding it makes it send what it still holds, and showing it
    // again makes it reload the notebook.
    fun renew() {
        if (!shown) return
        call("hide()")
        call("show()")
    }

    // The bridge delivers what the page sends on hiding only after this call returns, in the order the page sent it.
    // So the page is kept until its own "left" message comes through.
    fun leave() {
        if (closed || leaving != null) return
        lower = {}
        hide()
        unbind()
        if (!ready) {
            close()
            return
        }
        web.evaluateJavascript("notesNative.postMessage('{\"type\":\"left\"}')", null)
        leaving = scope.launch {
            delay(LEAVE_MILLIS)
            close()
        }
    }

    // Unsent edits are dropped on purpose: under another account they would be saved to that account's notebook.
    fun abandon() {
        lower()
        close()
    }

    override fun close() {
        if (closed) return
        leaving?.cancel()
        super.close()
        gone(this)
    }

    private fun copy(text: String) {
        context.getSystemService(ClipboardManager::class.java).setPrimaryClip(ClipData.newPlainText("", text))
    }
}

/**
 * Where the page lets this app draw the pencil's strokes, in CSS pixels of the page, with [scale] pixels of the view
 * to one of them, and with what: [width] in a drawing's units, of [unit] CSS pixels each, and the color with its
 * opacity. Spots in [holes] keep the pencil for the page.
 */
internal class InkState(
    val areas: List<RectF>,
    val holes: List<RectF>,
    val scale: Float,
    val unit: Double,
    val width: Double,
    val color: Int
) {
    companion object {
        fun of(json: String): InkState? {
            val state = runCatching { RuntimeJson.parseToJsonElement(json) as? JsonObject }.getOrNull() ?: return null
            val areas = rects(state["areas"]).takeIf { it.isNotEmpty() } ?: return null
            val color = state.string("color")?.removePrefix("#")?.toIntOrNull(16) ?: return null
            val alpha = ((state.decimal("alpha") ?: 1.0) * 255).roundToInt().coerceIn(0, 255)
            return InkState(
                areas = areas,
                holes = rects(state["holes"]),
                scale = state.decimal("scale")?.toFloat()?.takeIf { it > 0 } ?: return null,
                unit = state.decimal("unit")?.takeIf { it > 0 } ?: return null,
                width = state.decimal("width")?.takeIf { it > 0 } ?: return null,
                color = (alpha shl 24) or (color and 0xFFFFFF)
            )
        }

        private fun rects(element: JsonElement?) = (element as? JsonArray).orEmpty().mapNotNull { rect ->
            val (left, top, width, height) = (rect as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.floatOrNull }
                ?.takeIf { it.size == 4 } ?: return@mapNotNull null
            RectF(left, top, left + width, top + height)
        }
    }
}

// The duration of the fall animation in the page's own styles.
private const val FALL_MILLIS = 200L
private const val LEAVE_MILLIS = 2_000L
