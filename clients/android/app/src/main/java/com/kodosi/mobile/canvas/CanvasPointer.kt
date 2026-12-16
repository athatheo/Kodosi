package com.kodosi.mobile.canvas

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.animateOffsetAsState
import androidx.compose.animation.core.snap
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

private val arrow = Path().apply {
    moveTo(0f, 0f)
    lineTo(0.7f, 15.3f)
    quadraticTo(0.8f, 17.6f, 2.6f, 16.1f)
    lineTo(5.7f, 13.5f)
    lineTo(8.6f, 19.7f)
    quadraticTo(9.2f, 21.1f, 10.6f, 20.4f)
    lineTo(12.5f, 19.5f)
    quadraticTo(13.9f, 18.9f, 13.2f, 17.5f)
    lineTo(10.3f, 11.6f)
    lineTo(14.8f, 11.4f)
    quadraticTo(17.2f, 11.3f, 15.1f, 9.6f)
    close()
    moveTo(5.7f, 13.5f)
    quadraticTo(7.6f, 11.7f, 10.3f, 11.6f)
}

private fun corners(box: Rect, unit: Float) = Path().apply {
    val w = minOf(12 * unit, box.width / 3)
    val h = minOf(12 * unit, box.height / 3)
    val radius = minOf(6 * unit, w, h)
    for (dx in listOf(-1, 1)) {
        for (dy in listOf(-1, 1)) {
            val x = if (dx > 0) box.left else box.right
            val y = if (dy > 0) box.top else box.bottom
            moveTo(x + w * dx, y)
            lineTo(x + radius * dx, y)
            quadraticTo(x, y, x, y + radius * dy)
            lineTo(x, y + h * dy)
        }
    }
}

@Composable
internal fun CanvasPointer(
    target: Rect,
    area: IntSize,
    pointing: Boolean = false,
    clicks: Int = 0,
    pressed: Boolean = false,
    verified: Boolean = false,
    color: Color? = null,
    badge: @Composable () -> Unit = {}
) {
    val unit = LocalDensity.current.density
    val bounds = Rect(0f, 0f, area.width.toFloat(), area.height.toFloat())
    val box = if (minOf(target.width, target.height) > 4 * unit) {
        target.inflate(4 * unit).intersect(bounds.deflate(2 * unit)).takeUnless { it.isEmpty }
    } else {
        null
    }
    val colors = KodosiTheme.colors
    val still = reducedMotion() || colors.paper
    val tint = if (colors.paper) colors.ink else color ?: colors.accent
    val edge = if (colors.paper) colors.surface else DarkColors.onAccent
    var released by remember { mutableIntStateOf(0) }
    val contact = clicks > 0 && released != clicks
    LaunchedEffect(clicks) {
        if (clicks > 0) {
            delay(100)
            released = clicks
        }
    }
    val resting = pointing || (clicks > 0 && (!contact || still))
    val tip = if (resting && box != null) {
        Offset(
            when {
                bounds.right - box.right >= 26 * unit -> box.right
                box.left >= 26 * unit -> box.left
                else -> box.center.x
            },
            when {
                bounds.bottom - box.bottom >= 30 * unit -> box.bottom
                box.top >= 30 * unit -> box.top
                else -> box.center.y
            }
        )
    } else {
        target.center
    }
    val left = (resting && tip.x == box?.left) || tip.x + 22 * unit > bounds.right
    val up = (resting && tip.y == box?.top) || tip.y + 24 * unit > bounds.bottom
    val offset by animateOffsetAsState(
        tip - target.center,
        if (clicks > 0 && !contact && !still) snappy() else snap(),
        label = "reveal control"
    )
    val down = contact || pressed
    val pressure by animateFloatAsState(if (down && !still) 0.95f else 1f, snappy(), label = "cursor press")
    val ring by animateFloatAsState(
        if (contact) 1f else 0f,
        if (contact || still) snap() else fade(),
        label = "cursor contact"
    )
    Layout(
        content = { Box { badge() } },
        modifier = Modifier.fillMaxSize().clearAndSetSemantics {}.drawWithCache {
            val focus = box?.let { corners(it, unit) }
            val line = Stroke(2.dp.toPx())
            val border = Stroke(3.5.dp.toPx())
            val keyline = Stroke(1.25f, join = StrokeJoin.Round)
            onDrawBehind {
                if (focus != null) {
                    drawPath(focus, edge, style = border)
                    drawPath(focus, if (verified && !contact && !colors.paper) colors.ready else tint, style = line)
                }
                if (!bounds.contains(tip)) return@onDrawBehind
                if (ring > 0f && !colors.paper) {
                    drawCircle(tint, 13 * unit * (1.24f - 0.24f * ring), target.center, alpha = ring, style = line)
                }
                withTransform({
                    translate(target.center.x + offset.x, target.center.y + offset.y)
                    val zoom = unit * pressure
                    scale(if (left) -zoom else zoom, if (up) -zoom else zoom, pivot = Offset.Zero)
                }) {
                    drawPath(arrow, if (down && color == null && !colors.paper) colors.accentStrong else tint)
                    drawPath(arrow, edge, style = keyline)
                }
            }
        }
    ) { children, constraints ->
        val label = children.single().measure(constraints.copy(minWidth = 0, minHeight = 0))
        layout(constraints.maxWidth, constraints.maxHeight) {
            if (!bounds.contains(tip)) return@layout
            val margin = 4 * unit
            val right = maxOf(tip.x + 19 * unit, (box?.right ?: 0f) + 7 * unit)
            val before = minOf(tip.x - 19 * unit, (box?.left ?: bounds.right) - 7 * unit) - label.width
            var x = right
            var y = tip.y + (if (up) -11 else 11) * unit - label.height / 2
            if ((left && before >= margin) || right + label.width > bounds.right - margin) {
                x = before
                if (before < margin) {
                    x = tip.x - label.width / 2
                    val below = maxOf(tip.y + 24 * unit, (box?.bottom ?: 0f) + 6 * unit)
                    y = if (below + label.height <= bounds.bottom - margin) {
                        below
                    } else {
                        minOf(tip.y - 24 * unit, (box?.top ?: bounds.bottom) - 6 * unit) - label.height
                    }
                }
            }
            if (box != null && label.width > 64 * unit && (x > box.right || x + label.width < box.left)) {
                y = box.center.y - label.height / 2
            }
            label.place(
                maxOf(margin, minOf(x, bounds.right - label.width - margin)).roundToInt(),
                maxOf(margin, minOf(y, bounds.bottom - label.height - margin)).roundToInt()
            )
        }
    }
}
