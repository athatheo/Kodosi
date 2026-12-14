package com.kodosi.mobile.canvas

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.animateOffsetAsState
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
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
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.IntOffset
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
import com.kodosi.mobile.ui.dropShadow
import com.kodosi.mobile.ui.personTint
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.tint
import kotlinx.coroutines.delay
import kotlinx.serialization.json.JsonObject

@Composable
internal fun BrowserPointers(latest: JsonObject, browser: CanvasBrowser, feed: BrowserFeed, zoom: VideoZoom) {
    BoxWithConstraints(Modifier.fillMaxSize().clearAndSetSemantics {}) {
        val width = latest.number("width")?.toFloat() ?: return@BoxWithConstraints
        val height = latest.number("height")?.toFloat() ?: return@BoxWithConstraints
        val placement = zoom.placement(width, height, maxWidth.value, maxHeight.value) ?: return@BoxWithConstraints
        val project: (Offset) -> Offset = { placement.viewPoint(it, maxWidth.value, maxHeight.value) }
        key(feed) { HumanPointers(feed, project) }
        AgentHighlight(browser, feed, project, maxWidth.value, maxHeight.value)
        AgentPointer(browser, feed, project)
    }
}

@Composable
private fun HumanPointers(feed: BrowserFeed, project: (Offset) -> Offset) {
    val pointers by feed.pointers.collectAsStateWithLifecycle()
    for ((viewer, pointer) in pointers) {
        val x = pointer.decimal("x")?.toFloat() ?: continue
        val y = pointer.decimal("y")?.toFloat() ?: continue
        if (!x.isFinite() || !y.isFinite()) continue
        key(viewer) {
            HumanPointer(
                Offset(x, y),
                project,
                pointer.string("name").orEmpty().take(80),
                personTint(pointer.string("person").orEmpty())
            )
        }
    }
}

@Composable
private fun HumanPointer(target: Offset, project: (Offset) -> Offset, name: String, tint: Color) {
    val point by animateOffsetAsState(
        target,
        if (reducedMotion() || KodosiTheme.colors.paper) snap() else tween(33, easing = LinearEasing),
        label = "person pointer"
    )
    Layout(content = {
        PointerArrow(tint, false)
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
    }) { children, constraints ->
        val arrow = children.first().measure(constraints)
        val badge = children.getOrNull(1)?.measure(constraints)
        val width = constraints.maxWidth
        val height = constraints.maxHeight
        layout(width, height) {
            val at = project(point)
            val x = at.x.dp.roundToPx()
            val y = at.y.dp.roundToPx()
            if (x !in 0..width || y !in 0..height) return@layout
            arrow.place(x, y)
            if (badge != null) {
                fun edge(tip: Int, gap: Int, size: Int, limit: Int): Int {
                    val near = if (tip + gap + size <= limit) tip + gap else tip - gap - size
                    return near.coerceIn(0, limit - size)
                }
                badge.place(
                    edge(x, 12.dp.roundToPx(), badge.width, width),
                    edge(y, 18.dp.roundToPx(), badge.height, height)
                )
            }
        }
    }
}

@Composable
private fun AgentPointer(browser: CanvasBrowser, feed: BrowserFeed, project: (Offset) -> Offset) {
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
    val reduced = reducedMotion()
    val source by animateOffsetAsState(
        Offset(x, y),
        if (reduced) snap() else spring(dampingRatio = 0.875f, stiffness = 420f),
        label = "agent pointer"
    )
    val at = project(source)
    val kind = AgentKind.named(action.string("agent"))
    val tint = kind.tint()
    val ring = remember { Animatable(1f) }
    LaunchedEffect(clicks, reduced) {
        if (clicks > 0 && !reduced) {
            ring.snapTo(0f)
            delay(240)
            ring.animateTo(1f, tween(420))
        } else {
            ring.snapTo(1f)
        }
    }
    Box(Modifier.offset { IntOffset(at.x.dp.roundToPx(), at.y.dp.roundToPx()) }) {
        if (!reduced) {
            Canvas(Modifier.offset((-17).dp, (-17).dp).size(34.dp)) {
                drawCircle(
                    tint.copy(alpha = 0.9f * (1f - ring.value)),
                    radius = size.width / 2 * (0.3f + 0.95f * ring.value),
                    style = Stroke(2.dp.toPx())
                )
            }
        }
        PointerArrow(tint, browser.doing?.string("kind") == "click")
        AgentMark(
            kind,
            18.dp,
            Modifier.offset(13.dp, 17.dp),
            activity = if (browser.doing == null) MarkActivity.AWAKE else MarkActivity.WORKING
        )
    }
}

