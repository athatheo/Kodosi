package com.kodosi.mobile.ui

import android.os.SystemClock
import androidx.annotation.DrawableRes
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.EaseOut
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.FiniteAnimationSpec
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.repeatable
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentSize
import androidx.compose.foundation.progressSemantics
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.MotionDurationScale
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.rotate
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.AgentKind
import com.kodosi.mobile.sessions.StatusForm
import kotlin.time.Duration
import kotlinx.coroutines.delay

@Composable
fun reducedMotion(): Boolean = LocalReducedMotion.current

@Composable
private fun powerSaving(): Boolean = LocalPowerSaving.current

// Forces reduced motion for long-lived decorative illustrations so embedded indicators stay static.
@Composable
fun Still(content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalReducedMotion provides true, content = content)
}

@Composable
private fun signsMove(): Boolean = !reducedMotion() && !powerSaving()

// Quantize all animated indicators onto a shared stepped clock so updates coalesce into one frame.
@Composable
private fun SignSteps(step: (phase: Float) -> Unit) {
    val stepping by rememberUpdatedState(step)
    SideEffect { stepping(signPhaseAt(SystemClock.uptimeMillis(), SIGN_STEP_MILLIS)) }
    LaunchedEffect(Unit) {
        val scale = coroutineContext[MotionDurationScale]?.scaleFactor ?: 1f
        val millis = (SIGN_STEP_MILLIS * scale).toLong().coerceAtLeast(1)
        onMainLooper {
            while (true) {
                delay(millis - SystemClock.uptimeMillis() % millis)
                displayFrameMillis()
                stepping(signPhaseAt(SystemClock.uptimeMillis(), millis))
            }
        }
    }
}

private fun signPhaseAt(now: Long, step: Long): Float = (now / step % SIGN_STEPS) / SIGN_STEPS.toFloat()

private fun breathAlpha(phase: Float): Float =
    0.45f + 0.55f * FastOutSlowInEasing.transform(if (phase < 0.5f) phase * 2 else (1 - phase) * 2)

private const val SIGN_STEPS = 32
private const val SIGN_STEP_MILLIS = 2400L / SIGN_STEPS
private const val BREATHS = 3
private const val SPIN_MILLIS = 800L

// Cap small spinner updates at ~30 fps (28 ms lands after 3 frames at 120 Hz and 1 at 60 Hz), since
// each frame costs the system about as much as it costs the app.
private const val SPIN_REST_MILLIS = 28L

private val FadeEasing = CubicBezierEasing(0.23f, 1f, 0.32f, 1f)

@Composable
fun <T> fade(): FiniteAnimationSpec<T> = if (reducedMotion()) snap() else tween(200, easing = FadeEasing)

@Composable
fun <T> snappy(): FiniteAnimationSpec<T> =
    if (reducedMotion()) snap() else spring(dampingRatio = 0.8f, stiffness = 620f)

@Composable
fun Unfolding(visible: Boolean, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val fading = fade<Float>()
    val sizing = fade<IntSize>()
    AnimatedVisibility(
        visible,
        modifier,
        enter = fadeIn(fading) + expandVertically(sizing),
        exit = fadeOut(fading) + shrinkVertically(sizing),
        label = "unfolding"
    ) { content() }
}

@Composable
fun Unfolding(message: String?, modifier: Modifier = Modifier, content: @Composable (String) -> Unit) {
    val last = remember { mutableStateOf(message) }
    SideEffect { if (message != null) last.value = message }
    Unfolding(message != null, modifier) { (message ?: last.value)?.let { content(it) } }
}

@Composable
fun KodosiSpinner(modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val sign = rememberSignNode()
    if (reducedMotion()) SideEffect { sign.turn(0f) } else SpinnerSteps(sign)
    Spacer(
        modifier
            .size(14.dp)
            .progressSemantics()
            .drawBehind { spinnerArc(colors.hairline, 360f) }
            .sign(sign) { spinnerArc(colors.accent, 100.8f) }
    )
}

private fun DrawScope.spinnerArc(color: Color, sweep: Float) {
    val stroke = Stroke(1.5.dp.toPx(), cap = StrokeCap.Round)
    val inset = stroke.width / 2
    val diameter = Size(size.width - stroke.width, size.height - stroke.width)
    drawArc(color, 0f, sweep, false, Offset(inset, inset), diameter, style = stroke)
}

