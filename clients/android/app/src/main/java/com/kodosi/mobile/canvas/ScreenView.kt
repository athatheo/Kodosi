package com.kodosi.mobile.canvas

import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AppModel
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.ActionIcon
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.DarkColors
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.ReconnectingNotice
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.well
import kotlin.math.roundToInt

@Composable
fun ScreenView(
    model: AppModel,
    session: String,
    computer: String,
    shared: Boolean,
    offline: Boolean,
    desktop: DesktopState? = null
) {
    val run = desktop?.run
    val feed = remember(session, run) {
        if (run == null) model.video.screen(session) else model.video.window(session, run)
    }
    val picture by feed.picture.collectAsStateWithLifecycle()
    val live by feed.live.collectAsStateWithLifecycle()
    val pictureSize by feed.pictureSize.collectAsStateWithLifecycle()
    val region by feed.region.collectAsStateWithLifecycle()
    val failure by feed.failure.collectAsStateWithLifecycle()
    val undecodable by feed.undecodable.collectAsStateWithLifecycle()
    val access by feed.access.collectAsStateWithLifecycle()
    val away by feed.away.collectAsStateWithLifecycle()
    val control by feed.control.collectAsStateWithLifecycle()
    val zoom by feed.zoom.collectAsStateWithLifecycle()
    val placing by feed.placing.collectAsStateWithLifecycle()
    var view by remember(feed) { mutableStateOf<ScreenSurface?>(null) }
    var trackpad by remember(feed) { mutableStateOf(false) }
    var area by remember { mutableStateOf(IntSize.Zero) }
    DisposableEffect(feed, shared) {
        feed.share(shared)
        onDispose {}
    }
    LifecycleResumeEffect(feed) {
        feed.show(true)
        onPauseOrDispose { feed.show(false) }
    }
    if (desktop == null) CopiesToClipboard(feed)
    val generation by feed.generation.collectAsStateWithLifecycle()
    val marker by feed.windowMark.collectAsStateWithLifecycle()
    val following by feed.followsAgent.collectAsStateWithLifecycle()
    val density = LocalDensity.current.density
    val writer = desktop?.inputGeneration
    if (desktop != null) {
        LaunchedEffect(feed, marker, following, placing, area, density) {
            val mark = marker ?: return@LaunchedEffect
            feed.followMark(mark, area.width.toFloat(), area.height.toFloat(), density)
        }
        DisposableEffect(feed, writer) {
            feed.authorization = writer
            onDispose { feed.authorization = null }
        }
    }
    val shows = screenShows(
        shared,
        offline,
        away,
        recording = access?.screen != false,
        failed = failure != null || undecodable,
        live = live && picture,
        kept = picture
    )
    val controls =
        access?.input != false && (desktop == null || (writer != null && (generation == null || writer == generation)))
    val placement = remember(feed, zoom, placing, area, region, control) {
        feed.placement(area.width.toFloat(), area.height.toFloat())
    }
    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            if (desktop == null) ScreenSources(feed, Modifier.weight(1f, fill = false))
            if (desktop?.phase == "agent") {
                Text(
                    stringResource(R.string.control_follow),
                    Modifier.clip(CircleShape).well(KodosiTheme.colors, CircleShape)
                        .toggleable(following, enabled = live, role = Role.Switch) {
                            if (it) feed.followsAgent.value = true else feed.showWhole()
                        }.padding(horizontal = 10.dp, vertical = 12.dp),
                    color = if (following) KodosiTheme.colors.accent else KodosiTheme.colors.inkMuted,
                    maxLines = 1
                )
            }
            if (zoom.scale > 1f) ActionIcon(AppSymbol.SHRINK, R.string.screen_whole, feed::showWhole)
            Box(Modifier.weight(1f))
            if (controls) {
                val hint = stringResource(R.string.screen_trackpad_hint)
                Text(
                    stringResource(R.string.screen_trackpad),
                    Modifier.clip(CircleShape).well(KodosiTheme.colors, CircleShape)
                        .toggleable(trackpad, role = Role.Switch) { trackpad = it }
                        .semantics { contentDescription = hint }.padding(horizontal = 10.dp, vertical = 12.dp),
                    color = if (trackpad) KodosiTheme.colors.accent else KodosiTheme.colors.inkMuted,
                    maxLines = 1
                )
            }
            KeyboardButton(view, enabled = shows == ScreenShows.LIVE && controls)
        }
        if (desktop == null && !controls && (shows == ScreenShows.LIVE || shows == ScreenShows.RESTING)) {
            Text(
                stringResource(R.string.screen_uncontrolled, computer),
                Modifier.fillMaxWidth().padding(start = 12.dp, end = 12.dp, bottom = 6.dp),
                style = KodosiType.footnote,
                fontWeight = FontWeight.Medium,
                color = KodosiTheme.colors.caution
            )
        }
        Box(Modifier.weight(1f).fillMaxWidth().background(DarkColors.terminal).onSizeChanged { area = it }) {
            key(feed) {
                AndroidView(
                    factory = { ScreenSurface(it, feed).also { created -> view = created } },
                    update = {
                        it.interactive = shows == ScreenShows.LIVE && (desktop == null || controls)
                        it.place(placement, region, pictureSize)
                        it.rest(shows == ScreenShows.RESTING)
                        it.trackpad = trackpad && controls
                    },
                    modifier = Modifier.fillMaxSize()
                )
            }
            if (desktop != null && !controls) {
                Box(
                    Modifier.fillMaxSize().pointerInput(feed) {
                        detectTransformGestures { center, pan, scale, _ ->
                            feed.move(center, center + pan, scale, size.width.toFloat(), size.height.toFloat())
                        }
                    }
                )
            }
            val directed = desktop?.phase == "live"
            val point = marker?.takeIf { desktop?.phase == "agent" || directed }
            if (placement != null && point != null && shows == ScreenShows.LIVE) {
                model.canvasSession(session)?.let { WindowPointer(it, point, placement, area, directed) }
            } else if (((desktop == null && controls) || desktop?.phase == "human") && placement != null &&
                (shows == ScreenShows.LIVE || shows == ScreenShows.RESTING)
            ) {
                ScreenPointer(feed, placement, area)
            }
            if (desktop != null && desktop.phase != "human" && trackpad && controls && placement != null) {
                ScreenPointer(feed, placement, area, aimOnly = true)
            }
            KodosiTheme(dark = true) {
                val fading = fade<Float>()
                AnimatedContent(
                    shows,
                    Modifier.fillMaxSize(),
                    transitionSpec = { (fadeIn(fading) togetherWith fadeOut(fading)).using(null) },
                    contentKey = {
                        it.takeUnless { shown -> shown == ScreenShows.LIVE || shown == ScreenShows.RESTING }
                    },
                    label = "screen state"
                ) { shown ->
                    ScreenState(shown, computer, feed::retry)
                }
                ReconnectingNotice(
                    shows == ScreenShows.RESTING,
                    Modifier.align(Alignment.TopCenter).padding(top = 10.dp),
                    patience = RECONNECTING_PATIENCE
                )
            }
        }
    }
}

