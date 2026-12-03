package com.kodosi.mobile.notes

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.RectF
import android.view.InputDevice
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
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
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.ViewHost
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import java.util.Locale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.floatOrNull

/** Opens My notes where the app shows no bar: on a device that kept a notebook while nobody is signed in. */
@Composable
fun NotesKey(open: () -> Unit, modifier: Modifier = Modifier) {
    KodosiTextButton(onClick = open, modifier = modifier) {
        AppIcon(AppSymbol.NOTES, tint = KodosiTheme.colors.inkMuted)
        Spacer(Modifier.width(6.dp))
        Text(stringResource(R.string.my_notes))
    }
}

@Composable
fun NotesScreen(model: AppModel, lower: () -> Unit) {
    val title = stringResource(R.string.my_notes)
    val colors = KodosiTheme.colors
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val ground = if (maxWidth >= DESK_FROM) colors.surface else colors.lifted
        Box(Modifier.fillMaxSize().background(ground).safeDrawingPadding().semantics { paneTitle = title }) {
            NotesView(model, lower)
        }
    }
}

@Composable
private fun NotesView(model: AppModel, lower: () -> Unit) {
    val notebook by model.notes.notebook.collectAsStateWithLifecycle()
    key(notebook) {
        remember { model.notes.open() }?.let { NotesPageView(model, it, lower) }
    }
}

@Composable
private fun NotesPageView(model: AppModel, page: NotesPage, lower: () -> Unit) {
    val context = LocalContext.current
    val colors = KodosiTheme.colors
    val still = reducedMotion()
    val paper = colors.paper
    val preferences by model.preferences.state.collectAsStateWithLifecycle()
    val lowering by rememberUpdatedState(lower)
    DisposableEffect(page) {
        page.bind(context)
        page.lower = { lowering() }
        onDispose { page.leave() }
    }
    LifecycleStartEffect(page) {
        page.show()
        onStopOrDispose { page.hide() }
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
                    page.restyle(colors, still)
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

    /** The open notebook as the runtime names it. It is of the device, whoever is signed in. */
    val notebook: StateFlow<Long?>
        field = MutableStateFlow<Long?>(null)

    /** A page shows the notebook that is open now, and the runtime drops what it sends to another. */
    fun open(): NotesPage? {
        val opened = notebook.value ?: return null
        return NotesPage(context, scope, { send(opened, it) }) { pages.remove(it) }.also { pages.add(it) }
    }

    fun receive(event: RuntimeEvent) {
        when (event.type) {
            "notes.frame" -> event.string("frame")?.let { frame -> pages.toList().forEach { it.deliver(frame) } }
            "notes.state" -> turn(event.payload.number("notebook"))
        }
    }

    fun renewAfterLoss() = pages.toList().forEach(NotesPage::renew)

    fun reset() = turn(null)

    private fun turn(named: Long?) {
        if (named == notebook.value) return
        notebook.value = named
        pages.toList().forEach { if (named == null) it.abandon() else it.close() }
    }

    private fun send(notebook: Long, frame: String) =
        commands.perform("notes.send", fields("notebook" to notebook, "frame" to frame))
}

internal class NotesPage(
    context: Context,
    scope: CoroutineScope,
    private val send: (String) -> Unit,
    private val gone: (NotesPage) -> Unit
) : ViewHost(context, scope, name = "notes", bundle = "notes", zoom = 100) {
    var lower: () -> Unit = {}
    private var shown = false
    private var leaving: Job? = null

    val stylus = InputDevice.getDeviceIds().any {
        InputDevice.getDevice(it)?.supportsSource(InputDevice.SOURCE_STYLUS) ==
            true
    }
    var paper = false
    var booxFastPen = false

    var ink: InkState? = null
        private set
    var layer: InkLayer? = null

    override fun options() = listOfNotNull(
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

    fun renew() {
        if (shown) call("reopen()")
    }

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

    /** No notebook is open any more, so the place that shows the page goes with it. */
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
            return InkState(
                areas = areas,
                holes = rects(state["holes"]),
                scale = state.decimal("scale")?.toFloat()?.takeIf { it > 0 } ?: return null,
                unit = state.decimal("unit")?.takeIf { it > 0 } ?: return null,
                width = state.decimal("width")?.takeIf { it > 0 } ?: return null,
                color = (0xFF shl 24) or (color and 0xFFFFFF)
            )
        }

        private fun rects(element: JsonElement?) = (element as? JsonArray).orEmpty().mapNotNull { rect ->
            val (left, top, width, height) = (rect as? JsonArray)?.mapNotNull { (it as? JsonPrimitive)?.floatOrNull }
                ?.takeIf { it.size == 4 } ?: return@mapNotNull null
            RectF(left, top, left + width, top + height)
        }
    }
}

// The width from which the page of `notes/views/kit` lays its paper on a desk.
private val DESK_FROM = 672.dp
private const val LEAVE_MILLIS = 2_000L