@Composable
private fun SpinnerSteps(sign: SignNode) {
    LaunchedEffect(sign) {
        val scale = coroutineContext[MotionDurationScale]?.scaleFactor ?: 1f
        val period = (SPIN_MILLIS * scale).toLong().coerceAtLeast(1)
        onMainLooper {
            val start = displayFrameMillis()
            while (true) {
                sign.turn(360f * ((displayFrameMillis() - start) % period) / period)
                delay(SPIN_REST_MILLIS)
            }
        }
    }
}

private fun SignNode.breathe(phase: Float) = breathe(1f + 1.4f * phase, 1f - phase)

// Stops pulsing after BREATHS cycles since a reconnecting banner can stay visible during an outage.
@Composable
fun BreathingDot(color: Color, modifier: Modifier = Modifier) {
    val still = reducedMotion() || powerSaving()
    val sign = rememberSignNode()
    val breath = remember { Animatable(1f) }
    SideEffect { sign.breathe(breath.value) }
    LaunchedEffect(sign, still) {
        breath.snapTo(if (still) 1f else 0f)
        sign.breathe(breath.value)
        if (!still) breath.animateTo(1f, repeatable(BREATHS, tween(1600, easing = EaseOut))) { sign.breathe(value) }
    }
    Box(modifier.size(7.dp).drawBehind { drawCircle(color) }, contentAlignment = Alignment.Center) {
        Spacer(
            Modifier
                .wrapContentSize(unbounded = true)
                // Sized for the ring at max 2.4x scale: (3.5 + 1.5 / 2) * 2.4 * 2 = 20.4 dp.
                .requiredSize(21.dp)
                .sign(sign) { drawCircle(color.copy(alpha = 0.55f), 3.5.dp.toPx(), style = Stroke(1.5.dp.toPx())) }
        )
    }
}

@Composable
fun ProgressCaption(text: String, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
        modifier = modifier
    ) {
        KodosiSpinner(Modifier.size(16.dp))
        Spacer(Modifier.width(10.dp))
        Text(text, style = KodosiType.callout, color = colors.inkMuted)
    }
}

// With patience, a quiet dot comes first and the word only once the wait goes on, and both go the
// moment the wait ends.
@Composable
fun ReconnectingNotice(shown: Boolean, modifier: Modifier = Modifier, patience: Duration = Duration.ZERO) {
    val colors = KodosiTheme.colors
    val presence by animateFloatAsState(if (shown) 1f else 0f, snappy(), label = "reconnecting")
    var waited by remember { mutableStateOf(false) }
    LaunchedEffect(shown) {
        waited = false
        if (shown) {
            delay(patience)
            waited = true
        }
    }
    if (presence <= 0f || (!shown && patience > Duration.ZERO)) return
    val worded = waited || patience <= Duration.ZERO
    val shape = RoundedCornerShape(percent = 50)
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = modifier
            .graphicsLayer {
                alpha = presence.coerceIn(0f, 1f)
                translationY = (presence - 1f) * 8.dp.toPx()
            }
            .then(
                if (worded) {
                    Modifier.raised(
                        colors,
                        shape,
                        fill = colors.lifted,
                        elevation = Elevation.FLOATING
                    )
                } else {
                    Modifier
                }
            )
            .padding(start = 12.dp, top = 8.dp, end = if (worded) 14.dp else 12.dp, bottom = 8.dp)
            .semantics { liveRegion = LiveRegionMode.Polite }
    ) {
        BreathingDot(colors.glowOrange)
        if (worded) Text(stringResource(R.string.reconnecting), style = KodosiType.footnote, color = colors.ink)
    }
}

@Composable
fun ErrorNote(message: String, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = modifier
            .clip(RoundedCornerShape(Radius.md))
            .background(colors.danger.copy(alpha = 0.14f))
            .padding(horizontal = 14.dp, vertical = 10.dp)
    ) {
        StatusSign(StatusForm.FAILED, size = 14.dp)
        Spacer(Modifier.width(10.dp))
        Text(message, style = KodosiType.footnote, color = colors.ink)
    }
}

/** Says why an action waits for the connection, with the one step that can bring it back. */
@Composable
fun OfflineNote(retry: () -> Unit, modifier: Modifier = Modifier) {
    Row(
        modifier.semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Text(
            stringResource(R.string.account_restore_offline),
            Modifier.weight(1f),
            style = KodosiType.footnote,
            color = KodosiTheme.colors.inkMuted
        )
        KodosiTextButton(onClick = retry) { Text(stringResource(R.string.try_again)) }
    }
}