@Composable
private fun ScreenState(shows: ScreenShows, computer: String, retry: () -> Unit) {
    when (shows) {
        ScreenShows.SHARING_OFF -> VideoNote(AppSymbol.EYE_OFF, stringResource(R.string.screen_sharing_off, computer))

        ScreenShows.OFFLINE -> VideoNote(AppSymbol.OFFLINE, stringResource(R.string.computer_offline, computer))

        ScreenShows.LOCKED -> VideoNote(AppSymbol.LOCK, stringResource(R.string.screen_locked, computer))

        ScreenShows.ANOTHER_ACCOUNT -> VideoNote(
            AppSymbol.PERSON,
            stringResource(R.string.screen_another_account, computer)
        )

        ScreenShows.ASLEEP -> VideoNote(AppSymbol.ASLEEP, stringResource(R.string.screen_asleep, computer))

        ScreenShows.UNRECORDED -> VideoNote(
            AppSymbol.RECORDING,
            stringResource(R.string.screen_allow_recording, computer)
        )

        ScreenShows.CANT -> VideoNote(AppSymbol.WARNING, stringResource(R.string.screen_cant_show), retry)

        ScreenShows.OPENING -> FirstWait()

        ScreenShows.LIVE, ScreenShows.RESTING -> Unit
    }
}

