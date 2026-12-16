package com.kodosi.mobile.chat

import android.os.SystemClock
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathMeasure
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiSendKey
import com.kodosi.mobile.ui.KodosiStopKey
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.delay

private const val RING_DELAY_MILLIS = 800L

private const val RING_STEP_MILLIS = 33L

@Composable
internal fun TalkBar(
    talk: ChatTalk,
    asking: Boolean,
    canWrite: Boolean,
    typed: Boolean,
    stop: () -> Unit,
    sendTyped: () -> Unit
) {
    val colors = KodosiTheme.colors
    val heard = !talk.words.isEmpty
    val sendable = (heard || typed) && canWrite
    val waiting = talk.sendAsked != null
    Row(
        Modifier.fillMaxWidth().padding(10.dp)
            .raised(colors, RoundedCornerShape(20.dp), fill = colors.lifted, elevation = Elevation.LIFTED)
            .padding(5.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Row(
            Modifier.weight(1f).padding(start = 12.dp)
                .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically
        ) {
            VoiceLevel(talk.listening, { talk.level })
            Text(
                stringResource(
                    when {
                        asking && sendable -> R.string.talk_tap_send
                        talk.listening -> R.string.talk_listening
                        else -> R.string.talk_getting_ready
                    }
                ),
                style = KodosiType.body,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 8.dp)
            )
        }
        if (talk.usingSoniox) {
            Text("Soniox", Modifier.padding(horizontal = 6.dp), style = KodosiType.footnote, color = colors.inkMuted)
        }
        KodosiStopKey(stop, stringResource(R.string.talk_stop), colors.accent)
        Box(contentAlignment = Alignment.Center) {
            KodosiSendKey(sendable, working = waiting, onClick = if (heard) talk::send else sendTyped)
            PauseRing(talk.takeIf { heard && canWrite && !waiting && !asking })
        }
    }
}

private val VoiceBars = floatArrayOf(0.55f, 0.85f, 1f, 0.75f, 0.5f)

@Composable
internal fun VoiceLevel(live: Boolean, level: () -> Float, modifier: Modifier = Modifier) {
    val colors = KodosiTheme.colors
    val level by animateFloatAsState(
        when {
            !live -> 0f
            KodosiTheme.colors.paper -> 0.5f
            else -> level()
        },
        snappy(),
        label = "voice level"
    )
    Canvas(modifier.size(width = 22.dp, height = 18.dp)) {
        val bar = 2.5.dp.toPx()
        val gap = (size.width - VoiceBars.size * bar) / (VoiceBars.size - 1)
        VoiceBars.forEachIndexed { index, reach ->
            val height = 3.dp.toPx() + 13.dp.toPx() * level * reach
            drawRoundRect(
                if (live) colors.ink else colors.inkFaint,
                topLeft = Offset(index * (bar + gap), (size.height - height) / 2),
                size = Size(bar, height),
                cornerRadius = CornerRadius(bar / 2)
            )
        }
    }
}

@Composable
private fun PauseRing(talk: ChatTalk?) {
    val colors = KodosiTheme.colors
    val reduced = reducedMotion()
    val since = talk?.quietSince
    var filled by remember { mutableFloatStateOf(0f) }
    LaunchedEffect(since, reduced) {
        filled = 0f
        if (since == null) return@LaunchedEffect
        while (filled < 1f) {
            val quiet = SystemClock.uptimeMillis() - since - RING_DELAY_MILLIS
            if (quiet < 0) {
                delay(-quiet)
                continue
            }
            filled = if (reduced) {
                1f
            } else {
                (quiet.toFloat() / (TalkTurn.PAUSE_MILLIS - RING_DELAY_MILLIS)).coerceAtMost(1f)
            }
            delay(RING_STEP_MILLIS)
        }
    }
    Box(
        Modifier.size(38.dp).drawWithCache {
            val line = Stroke(2.dp.toPx(), cap = StrokeCap.Round)
            val inset = line.width / 2
            val radius = 13.dp.toPx()
            val track = Path().apply {
                addRoundRect(
                    RoundRect(
                        rect = Rect(Offset(inset, inset), Size(size.width - line.width, size.height - line.width)),
                        cornerRadius = CornerRadius(radius, radius)
                    )
                )
            }
            val segment = Path()
            val measure = PathMeasure().apply { setPath(track, false) }
            onDrawBehind {
                if (filled <= 0f) return@onDrawBehind
                segment.reset()
                measure.getSegment(0f, measure.length * filled.coerceIn(0f, 1f), segment, true)
                drawPath(segment, color = colors.accent, style = line)
            }
        }
    )
}

