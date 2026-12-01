package com.kodosi.mobile.ui

import android.net.Uri
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.expandHorizontally
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.shrinkHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.content.MediaType
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.content.hasMediaType
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R

/**
 * The pictures of a composer's next message: [key] adds them, [attached] shows them above the words,
 * and [paste] takes the pictures that the person pastes into the field or that the keyboard gives it.
 * With [sendable] pictures, Send sends the message without words, and Send waits until the message is [ready].
 */
class ComposerPictures(
    val sendable: Boolean,
    val ready: Boolean,
    val paste: (List<Uri>) -> Unit,
    val key: @Composable () -> Unit,
    val attached: @Composable () -> Unit
)

/**
 * With [facts], the composer has two rows: the words, and under them a row of keys that starts
 * with the facts and ends with what sends the message.
 */
@Composable
fun MessageComposer(
    draft: TextFieldState,
    busy: Boolean,
    send: () -> Unit,
    enabled: Boolean = true,
    focusRequester: FocusRequester? = null,
    placeholder: String = stringResource(R.string.write_message),
    stop: (() -> Unit)? = null,
    talk: (() -> Unit)? = null,
    pictures: ComposerPictures? = null,
    facts: (@Composable () -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val interaction = remember { MutableInteractionSource() }
    val focused by interaction.collectIsFocusedAsState()
    val shape = RoundedCornerShape(20.dp)
    val field: @Composable (Modifier, PaddingValues) -> Unit = { modifier, padding ->
        BasicTextField(
            draft,
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = 6),
            interactionSource = interaction,
            textStyle = KodosiType.body.copy(color = if (enabled) colors.ink else colors.inkFaint),
            cursorBrush = SolidColor(colors.accent),
            modifier = modifier
                .then(if (focusRequester != null) Modifier.focusRequester(focusRequester) else Modifier)
                .then(if (pictures != null) Modifier.pastedPictures(pictures.paste) else Modifier)
                .padding(padding).semantics { contentDescription = placeholder },
            enabled = enabled,
            decorator = { input ->
                Box {
                    if (draft.text.isEmpty()) Text(placeholder, style = KodosiType.body, color = colors.inkMuted)
                    input()
                }
            }
        )
    }
    val keys: @Composable () -> Unit = {
        val fading = fade<Float>()
        val popping = snappy<Float>()
        val empty = draft.text.isBlank() && pictures?.sendable != true
        Row {
            AnimatedVisibility(
                talk != null,
                enter = fadeIn(fading) + scaleIn(popping, initialScale = 0.9f) + expandHorizontally(fade()),
                exit = fadeOut(fading) + scaleOut(popping, targetScale = 0.9f) + shrinkHorizontally(fade()),
                label = "talk key"
            ) {
                KodosiQuietKey(AppSymbol.MIC, stringResource(R.string.talk), { talk?.invoke() }, enabled = enabled)
            }
            AnimatedContent(
                if (stop != null && empty) TrailingKey.STOP else TrailingKey.SEND,
                transitionSpec = {
                    (fadeIn(fading) + scaleIn(popping, initialScale = 0.9f)) togetherWith
                        (fadeOut(fading) + scaleOut(popping, targetScale = 0.9f))
                },
                label = "composer key"
            ) { key ->
                if (key == TrailingKey.STOP && stop != null) {
                    KodosiStopKey(stop)
                } else {
                    KodosiSendKey(enabled && !busy && !empty && pictures?.ready != false, busy, send)
                }
            }
        }
    }
    Column(
        Modifier.fillMaxWidth().padding(10.dp)
            .raised(
                colors,
                shape,
                fill = colors.lifted,
                elevation = if (focused) Elevation.LIFTED else Elevation.RESTING
            )
            .padding(5.dp)
    ) {
        pictures?.attached?.invoke()
        if (facts == null) {
            Row(verticalAlignment = Alignment.Bottom, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                pictures?.key?.invoke()
                field(Modifier.weight(1f), PaddingValues(horizontal = 12.dp, vertical = 11.dp))
                keys()
            }
        } else {
            field(Modifier.fillMaxWidth(), PaddingValues(start = 12.dp, end = 12.dp, top = 10.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.weight(1f)) { facts() }
                pictures?.key?.invoke()
                keys()
            }
        }
    }
}

/** The key after the talk key: the stop key while the agent works and the message is empty, else Send. */
private enum class TrailingKey { SEND, STOP }

@OptIn(ExperimentalFoundationApi::class)
private fun Modifier.pastedPictures(paste: (List<Uri>) -> Unit): Modifier = contentReceiver { content ->
    if (!content.hasMediaType(MediaType.Image)) return@contentReceiver content
    val pictures = mutableListOf<Uri>()
    val rest = content.consume { item ->
        val uri = item.uri ?: return@consume false
        pictures += uri
        true
    }
    if (pictures.isNotEmpty()) paste(pictures)
    rest
}