@Composable
fun Wordmark(height: Dp, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val description = stringResource(R.string.app_name)
    Row(modifier = modifier.semantics { contentDescription = description }) {
        Image(
            painterResource(R.drawable.kodosi_wordmark),
            contentDescription = null,
            modifier = Modifier.height(height * 1.2f).width(height * 1.2f * WORDMARK_ASPECT)
        )
        Spacer(Modifier.width(height * 0.1f))
        Box(
            Modifier
                .padding(top = height * 0.32f)
                .size(width = height * 0.43f, height = height * 0.86f)
                .background(colors.accent, RoundedCornerShape(height * 0.06f))
        )
    }
}

private const val WORDMARK_ASPECT = 729f / 160f

enum class MarkActivity { ASLEEP, AWAKE, WORKING }

internal fun AgentKind.tint(account: Int? = null): Color {
    val shades = when (this) {
        AgentKind.CLAUDE -> listOf(0xFFD97757, 0xFFC4301C, 0xFFD38A0F, 0xFF6B3420, 0xFFC9456B)
        AgentKind.CODEX -> listOf(0xFF5F6B7A, 0xFF2E5A8C, 0xFF2F7D74, 0xFF3A3F4A, 0xFF6E5A7E)
        AgentKind.COPILOT -> listOf(0xFF8660D9, 0xFF4B3BB0, 0xFFB44BC8, 0xFF5A2F6E, 0xFF5B7BE0)
        AgentKind.CURSOR -> listOf(0xFF4E7C8C)
        AgentKind.OPENCODE -> listOf(0xFF6F6258)
        AgentKind.ANTIGRAVITY -> listOf(0xFF3D7F5A)
        AgentKind.SHELL -> listOf(0xFF54433A)
    }
    return Color(shades[(account?.takeIf { it > 0 } ?: 0) % shades.size])
}

@DrawableRes
private fun AgentKind.glyph(): Int? = when (this) {
    AgentKind.CLAUDE -> R.drawable.provider_claude
    AgentKind.CODEX -> R.drawable.provider_codex
    AgentKind.COPILOT -> R.drawable.provider_copilot
    AgentKind.CURSOR -> R.drawable.provider_cursor
    AgentKind.OPENCODE -> R.drawable.provider_opencode
    AgentKind.ANTIGRAVITY -> R.drawable.provider_antigravity
    AgentKind.SHELL -> null
}

@Composable
fun AgentMark(
    kind: AgentKind,
    size: Dp,
    modifier: Modifier = Modifier,
    account: Int? = null,
    activity: MarkActivity = MarkActivity.AWAKE
) {
    val colors = KodosiTheme.colors
    val tint = kind.tint(account)
    val asleep = activity == MarkActivity.ASLEEP
    val shape = RoundedCornerShape(size * 0.3f)
    val fill = if (asleep) {
        Brush.linearGradient(listOf(lerp(colors.raised, tint, 0.14f), lerp(colors.raised, tint, 0.3f)))
    } else {
        Brush.linearGradient(listOf(lerp(tint, Color.White, 0.2f), tint, lerp(tint, Color.Black, 0.2f)))
    }
    val ink = if (asleep) lerp(tint, colors.ink, 0.35f) else Color.White
    Box(
        contentAlignment = Alignment.Center,
        modifier = modifier
            .size(size)
            .shadow(if (asleep) 0.dp else size * 0.08f, shape)
            .background(fill, shape)
            .border(
                BorderStroke(0.75.dp, Brush.linearGradient(listOf(Color.White.copy(alpha = 0.4f), Color.Transparent))),
                shape
            )
    ) {
        if (activity == MarkActivity.WORKING) WorkingLight(colors, size, Modifier.matchParentSize())
        val glyph = kind.glyph()
        if (glyph != null) {
            Icon(painterResource(glyph), contentDescription = null, tint = ink, modifier = Modifier.size(size * 0.6f))
        } else {
            Canvas(Modifier.size(size * 0.6f)) {
                val stroke = this.size.width * 0.14f
                val chevron = Path().apply {
                    moveTo(this@Canvas.size.width * 0.08f, this@Canvas.size.height * 0.24f)
                    lineTo(this@Canvas.size.width * 0.4f, this@Canvas.size.height * 0.5f)
                    lineTo(this@Canvas.size.width * 0.08f, this@Canvas.size.height * 0.76f)
                }
                drawPath(chevron, ink, style = Stroke(stroke, cap = StrokeCap.Round, join = StrokeJoin.Round))
                drawRoundRect(
                    if (asleep) colors.accent.copy(alpha = 0.6f) else lerp(colors.accent, Color.White, 0.25f),
                    topLeft = Offset(this.size.width * 0.58f, this.size.height * 0.2f),
                    size = Size(this.size.width * 0.25f, this.size.height * 0.6f),
                    cornerRadius = CornerRadius(this.size.width * 0.05f)
                )
            }
        }
    }
}

