package com.kodosi.mobile.dosi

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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.chat.VoiceLevel
import com.kodosi.mobile.ui.DosiFace
import com.kodosi.mobile.ui.DosiMood
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiStopKey
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.raised

private const val LINES = 3

@Composable
internal fun DosiTalkBar(
    shown: DosiTalk.Shown?,
    level: () -> Float,
    thinking: DosiMood,
    soniox: Boolean,
    end: () -> Unit
) {
    val colors = KodosiTheme.colors
    val mood = when (shown?.phase) {
        null -> DosiMood.RESTING
        DosiTalk.Turn.LISTENING -> DosiMood.LISTENING
        DosiTalk.Turn.THINKING -> thinking
        DosiTalk.Turn.SPEAKING -> DosiMood.TALKING
    }
    val listens = shown == null || shown.phase == DosiTalk.Turn.LISTENING
    val said = when (shown?.phase) {
        DosiTalk.Turn.LISTENING -> shown.words.takeUnless { shown.heard }
        DosiTalk.Turn.SPEAKING -> shown.saying
        DosiTalk.Turn.THINKING, null -> null
    }?.takeIf { it.isNotEmpty() }
    Row(
        Modifier.fillMaxWidth().padding(10.dp)
            .raised(colors, RoundedCornerShape(20.dp), fill = colors.lifted, elevation = Elevation.LIFTED)
            .padding(5.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Box(Modifier.size(44.dp), Alignment.Center) { DosiFace(mood, 24.dp) }
        Row(
            Modifier.weight(1f).padding(start = 4.dp, end = 8.dp)
                .semantics(mergeDescendants = true) { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically
        ) {
            if (listens) VoiceLevel(live = shown != null, level = level, Modifier.padding(end = 8.dp))
            if (said != null && listens) {
                val lines = with(LocalDensity.current) { (KodosiType.body.lineHeight * LINES).toDp() }
                Text(
                    said,
                    style = KodosiType.body,
                    color = colors.ink,
                    modifier = Modifier.heightIn(max = lines)
                        .verticalScroll(rememberScrollState(), reverseScrolling = true)
                )
            } else {
                Text(
                    said ?: stringResource(
                        when (shown?.phase) {
                            null -> R.string.talk_getting_ready
                            DosiTalk.Turn.LISTENING -> R.string.talk_listening
                            DosiTalk.Turn.THINKING, DosiTalk.Turn.SPEAKING -> R.string.thinking
                        }
                    ),
                    style = KodosiType.body,
                    color = if (said != null) colors.ink else colors.inkMuted,
                    maxLines = LINES,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        if (soniox) Text("Soniox", style = KodosiType.footnote, color = colors.inkMuted)
        KodosiStopKey(end, stringResource(R.string.talk_stop), colors.accent)
    }
}
