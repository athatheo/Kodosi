package com.kodosi.mobile.ui

import android.content.ContentResolver
import android.content.res.Configuration
import android.net.Uri
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.content.consume
import androidx.compose.foundation.content.contentReceiver
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R

class ComposerAttachments(
    val sendable: Boolean,
    val ready: Boolean,
    val paste: (List<Uri>) -> Unit,
    val key: @Composable () -> Unit,
    val attached: @Composable () -> Unit
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun compactIme(): Boolean {
    val window = LocalConfiguration.current
    return WindowInsets.isImeVisible && window.orientation == Configuration.ORIENTATION_LANDSCAPE &&
        window.smallestScreenWidthDp < 600
}

@Composable
fun MessageComposer(
    draft: TextFieldState,
    busy: Boolean,
    send: (() -> Unit)?,
    enabled: Boolean = true,
    focusRequester: FocusRequester? = null,
    placeholder: String = stringResource(R.string.write_message),
    stop: (() -> Unit)? = null,
    talk: (() -> Unit)? = null,
    attachments: ComposerAttachments? = null,
    interaction: MutableInteractionSource = remember { MutableInteractionSource() },
    facts: (@Composable () -> Unit)? = null,
    leading: (@Composable () -> Unit)? = null
) {
    val colors = KodosiTheme.colors
    val compact = compactIme()
    val oneRow = facts == null || compact
    val focused by interaction.collectIsFocusedAsState()
    val shape = RoundedCornerShape(20.dp)
    val paste = attachments?.paste?.takeIf { enabled && !busy }
    val field: @Composable (Modifier, PaddingValues) -> Unit = { modifier, padding ->
        BasicTextField(
            draft,
            lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = if (compact) 2 else 6),
            interactionSource = interaction,
            textStyle = KodosiType.body.copy(color = if (enabled) colors.ink else colors.inkFaint),
            cursorBrush = SolidColor(colors.accent),
            modifier = modifier
                .then(if (focusRequester != null) Modifier.focusRequester(focusRequester) else Modifier)
                .then(if (paste != null) Modifier.pastedFiles(paste) else Modifier)
                .padding(padding).semantics { contentDescription = placeholder },
            enabled = enabled,
            decorator = { input ->
                Box {
                    if (draft.text.isEmpty()) {
                        Text(
                            placeholder,
                            style = KodosiType.body,
                            color = colors.inkMuted,
                            maxLines = if (compact) 1 else Int.MAX_VALUE
                        )
                    }
                    input()
                }
            }
        )
    }
    val keys: @Composable () -> Unit = {
        val fading = fade<Float>()
        val popping = snappy<Float>()
        val empty by remember(draft, attachments) {
            derivedStateOf { draft.text.isBlank() && attachments?.sendable != true }
        }
        val mode = when {
            stop != null && empty -> TrailingKey.STOP
            !empty || talk == null -> TrailingKey.SEND
            else -> TrailingKey.NONE
        }
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
            if (talk != null) {
                KodosiQuietKey(AppSymbol.MIC, stringResource(R.string.talk), {
                    talk.invoke()
                }, enabled = enabled)
            }
            if (mode != TrailingKey.NONE) {
                AnimatedContent(
                    mode,
                    transitionSpec = {
                        (fadeIn(fading) + scaleIn(popping, initialScale = 0.9f)) togetherWith
                            (fadeOut(fading) + scaleOut(popping, targetScale = 0.9f))
                    },
                    label = "composer key"
                ) { key ->
                    when (key) {
                        TrailingKey.STOP -> if (stop != null) KodosiStopKey(stop)

                        TrailingKey.SEND -> KodosiSendKey(
                            enabled && send != null && !busy && !empty && attachments?.ready != false,
                            busy
                        ) { send?.invoke() }

                        TrailingKey.NONE -> Unit
                    }
                }
            }
        }
    }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = if (compact) 2.dp else 10.dp)
            .raised(
                colors,
                shape,
                fill = colors.lifted,
                elevation = if (focused) Elevation.LIFTED else Elevation.RESTING
            )
            .padding(horizontal = 5.dp, vertical = if (compact) 2.dp else 5.dp)
    ) {
        attachments?.attached?.invoke()
        Row(
            verticalAlignment = if (compact) Alignment.CenterVertically else Alignment.Bottom,
            horizontalArrangement = Arrangement.spacedBy(2.dp)
        ) {
            if (oneRow) {
                if (leading == null) attachments?.key?.invoke() else leading()
            }
            val padding = when {
                compact -> PaddingValues(horizontal = 8.dp)
                oneRow -> PaddingValues(horizontal = 8.dp, vertical = 11.dp)
                else -> PaddingValues(start = 12.dp, end = 12.dp, top = 10.dp)
            }
            field(Modifier.weight(1f), padding)
            if (oneRow) {
                if (leading != null) attachments?.key?.invoke()
                keys()
            }
        }
        if (!oneRow) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                attachments?.key?.invoke()
                Box(Modifier.weight(1f)) { facts() }
                keys()
            }
        }
    }
}

private enum class TrailingKey { SEND, STOP, NONE }

@OptIn(ExperimentalFoundationApi::class)
private fun Modifier.pastedFiles(paste: (List<Uri>) -> Unit): Modifier = contentReceiver { content ->
    val files = mutableListOf<Uri>()
    val rest = content.consume { item ->
        val uri = item.uri?.takeIf { it.scheme == ContentResolver.SCHEME_CONTENT } ?: return@consume false
        files += uri
        true
    }
    if (files.isNotEmpty()) paste(files)
    rest
}