@Composable
private fun WorkingLight(colors: KodosiColors, size: Dp, modifier: Modifier) {
    val moving = signsMove()
    val sign = rememberSignNode()
    if (moving) SignSteps { sign.turn(360f * it) } else SideEffect { sign.turn(0f) }
    Spacer(
        modifier
            .clip(RoundedCornerShape(size * 0.3f))
            // Pad by (sqrt(2) - 1) / 2 (~0.21) so corners are not clipped while rotating.
            .sign(sign, reach = size * 0.21f) {
                val width = (size * 0.07f).toPx().coerceAtLeast(1.5.dp.toPx())
                val light = if (moving) {
                    val glow = colors.glowOrange
                    Brush.sweepGradient(listOf(Color.Transparent, glow.copy(alpha = 0.2f), glow, Color.Transparent))
                } else {
                    SolidColor(colors.glowOrange)
                }
                drawRoundRect(light, cornerRadius = CornerRadius((size * 0.3f).toPx()), style = Stroke(width * 2))
            }
    )
}

/**
 * The helpers that an agent started and that work now: a small squircle in the agent's color for
 * each, up to three. It stays still, because the agent's own mark carries the light of work.
 */
@Composable
fun HelperMarks(kind: AgentKind, count: Int, modifier: Modifier = Modifier, account: Int? = null) {
    val tint = kind.tint(account)
    val words = pluralStringResource(R.plurals.chat_helpers, count, count)
    Row(modifier.semantics { contentDescription = words }, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        repeat(minOf(count, 3)) { Box(Modifier.size(6.dp).background(tint, RoundedCornerShape(2.dp))) }
    }
}