@Composable
internal fun TalkBubble(talk: ChatTalk, typed: String, type: () -> Unit) {
    val before = typed.trim()
    val shown = (before to talk.words).takeIf { talk.on && (before.isNotEmpty() || !talk.words.isEmpty) }
    val leaving = remember { mutableStateOf("" to HeardWords()) }
    SideEffect { if (shown != null) leaving.value = shown }
    Unfolding(shown != null) { (shown ?: leaving.value).let { (before, words) -> HeardBubble(before, words, type) } }
}

@Composable
private fun HeardBubble(typed: String, words: HeardWords, type: () -> Unit) {
    val colors = KodosiTheme.colors
    val label = stringResource(R.string.talk_unsent)
    val message = joinedWords(typed, words.message)
    val settled = message.length - (words.message.length - words.settled.length)
    val text = buildAnnotatedString {
        append(message)
        addStyle(SpanStyle(color = colors.ink), 0, settled)
        addStyle(SpanStyle(color = colors.inkFaint), settled, message.length)
    }
    Row(
        Modifier.fillMaxWidth().padding(start = 48.dp, end = 10.dp, top = 2.dp, bottom = 2.dp),
        horizontalArrangement = Arrangement.End
    ) {
        Text(
            text,
            style = KodosiType.body,
            color = colors.ink,
            modifier = Modifier
                .raised(colors, MineShape, fill = colors.lifted)
                .clip(MineShape)
                .clickable(
                    onClickLabel = stringResource(R.string.talk_type_instead),
                    role = Role.Button,
                    onClick = type
                )
                .semantics {
                    contentDescription = label
                    stateDescription = message
                }
                .heightIn(max = 168.dp)
                .verticalScroll(rememberScrollState(), reverseScrolling = true)
                .padding(horizontal = 12.dp, vertical = 8.dp)
        )
    }
}

@Composable
internal fun TalkNoteLine(note: TalkNote?, startTalk: TalkStart, dismiss: () -> Unit) {
    val leaving = remember { mutableStateOf(note) }
    SideEffect { if (note != null) leaving.value = note }
    LaunchedEffect(note, startTalk.microphone.granted) {
        if (note == TalkNote.MICROPHONE && startTalk.microphone.granted) dismiss()
    }
    Unfolding(note != null) { (note ?: leaving.value)?.let { NoteLine(it, startTalk, dismiss) } }
}

@Composable
private fun NoteLine(note: TalkNote, startTalk: TalkStart, dismiss: () -> Unit) {
    val colors = KodosiTheme.colors
    val explain = note == TalkNote.MICROPHONE && startTalk.microphone.shouldExplain
    val words = when (note) {
        TalkNote.MICROPHONE -> if (explain) R.string.talk_microphone_rationale else R.string.talk_allow_microphone
        TalkNote.UNAVAILABLE -> R.string.talk_unavailable
        TalkNote.FAILED -> R.string.talk_failed
    }
    Row(
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 4.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically
    ) {
        Text(
            stringResource(words),
            style = KodosiType.footnote,
            color = colors.inkMuted,
            modifier = Modifier.weight(1f)
        )
        if (note == TalkNote.MICROPHONE) {
            KodosiTextButton(onClick = {
                dismiss()
                if (explain) {
                    startTalk()
                } else {
                    startTalk.microphone.openSettings()
                }
            }) { Text(stringResource(if (explain) R.string.permission_allow else R.string.open_settings)) }
        }
        ActionIcon(AppSymbol.CLOSE, R.string.close, dismiss, face = 24.dp)
    }
}
