package com.kodosi.mobile.canvas

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.animateOffsetAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.runtime.decimal
import com.kodosi.mobile.runtime.number
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.MarkActivity
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.personTint
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject

@Composable
internal fun BrowserPointers(latest: JsonObject, browser: CanvasBrowser, feed: BrowserFeed, zoom: VideoZoom) {
    BoxWithConstraints(Modifier.fillMaxSize().clearAndSetSemantics {}) {
        val width = latest.number("width")?.toFloat() ?: return@BoxWithConstraints
        val height = latest.number("height")?.toFloat() ?: return@BoxWithConstraints
        val area = IntSize(constraints.maxWidth, constraints.maxHeight)
        val placement = zoom.placement(width, height, area.width.toFloat(), area.height.toFloat())
            ?: return@BoxWithConstraints
        val project: (Offset) -> Offset = { placement.viewPoint(it, area.width.toFloat(), area.height.toFloat()) }
        key(feed) { HumanPointers(feed, area, project) }
        AgentHighlight(browser, feed, area, project)
        AgentPointer(browser, feed, area, project)
    }
}

@Composable
private fun HumanPointers(feed: BrowserFeed, area: IntSize, project: (Offset) -> Offset) {
    val pointers by feed.pointers.collectAsStateWithLifecycle()
    for ((viewer, pointer) in pointers) {
        val x = pointer.decimal("x")?.toFloat() ?: continue
        val y = pointer.decimal("y")?.toFloat() ?: continue
        if (!x.isFinite() || !y.isFinite()) continue
        key(viewer) {
            val tint = personTint(pointer.string("person").orEmpty())
            val name = pointer.string("name").orEmpty().take(80)
            val point by animateOffsetAsState(
                Offset(x, y),
                if (reducedMotion() || KodosiTheme.colors.paper) snap() else tween(33, easing = LinearEasing),
                label = "person pointer"
            )
            CanvasPointer(Rect(project(point), Size.Zero), area, color = tint) {
                if (name.isNotBlank()) {
                    Text(
                        name,
                        Modifier.background(tint, CircleShape).padding(horizontal = 5.dp, vertical = 1.dp),
                        style = KodosiType.caption,
                        color = Color.White,
                        overflow = TextOverflow.Ellipsis,
                        maxLines = 1
                    )
                }
            }
        }
    }
}

@Composable
private fun AgentPointer(browser: CanvasBrowser, feed: BrowserFeed, area: IntSize, project: (Offset) -> Offset) {
    val touches by feed.touches.collectAsStateWithLifecycle()
    val address = browser.tabs.firstOrNull { it.active }?.url
    var lastTouch by remember { mutableLongStateOf(touches) }
    var lastAddress by remember { mutableStateOf(address) }
    var shown by remember { mutableStateOf<JsonObject?>(null) }
    var clicks by remember { mutableIntStateOf(0) }
    LaunchedEffect(browser.doing, browser.highlight != null, touches, address) {
        if (touches != lastTouch || address != lastAddress || browser.highlight != null) {
            shown = null
        } else {
            browser.doing?.takeIf { it["point"] is JsonObject }?.let {
                if (it != shown) {
                    shown = it
                    if (it.string("kind") == "click") clicks++
                }
            }
        }
        lastTouch = touches
        lastAddress = address
        if (browser.doing == null) {
            delay(1000)
            shown = null
        }
    }
    val action = shown ?: return
    val point = action["point"] as? JsonObject ?: return
    val x = point.number("x")?.toFloat() ?: return
    val y = point.number("y")?.toFloat() ?: return
    val source by animateOffsetAsState(Offset(x, y), snappy(), label = "agent pointer")
    val kind = AgentKind.named(action.string("agent"))
    CanvasPointer(
        Rect(project(source), Size.Zero),
        area,
        clicks = if (action.string("kind") == "click") clicks else 0,
        pressed = browser.doing?.string("kind") == "click"
    ) {
        AgentMark(
            kind,
            18.dp,
            activity = if (browser.doing == null) MarkActivity.AWAKE else MarkActivity.WORKING
        )
    }
}

@Composable
private fun AgentHighlight(browser: CanvasBrowser, feed: BrowserFeed, area: IntSize, project: (Offset) -> Offset) {
    val touches by feed.touches.collectAsStateWithLifecycle()
    val dismissed by feed.dismissedHighlight.collectAsStateWithLifecycle()
    var lastTouch by remember { mutableLongStateOf(touches) }
    var shown by remember { mutableStateOf<JsonObject?>(null) }
    var lastVisible by remember { mutableStateOf<JsonObject?>(null) }
    LaunchedEffect(browser.highlight, touches, dismissed) {
        if (touches != lastTouch) {
            shown?.number("at")?.let(feed::dismissHighlight)
            shown = null
        } else {
            val next = browser.highlight
            val at = next?.number("at")
            shown = if (next != null && at != dismissed) next else null
        }
        if (shown != null) lastVisible = shown
        lastTouch = touches
    }
    val alpha by animateFloatAsState(
        if (shown != null) 1f else 0f,
        fade(),
        label = "highlight fade"
    )
    val active = shown ?: lastVisible.takeIf { alpha > 0.01f } ?: return
    val x = active.decimal("x")?.toFloat() ?: return
    val y = active.decimal("y")?.toFloat() ?: return
    val width = active.decimal("width")?.toFloat() ?: return
    val height = active.decimal("height")?.toFloat() ?: return
    if (!x.isFinite() || !y.isFinite() || !width.isFinite() || !height.isFinite() || width <= 0f || height <= 0f) {
        return
    }
    val motion = snappy<Offset>()
    val origin by animateOffsetAsState(Offset(x, y), motion, label = "highlight pos")
    val size by animateOffsetAsState(Offset(width, height), motion, label = "highlight size")
    val topLeft = project(origin)
    val bottomRight = project(origin + size)
    if (bottomRight.x <= 0 || bottomRight.y <= 0 || topLeft.x >= area.width || topLeft.y >= area.height) return
    val kind = AgentKind.named(active.string("agent"))
    Box(Modifier.fillMaxSize().graphicsLayer { this.alpha = alpha }) {
        CanvasPointer(Rect(topLeft, bottomRight), area, pointing = true) {
            AgentMark(kind, 18.dp)
        }
    }
}