@Composable
private fun ScreenSources(feed: ScreenFeed, modifier: Modifier) {
    val colors = KodosiTheme.colors
    val displays by feed.displays.collectAsStateWithLifecycle()
    val windows by feed.windows.collectAsStateWithLifecycle()
    val source by feed.source.collectAsStateWithLifecycle()
    var choosing by remember { mutableStateOf(false) }
    val mainDisplay = stringResource(R.string.screen_main_display)
    val numbered = displays.indices.map { index ->
        if (index == 0) mainDisplay else stringResource(R.string.screen_display, index + 1)
    }
    val shown = source
    val name = when (shown?.kind) {
        "display" -> numbered.getOrNull(displays.indexOfFirst { it.id == shown.id }) ?: mainDisplay

        "window" -> windows.firstOrNull { it.id == shown.id }?.let { it.title.ifBlank { it.app } }
            ?: stringResource(R.string.screen_window)

        else -> stringResource(R.string.screen)
    }
    val chooseLabel = stringResource(R.string.screen_choose)
    Box(modifier) {
        Row(
            Modifier.heightIn(min = 48.dp).widthIn(max = 280.dp).clip(CircleShape).well(colors, CircleShape)
                .clickable(role = Role.Button) { choosing = true }
                .semantics { contentDescription = chooseLabel }
                .padding(horizontal = 12.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            AppIcon(
                if (shown?.kind == "window") AppSymbol.WINDOW else AppSymbol.DISPLAY,
                Modifier.size(13.dp),
                tint = colors.inkMuted
            )
            Text(
                name,
                Modifier.weight(1f, fill = false),
                style = KodosiType.footnote,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            AppIcon(AppSymbol.CHEVRON_DOWN, Modifier.size(10.dp), tint = colors.inkFaint)
        }
        KodosiMenu(choosing, onDismissRequest = { choosing = false }) {
            displays.forEachIndexed { index, display ->
                KodosiMenuItem(text = { Text(numbered[index]) }, onClick = {
                    choosing = false
                    feed.show(ScreenFeed.Source("display", display.id))
                })
            }
            windows.forEach { window ->
                KodosiMenuItem(text = {
                    Text(
                        if (window.title.isBlank()) window.app else "${window.title} – ${window.app}",
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }, onClick = {
                    choosing = false
                    feed.show(ScreenFeed.Source("window", window.id))
                })
            }
        }
    }
}

@Composable
private fun ScreenPointer(feed: ScreenFeed, placement: Placement, area: IntSize, aimOnly: Boolean = false) {
    val pointer by feed.pointer.collectAsStateWithLifecycle()
    val aiming by feed.aiming.collectAsStateWithLifecycle()
    if (feed.run != null) {
        val position = aiming ?: pointer?.takeUnless { aimOnly }?.let { Offset(it.x, it.y) } ?: return
        val spot = placement.viewPoint(position, area.width.toFloat(), area.height.toFloat())
        val clicks by feed.windowClicks.collectAsStateWithLifecycle()
        CanvasPointer(Rect(spot, Size.Zero), area, clicks = clicks)
        return
    }
    val shapes by feed.shapes.collectAsStateWithLifecycle()
    val density = LocalDensity.current
    val at = pointer ?: return
    val shape = shapes[at.shape] ?: return
    val scale = maxOf(placement.fit(area.width.toFloat(), area.height.toFloat()), SMALLEST_POINTER * density.density)
    val spot = placement.viewRect(
        FrameRegion(aiming?.x ?: at.x, aiming?.y ?: at.y, 0f, 0f),
        area.width.toFloat(),
        area.height.toFloat()
    )
    Image(
        shape.image,
        null,
        Modifier
            .offset {
                IntOffset(
                    (spot.x - shape.hotspotX * scale).roundToInt(),
                    (spot.y - shape.hotspotY * scale).roundToInt()
                )
            }
            .size(with(density) { (shape.width * scale).toDp() }, with(density) { (shape.height * scale).toDp() })
    )
}

private const val SMALLEST_POINTER = 0.6f
