package com.kodosi.mobile.canvas

import android.Manifest
import android.speech.SpeechRecognizer
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiField
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiSendKey
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.LocalPowerSaving
import com.kodosi.mobile.ui.WorkingLight
import com.kodosi.mobile.ui.reducedMotion
import com.kodosi.mobile.ui.rememberRuntimePermission
import com.kodosi.mobile.ui.snappy
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

@Composable
private fun TakeoverMark(live: Takeover) {
    val colors = KodosiTheme.colors
    val still = reducedMotion() || colors.paper || LocalPowerSaving.current
    val scale by animateFloatAsState(
        when {
            still -> 1f
            live.checking -> 0.94f
            live.listening -> 1f + 0.12f * live.level
            else -> 1f
        },
        snappy(),
        label = "Takeover activity"
    )
    Box(Modifier.size(30.dp), contentAlignment = Alignment.Center) {
        Image(
            painterResource(R.drawable.kodosi_mark),
            contentDescription = null,
            modifier = Modifier.size(20.dp).graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
        )
        if (live.checking) WorkingLight(colors, 30.dp, Modifier.matchParentSize())
    }
}

@Composable
internal fun TakeoverKey(session: RuntimeSession, control: DesktopControl, state: DesktopState, enabled: Boolean) {
    if (session.program != "copilot" && !session.dosi) return
    val ready by control.decisions.collectAsStateWithLifecycle()
    LaunchedEffect(control, session.program, session.programAccount) { control.liveReady() }
    if (!ready) return
    var menu by remember { mutableStateOf(false) }
    Box {
        ActionIcon(AppSymbol.WINDOW, R.string.takeover, { menu = true }, enabled = enabled)
        KodosiMenu(menu, { menu = false }) {
            KodosiMenuItem(text = {
                Column(Modifier.widthIn(max = 260.dp)) {
                    Text(stringResource(R.string.takeover_opt_in))
                    Text(
                        stringResource(R.string.takeover_disclosure),
                        style = KodosiType.footnote,
                        color = KodosiTheme.colors.inkMuted
                    )
                }
            }, onClick = {
                menu = false
                control.startTakeover(state)
            })
        }
    }
}

@Composable
internal fun TakeoverBar(
    model: AppModel,
    control: DesktopControl,
    active: LiveTurn,
    feed: ScreenFeed,
    microphoneBusy: Boolean
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val live = remember(active, feed) { Takeover(context, model, control, active, feed, scope) }
    val draft = rememberTextFieldState()
    val hasWords = draft.text.isNotBlank()
    LaunchedEffect(live, hasWords) { if (hasWords) live.editing() }
    val send = {
        live.submit(draft.text.toString())
        draft.setTextAndPlaceCursorAtEnd("")
    }
    var requested by remember(active) { mutableStateOf(false) }
    var microphone by remember(active) { mutableStateOf(false) }
    val denied = stringResource(R.string.talk_allow_microphone)
    val permission = rememberRuntimePermission(Manifest.permission.RECORD_AUDIO, model.preferences) { granted ->
        if (requested) {
            requested = false
            microphone = granted && !model.lock.locked.value
            if (!granted) model.notify(denied)
        }
    }
    DisposableEffect(live) { onDispose { live.end() } }
    LifecycleResumeEffect(live, microphone, microphoneBusy) {
        val job = if (microphone && !microphoneBusy) {
            scope.launch {
                withTimeoutOrNull(5_000L) { feed.live.first { it } }
                live.listen()
                microphone = false
            }
        } else {
            null
        }
        onPauseOrDispose {
            job?.cancel()
            live.mute()
            if (job != null) microphone = false
        }
    }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        TakeoverMark(live)
        Column(Modifier.weight(1f)) {
            if (!microphone) {
                KodosiField(
                    draft,
                    Modifier.fillMaxWidth(),
                    placeholder = stringResource(R.string.takeover_prompt),
                    compact = true,
                    lineLimits = TextFieldLineLimits.SingleLine,
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    onKeyboardAction = { send() }
                )
            }
            if (live.status.isNotEmpty() || microphone) {
                Text(
                    live.status.ifEmpty { stringResource(R.string.talk_listening) },
                    style = if (microphone) KodosiType.body else KodosiType.footnote,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        if (!microphone && hasWords) {
            KodosiSendKey(true, false, send)
        } else if (live.checking) {
            ActionIcon(AppSymbol.STOP, R.string.cancel, live::cancel)
        }
        if (!microphoneBusy && remember(context) { SpeechRecognizer.isOnDeviceRecognitionAvailable(context) }) {
            ActionIcon(AppSymbol.MIC, if (microphone) R.string.talk_stop else R.string.talk, {
                if (microphone) {
                    microphone = false
                } else {
                    requested = true
                    permission.request()
                }
            }, enabled = !requested, solid = microphone)
        }
        ActionIcon(AppSymbol.CLOSE, R.string.close, control::closeTakeover)
    }
}
