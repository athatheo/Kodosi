package com.kodosi.mobile.ui

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.keyframes
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotateRad
import androidx.compose.ui.graphics.drawscope.translate
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import com.kodosi.mobile.R

enum class DosiMood { RESTING, LISTENING, THINKING, TALKING, READING, WORKING, ASKING, STUCK, STOPPING, OFF }

private class Pose(val x: Float, val y: Float, val left: Float, val right: Float, val tilt: Float, val shown: Float)

private fun pose(mood: DosiMood) = when (mood) {
    DosiMood.LISTENING -> Pose(0f, 0.05f, 1.08f, 1.08f, 0f, 1f)
    DosiMood.THINKING -> Pose(0.06f, -0.06f, 0.75f, 1f, 0f, 1f)
    DosiMood.READING -> Pose(0.07f, 0.01f, 1f, 1f, 0f, 1f)
    DosiMood.WORKING -> Pose(0.05f, 0.06f, 0.8f, 0.8f, 0f, 1f)
    DosiMood.ASKING -> Pose(0f, -0.02f, 1.12f, 1.12f, 0.14f, 1f)
    DosiMood.STUCK -> Pose(0f, 0.04f, 0.22f, 0.22f, 0f, 0.75f)
    DosiMood.OFF -> Pose(0f, 0f, 0.18f, 0.18f, 0f, 0.35f)
    DosiMood.RESTING, DosiMood.TALKING, DosiMood.STOPPING -> Pose(0f, 0f, 1f, 1f, 0f, 1f)
}

private class Drift(val x: State<Float>? = null, val y: State<Float>? = null, val wide: State<Float>? = null)

@Composable
private fun loop(millis: Int, vararg stops: Pair<Float, Int>): State<Float> =
    rememberInfiniteTransition(label = "dosi").animateFloat(
        0f,
        0f,
        infiniteRepeatable(
            keyframes {
                durationMillis = millis
                stops.forEach { (value, time) -> value at time using FastOutSlowInEasing }
            }
        ),
        label = "dosi drift"
    )

@Composable
private fun drift(mood: DosiMood): Drift = when (mood) {
    DosiMood.TALKING -> Drift(y = loop(1600, 0.02f to 800))

    DosiMood.THINKING -> Drift(
        x = loop(3600, -0.035f to 1200, 0.02f to 2400),
        y = loop(3600, -0.025f to 1200, 0.015f to 2400),
        wide = loop(3600, 0.18f to 1800)
    )

    DosiMood.READING -> Drift(x = loop(3200, 0.07f to 1600), y = loop(6400, 0.02f to 3200))

    DosiMood.WORKING -> Drift(x = loop(4800, 0.03f to 1200, 0f to 2400, -0.03f to 3600), y = loop(2400, 0.025f to 1200))

    else -> Drift()
}

@Composable
fun DosiFace(mood: DosiMood, size: Dp, modifier: Modifier = Modifier, still: Boolean = false) {
    val dark = DarkColors
    val rest = pose(mood)
    val moving = !still && !reducedMotion() && !LocalPowerSaving.current
    val gazeX by animateFloatAsState(rest.x, snappy(), label = "gaze x")
    val gazeY by animateFloatAsState(rest.y, snappy(), label = "gaze y")
    val left by animateFloatAsState(rest.left, snappy(), label = "left eye")
    val right by animateFloatAsState(rest.right, snappy(), label = "right eye")
    val tilt by animateFloatAsState(rest.tilt, snappy(), label = "tilt")
    val shown by animateFloatAsState(rest.shown, fade(), label = "eyes")
    val shut = mood == DosiMood.STOPPING && moving
    val closing by animateFloatAsState(if (shut) 0.2f else 1f, snappy(), label = "closing")
    val drift = if (moving) drift(mood) else Drift()
    val label = stringResource(R.string.dosi)
    Canvas(
        modifier.size(size).semantics {
            role = Role.Image
            contentDescription = label
        }
    ) {
        val unit = this.size.height / HEAD_HEIGHT
        val head = Size(HEAD_WIDTH * unit, this.size.height)
        val start = Offset((this.size.width - head.width) / 2, 0f)
        val outline = headOutline(start, head)
        drawPath(outline, dark.terminal)
        drawPath(
            outline,
            Brush.linearGradient(
                listOf(Color.White.copy(alpha = 0.18f), Color.Black.copy(alpha = 0.3f)),
                start,
                Offset(start.x + head.width, head.height)
            ),
            style = Stroke(unit * 0.35f)
        )
        val line = EYE_LINE * unit
        val aside = (gazeX + (drift.x?.value ?: 0f)) * head.width
        val down = (gazeY + (drift.y?.value ?: 0f)) * this.size.height
        translate(aside, down) {
            rotateRad(tilt, Offset(this.size.width / 2, line)) {
                eye(-1, (left + (drift.wide?.value ?: 0f)) * closing, unit, line, dark.accent.copy(alpha = shown))
                eye(1, right * closing, unit, line, dark.accent.copy(alpha = shown))
            }
        }
    }
}

private fun DrawScope.eye(side: Int, stretch: Float, unit: Float, line: Float, color: Color) {
    val eye = Size(EYE_WIDTH * unit, EYE_HEIGHT * unit * stretch)
    drawOval(color, Offset(size.width / 2 + side * EYE_ASIDE * unit - eye.width / 2, line - eye.height / 2), eye)
}

private fun headOutline(start: Offset, head: Size): Path {
    val corner = head.width * HEAD_CORNER / HEAD_WIDTH
    val bend = head.width * HEAD_BEND / HEAD_WIDTH
    val (x, y) = start
    val right = x + head.width
    val bottom = y + head.height
    return Path().apply {
        moveTo(x + corner, y)
        cubicTo(x + bend, y, x, y + bend, x, y + corner)
        lineTo(x, bottom - corner)
        cubicTo(x, bottom - bend, x + bend, bottom, x + corner, bottom)
        lineTo(right - corner, bottom)
        cubicTo(right - bend, bottom, right, bottom - bend, right, bottom - corner)
        lineTo(right, y + corner)
        cubicTo(right, y + bend, right - bend, y, right - corner, y)
        close()
    }
}

private const val HEAD_WIDTH = 14.8f
private const val HEAD_HEIGHT = 17.8f
private const val HEAD_CORNER = 7.04f
private const val HEAD_BEND = 2.307f
private const val EYE_WIDTH = 3.1f
private const val EYE_HEIGHT = 4.9f
private const val EYE_ASIDE = 2.3f
private const val EYE_LINE = 7.4f