@Composable
fun StatusSign(form: StatusForm, size: Dp, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val label = stringResource(
        when (form) {
            StatusForm.CHANGED -> R.string.sign_changed
            StatusForm.HAND -> R.string.sign_hand
            StatusForm.QUESTION -> R.string.sign_question
            StatusForm.KEY -> R.string.sign_key
            StatusForm.DONE -> R.string.sign_done
            StatusForm.FAILED -> R.string.sign_failed
        }
    )
    val area = modifier.size(size + 5.dp).semantics { contentDescription = label }
    if (form == StatusForm.CHANGED) {
        val sign = rememberSignNode()
        if (signsMove()) SignSteps { sign.fade(breathAlpha(it)) } else SideEffect { sign.fade(1f) }
        Spacer(area.sign(sign) { drawCircle(colors.accent, radius = size.toPx() * 0.31f) })
        return
    }
    Canvas(area) {
        val unit = size.toPx()
        val origin = Offset((this.size.width - unit) / 2, (this.size.height - unit) / 2)
        fun at(x: Float, y: Float) = Offset(origin.x + x * unit, origin.y + y * unit)
        when (form) {
            StatusForm.CHANGED -> Unit

            StatusForm.HAND -> {
                val middle = at(0.5f, 0.56f)
                withTransform({
                    rotate(18f, middle)
                    scale(0.8f, 0.8f, middle)
                }) {
                    for ((index, top) in listOf(0.14f, 0.04f, 0.06f, 0.16f).withIndex()) {
                        drawRoundRect(
                            colors.accent,
                            topLeft = at(0.24f + index * 0.16f, top),
                            size = Size(unit * 0.13f, unit * 0.6f),
                            cornerRadius = CornerRadius(unit * 0.07f)
                        )
                    }
                    drawRoundRect(
                        colors.accent,
                        at(0.24f, 0.42f),
                        Size(unit * 0.61f, unit * 0.54f),
                        CornerRadius(unit * 0.2f)
                    )
                    rotate(-38f, at(0.16f, 0.62f)) {
                        drawRoundRect(
                            colors.accent,
                            at(0.04f, 0.5f),
                            Size(unit * 0.32f, unit * 0.13f),
                            CornerRadius(unit * 0.07f)
                        )
                    }
                }
                val wave = Stroke(unit * 0.08f, cap = StrokeCap.Round)
                val swing = Size(unit * 0.34f, unit * 0.34f)
                drawArc(colors.accent, -75f, 75f, false, at(0.61f, 0.07f), swing, style = wave)
                drawArc(colors.accent, 105f, 75f, false, at(0.03f, 0.61f), swing, style = wave)
            }

            StatusForm.QUESTION -> {
                drawRoundRect(
                    colors.accent,
                    at(0.02f, 0.06f),
                    Size(unit * 0.96f, unit * 0.74f),
                    CornerRadius(unit * 0.26f)
                )
                val tail = Path().apply {
                    moveTo(origin.x + unit * 0.22f, origin.y + unit * 0.7f)
                    lineTo(origin.x + unit * 0.2f, origin.y + unit * 0.98f)
                    lineTo(origin.x + unit * 0.46f, origin.y + unit * 0.74f)
                    close()
                }
                drawPath(tail, colors.accent)
                val mark = Path().apply {
                    moveTo(origin.x + unit * 0.38f, origin.y + unit * 0.32f)
                    cubicTo(
                        origin.x + unit * 0.38f,
                        origin.y + unit * 0.18f,
                        origin.x + unit * 0.62f,
                        origin.y + unit * 0.18f,
                        origin.x + unit * 0.62f,
                        origin.y + unit * 0.32f
                    )
                    cubicTo(
                        origin.x + unit * 0.62f,
                        origin.y + unit * 0.42f,
                        origin.x + unit * 0.5f,
                        origin.y + unit * 0.42f,
                        origin.x + unit * 0.5f,
                        origin.y + unit * 0.52f
                    )
                }
                drawPath(mark, colors.onAccent, style = Stroke(unit * 0.09f, cap = StrokeCap.Round))
                drawCircle(colors.onAccent, radius = unit * 0.055f, center = at(0.5f, 0.66f))
            }

            StatusForm.KEY -> {
                drawCircle(colors.accent, radius = unit * 0.24f, center = at(0.3f, 0.5f), style = Stroke(unit * 0.12f))
                drawRect(colors.accent, at(0.5f, 0.44f), Size(unit * 0.46f, unit * 0.12f))
                drawRect(colors.accent, at(0.78f, 0.5f), Size(unit * 0.1f, unit * 0.2f))
                drawRect(colors.accent, at(0.64f, 0.5f), Size(unit * 0.08f, unit * 0.16f))
            }

            StatusForm.DONE -> {
                val check = Path().apply {
                    moveTo(origin.x + unit * 0.19f, origin.y + unit * 0.53f)
                    lineTo(origin.x + unit * 0.4f, origin.y + unit * 0.73f)
                    lineTo(origin.x + unit * 0.81f, origin.y + unit * 0.28f)
                }
                drawPath(
                    check,
                    colors.ready,
                    style = Stroke(unit * 0.17f, cap = StrokeCap.Round, join = StrokeJoin.Round)
                )
            }

            StatusForm.FAILED -> {
                val triangle = Path().apply {
                    moveTo(origin.x + unit * 0.5f, origin.y + unit * 0.06f)
                    lineTo(origin.x + unit * 0.97f, origin.y + unit * 0.9f)
                    lineTo(origin.x + unit * 0.03f, origin.y + unit * 0.9f)
                    close()
                }
                drawPath(triangle, colors.caution, style = Stroke(unit * 0.1f, join = StrokeJoin.Round))
                drawPath(triangle, colors.caution)
                drawRect(colors.onAccent, at(0.455f, 0.34f), Size(unit * 0.09f, unit * 0.3f))
                drawCircle(colors.onAccent, radius = unit * 0.055f, center = at(0.5f, 0.76f))
            }
        }
    }
}

@Composable
fun Glyph(@DrawableRes id: Int, tint: Color, size: Dp, modifier: Modifier = Modifier) {
    Icon(painterResource(id), contentDescription = null, tint = tint, modifier = modifier.size(size))
}