@Composable
private fun AgentHighlight(
    browser: CanvasBrowser,
    feed: BrowserFeed,
    project: (Offset) -> Offset,
    viewportWidth: Float,
    viewportHeight: Float
) {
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
    val paper = KodosiTheme.colors.paper
    val alpha by animateFloatAsState(
        if (shown != null) 1f else 0f,
        if (reducedMotion() || paper) snap() else tween(160),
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
    val motion = if (reducedMotion() || paper) snap<Offset>() else spring(dampingRatio = 0.875f, stiffness = 420f)
    val origin by animateOffsetAsState(Offset(x, y), motion, label = "highlight pos")
    val size by animateOffsetAsState(Offset(width, height), motion, label = "highlight size")
    val topLeft = project(origin)
    val bottomRight = project(origin + size)
    if (bottomRight.x <= 0 || bottomRight.y <= 0 || topLeft.x >= viewportWidth || topLeft.y >= viewportHeight) return
    val left = (topLeft.x - 4f).coerceAtLeast(2f)
    val top = (topLeft.y - 4f).coerceAtLeast(2f)
    val right = (bottomRight.x + 4f).coerceIn(left + 12f, (viewportWidth - 2f).coerceAtLeast(left + 12f))
    val bottom = (bottomRight.y + 4f).coerceIn(top + 12f, (viewportHeight - 2f).coerceAtLeast(top + 12f))
    val rectWidth = right - left
    val rectHeight = bottom - top
    val flipped = bottom > viewportHeight - 38f && top > 36f
    val rawTipX = if (rectWidth < 44f) left + rectWidth / 2f else right - minOf(18f, rectWidth / 2f)
    val tipX = rawTipX.coerceIn(14f, (viewportWidth - 38f).coerceAtLeast(14f))
    val tipY = if (flipped) {
        maxOf(32f, top + 2f)
    } else {
        (bottom - 2f).coerceIn(12f, (viewportHeight - 34f).coerceAtLeast(12f))
    }
    val kind = AgentKind.named(active.string("agent"))
    val stroke = if (paper) KodosiTheme.colors.ink else kind.tint()
    val outerShape = RoundedCornerShape(9.dp)
    val frameShape = RoundedCornerShape(8.dp)
    Box(Modifier.fillMaxSize().graphicsLayer { this.alpha = alpha }) {
        Box(
            Modifier.offset { IntOffset((left - 0.75f).dp.roundToPx(), (top - 0.75f).dp.roundToPx()) }
                .size((rectWidth + 1.5f).dp, (rectHeight + 1.5f).dp)
                .border(1.25.dp, Color.White.copy(alpha = 0.96f), outerShape)
        )
        Box(
            Modifier.offset { IntOffset(left.dp.roundToPx(), top.dp.roundToPx()) }
                .size(rectWidth.dp, rectHeight.dp)
                .border(2.5.dp, stroke, frameShape)
        )
        Box(
            Modifier.offset {
                val fy = if (flipped) tipY - 20.8f else tipY - 1.2f
                IntOffset((tipX - 8f).dp.roundToPx(), fy.dp.roundToPx())
            }
        ) {
            PointingFinger(stroke, flipped)
        }
        AgentMark(
            kind,
            18.dp,
            Modifier.offset {
                val my = if (flipped) tipY - 27f else tipY + 12f
                IntOffset((tipX + 8f).dp.roundToPx(), my.dp.roundToPx())
            },
            activity = MarkActivity.AWAKE
        )
    }
}

private fun pointingFingerPath(width: Float, height: Float): Path = Path().apply {
    val sx = width / 20f
    val sy = height / 22f
    moveTo(6.3f * sx, 10.5f * sy)
    lineTo(6.3f * sx, 2.7f * sy)
    cubicTo(6.3f * sx, 1.2f * sy, 9.7f * sx, 1.2f * sy, 9.7f * sx, 2.7f * sy)
    lineTo(9.7f * sx, 8.6f * sy)
    cubicTo(10.1f * sx, 7.3f * sy, 12.6f * sx, 7.3f * sy, 12.9f * sx, 8.7f * sy)
    cubicTo(13.3f * sx, 7.9f * sy, 15.6f * sx, 8.0f * sy, 15.9f * sx, 9.5f * sy)
    cubicTo(16.3f * sx, 8.9f * sy, 18.4f * sx, 9.3f * sy, 18.4f * sx, 11.1f * sy)
    lineTo(18.4f * sx, 14.2f * sy)
    cubicTo(18.4f * sx, 18.2f * sy, 15.4f * sx, 20.8f * sy, 11.4f * sx, 20.8f * sy)
    cubicTo(8.2f * sx, 20.8f * sy, 6.4f * sx, 19.4f * sy, 4.8f * sx, 17.2f * sy)
    lineTo(1.8f * sx, 13.4f * sy)
    cubicTo(0.9f * sx, 12.2f * sy, 2.4f * sx, 10.5f * sy, 3.9f * sx, 11.4f * sy)
    lineTo(6.3f * sx, 13.0f * sy)
    close()
}

private val pointingFingerShape: Shape = GenericShape { size, _ ->
    addPath(pointingFingerPath(size.width, size.height))
}

@Composable
private fun PointingFinger(tint: Color, flipped: Boolean) {
    val paper = KodosiTheme.colors.paper
    Box(
        Modifier.size(20.dp, 22.dp)
            .graphicsLayer { scaleY = if (flipped) -1f else 1f }
            .then(
                if (paper) {
                    Modifier
                } else {
                    Modifier.dropShadow(
                        pointingFingerShape,
                        Shadow(1.5.dp, Color.Black.copy(alpha = 0.35f), offset = DpOffset(0.6.dp, 1.2.dp))
                    )
                }
            ).drawWithCache {
                val path = pointingFingerPath(size.width, size.height)
                onDrawBehind {
                    drawPath(path, tint)
                    drawPath(path, Color.White, style = Stroke(1.4.dp.toPx(), join = StrokeJoin.Round))
                }
            }
    )
}

private fun pointerPath(width: Float, height: Float): Path = Path().apply {
    val x = width / 15
    val y = height / 21
    moveTo(0f, 0f)
    lineTo(0f, 17 * y)
    lineTo(4.3f * x, 13.2f * y)
    lineTo(7.4f * x, 20 * y)
    lineTo(10.4f * x, 18.7f * y)
    lineTo(7.4f * x, 12.1f * y)
    lineTo(13 * x, 12.1f * y)
    close()
}

private val pointerShape: Shape = GenericShape { size, _ -> addPath(pointerPath(size.width, size.height)) }

@Composable
private fun PointerArrow(tint: Color, pressed: Boolean) {
    val paper = KodosiTheme.colors.paper
    Box(
        Modifier.size(15.dp, 21.dp).graphicsLayer {
            scaleX = if (pressed) 0.86f else 1f
            scaleY = scaleX
            transformOrigin = androidx.compose.ui.graphics.TransformOrigin(0f, 0f)
        }.then(
            if (paper) {
                Modifier
            } else {
                Modifier.dropShadow(
                    pointerShape,
                    Shadow(1.5.dp, Color.Black.copy(alpha = 0.35f), offset = DpOffset(0.6.dp, 1.2.dp))
                )
            }
        )
            .drawWithCache {
                val path = pointerPath(size.width, size.height)
                onDrawBehind {
                    drawPath(path, tint)
                    drawPath(path, Color.White, style = Stroke(1.4.dp.toPx(), join = StrokeJoin.Round))
                }
            }
    )
}
