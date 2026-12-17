package com.kodosi.mobile.canvas

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.sessions.RuntimeSession
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AgentMark
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ButtonSize
import com.kodosi.mobile.ui.DosiFace
import com.kodosi.mobile.ui.DosiMood
import com.kodosi.mobile.ui.ErrorNote
import com.kodosi.mobile.ui.KodosiButton
import com.kodosi.mobile.ui.KodosiTextButton
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.bezel
import kotlinx.coroutines.delay

@Composable
internal fun WindowControls(model: AppModel, session: RuntimeSession, microphoneBusy: Boolean = false) {
    if (!session.hasDesktopRun) return
    val control = model.canvas.desktop(session)
    val failure by control.failure.collectAsStateWithLifecycle()
    val current by control.state.collectAsStateWithLifecycle()
    val watching by control.watching.collectAsStateWithLifecycle()
    val host = session.hostName ?: stringResource(R.string.remote_computer)
    if (!watching) failure?.let { WindowFailure(it, control) }
    val state = current ?: return
    val run = state.run ?: return
    if (!watching) {
        WindowActions(model, session, control, state, microphoneBusy)
        return
    }
    Dialog(control::hide, DialogProperties(usePlatformDefaultWidth = false)) {
        val feed = remember(session.id, run) { model.video.window(session.id, run) }
        Column(Modifier.fillMaxSize().background(KodosiTheme.colors.surface).imePadding()) {
            WindowActions(model, session, control, state, microphoneBusy, feed)
            failure?.let { WindowFailure(it, control) }
            ScreenView(model, session.id, state.computer?.name ?: host, state.watchable, !session.isConnected, state)
        }
    }
}

@Composable
private fun WindowFailure(message: String, control: DesktopControl) {
    if (control.needsState) {
        ErrorNote(message) {
            KodosiTextButton(onClick = control::retryState) { Text(stringResource(R.string.try_again)) }
        }
    } else {
        Text(message, style = KodosiType.footnote, color = KodosiTheme.colors.caution)
    }
}

@Composable
private fun WindowActions(
    model: AppModel,
    session: RuntimeSession,
    control: DesktopControl,
    state: DesktopState,
    microphoneBusy: Boolean,
    feed: ScreenFeed? = null
) {
    val changing by control.changing.collectAsStateWithLifecycle()
    val takeover by control.takeover.collectAsStateWithLifecycle()
    val active = takeover
    if (active != null && feed != null) {
        TakeoverBar(model, control, active, feed, microphoneBusy)
        return
    }
    Row(
        Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (feed != null) ActionIcon(AppSymbol.CLOSE, R.string.close, control::hide)
        if (state.phase == "human" || state.phase == "live") {
            AppIcon(AppSymbol.PERSON, Modifier.size(18.dp), tint = KodosiTheme.colors.inkMuted)
        } else {
            DesktopMark(session)
        }
        Column(Modifier.weight(1f)) {
            Text(
                listOfNotNull(state.computer?.name, state.window ?: session.name).joinToString(" · "),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            val label = when (state.phase) {
                "live", "human" -> if (state.mine) {
                    stringResource(R.string.you)
                } else {
                    state.driver ?: stringResource(R.string.control_other)
                }

                "paused" -> stringResource(
                    if (state.result == "obstructed") R.string.control_covered else R.string.control_paused
                )

                else -> stringResource(activity(state) ?: R.string.checking_wake)
            }
            Text(label, style = KodosiType.footnote, color = KodosiTheme.colors.inkMuted, maxLines = 2)
        }
        if (feed == null) {
            if (state.mayWatch) {
                KodosiButton(stringResource(R.string.control_watch), control::watch, size = ButtonSize.SMALL)
            }
        } else {
            val live by feed.live.collectAsStateWithLifecycle()
            if (state.phase != "live" && state.inputGeneration != null) {
                TakeoverKey(session, control, state, live && !changing)
            }
        }
        if (state.canResume) {
            KodosiButton(
                stringResource(R.string.control_resume),
                control::resume,
                size = ButtonSize.SMALL,
                enabled = !changing
            )
        }
        ActionIcon(AppSymbol.STOP, R.string.control_stop, control::stop)
    }
}

private fun activity(state: DesktopState): Int? = when (state.result) {
    "verified" -> R.string.verified

    "unchanged" -> R.string.control_already

    "sent" -> R.string.control_sent

    "observed" -> R.string.control_read

    "not_observed", "outcome_unknown", "refused", "stale_view", "unsupported", "busy" -> R.string.control_uncertain

    else -> when (state.activity) {
        "inspect" -> R.string.control_reading
        "wait" -> R.string.checking_wake
        "type" -> R.string.control_typing
        "point" -> R.string.control_pointing
        "click" -> R.string.control_clicking
        "drag" -> R.string.control_dragging
        "scroll" -> R.string.control_scrolling
        "set", "press" -> R.string.working
        else -> null
    }
}

@Composable
private fun DesktopMark(session: RuntimeSession) {
    if (session.dosi) {
        DosiFace(
            DosiMood.RESTING,
            18.dp,
            still = true
        )
    } else {
        AgentMark(session.agent, 18.dp, account = session.programAccount)
    }
}

@Composable
internal fun WindowPointer(
    session: RuntimeSession,
    marker: DesktopState.Marker,
    placement: Placement,
    area: IntSize,
    directed: Boolean
) {
    var visible by remember(marker.step) { mutableStateOf(true) }
    LaunchedEffect(marker.step) {
        if (marker.action != "point") {
            delay(1600)
            visible = false
        }
    }
    if (!visible) return
    val colors = KodosiTheme.colors
    val x = placement.sourceWidth / 10000
    val y = placement.sourceHeight / 10000
    val rect = placement.viewRect(
        FrameRegion(marker.x * x, marker.y * y, marker.width * x, marker.height * y),
        area.width.toFloat(),
        area.height.toFloat()
    )
    val pointing = marker.action == "point"
    CanvasPointer(
        Rect(rect.x, rect.y, rect.x + rect.width, rect.y + rect.height),
        area,
        pointing = pointing,
        clicks = if (marker.action == "click" || marker.action == "set") marker.step else 0,
        verified = marker.verified
    ) {
        if (directed) return@CanvasPointer
        val caption = marker.note != null || marker.verified
        Row(
            Modifier.widthIn(max = 212.dp)
                .then(
                    if (caption) {
                        Modifier.bezel(colors, RoundedCornerShape(8.dp), colors.lifted, quiet = true)
                    } else {
                        Modifier
                    }
                )
                .padding(3.dp).padding(end = if (caption) 5.dp else 0.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(5.dp)
        ) {
            DesktopMark(session)
            if (marker.note != null) {
                Text(marker.note, style = KodosiType.footnote, maxLines = 3, overflow = TextOverflow.Ellipsis)
            } else if (marker.verified) {
                AppIcon(AppSymbol.CHECK, Modifier.size(12.dp), tint = colors.ready)
            }
        }
    }
}
