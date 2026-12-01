package com.kodosi.mobile.chat

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.AnimationSpec
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.snap
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculateCentroidSize
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.isSpecified
import androidx.compose.ui.geometry.lerp
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.PointerInputScope
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.input.pointer.util.addPointerInputChange
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.util.lerp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import androidx.core.content.FileProvider
import androidx.core.view.WindowCompat
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.Elevation
import com.kodosi.mobile.ui.KodosiQuietKey
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.raised
import com.kodosi.mobile.ui.snappy
import java.io.File
import java.io.IOException
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val TAP_ZOOM = 2.5f
private const val MOST_ZOOM = 4f

/** A picture shows at most this many times its own size before a person zooms it. */
private const val MOST_GROWTH = 2f

/** The share of the viewer's height that a picture goes down by before letting it go closes the viewer. */
private const val FALL_CLOSES = 0.15f
private val FLING_CLOSES = 900.dp

/** How much of an upward drag the picture follows. */
private const val RESISTED = 0.25f

/** The room that the keys take above the picture, and the words that the agent said that it shows under it. */
private val KEYS_ROOM = 56.dp
private val CAPTION_ROOM = 76.dp
private val SIDE_ROOM = 8.dp
private val BOTTOM_ROOM = 16.dp

/** The folder of the app's cache that the app's file provider serves the picture that a person shares from. */
private const val SHARED_PICTURES = "shared-pictures"

/**
 * The chat's [pictures] large over the chat, from the one named [start]. Pinch and a double tap zoom, a swipe goes to
 * the next or the previous picture, and Back, the close key or a swipe down close it. Each picture shows its small
 * copy until the picture itself comes.
 */
@Composable
internal fun PictureViewer(chat: SessionChat, pictures: List<ViewedPicture>, start: String, close: () -> Unit) {
    val closing by rememberUpdatedState(close)
    val first = remember { pictures.indexOfFirst { it.picture.name == start } }
    if (first < 0) {
        LaunchedEffect(Unit) { closing() }
        return
    }
    val scope = rememberCoroutineScope()
    val motion = remember { ViewerMotion(scope) { closing() } }
    val fading = fade<Float>()
    val settling = snappy<Float>()
    SideEffect {
        motion.fading = fading
        motion.settling = settling
    }
    LaunchedEffect(motion) { motion.enter() }
    LaunchedEffect(pictures.isEmpty()) { if (pictures.isEmpty()) motion.leave() }
    Dialog(
        onDismissRequest = { motion.leave() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
            windowTitle = stringResource(R.string.chat_picture),
            scrimAlpha = 0f
        )
    ) {
        BarIcons(KodosiTheme.colors.isDark)
        Viewer(chat, pictures, first, motion)
    }
}

@Composable
private fun Viewer(chat: SessionChat, pictures: List<ViewedPicture>, first: Int, motion: ViewerMotion) {
    val colors = KodosiTheme.colors
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val pager = rememberPagerState(first) { pictures.size }
    var arrived by remember { mutableStateOf(emptySet<String>()) }
    var sharing by remember { mutableStateOf<Job?>(null) }
    val flingCloses = with(LocalDensity.current) { FLING_CLOSES.toPx() }
    DisposableEffect(Unit) { onDispose { File(context.cacheDir, SHARED_PICTURES).deleteRecursively() } }
    BoxWithConstraints(Modifier.fillMaxSize()) {
        val height = constraints.maxHeight.toFloat()
        SideEffect {
            motion.height = height
            motion.flingCloses = flingCloses
        }
        Box(
            Modifier.fillMaxSize()
                .graphicsLayer { alpha = motion.shown.value * (1 - motion.fallen) }
                .background(colors.ground)
        )
        HorizontalPager(
            pager,
            Modifier.fillMaxSize().graphicsLayer {
                val scale = (0.96f + 0.04f * motion.shown.value) * (1 - 0.2f * motion.fallen)
                alpha = motion.shown.value
                scaleX = scale
                scaleY = scale
                translationY = motion.fall
            },
            pageSpacing = 16.dp,
            beyondViewportPageCount = 1,
            key = { pictures[it].picture.name }
        ) { index ->
            val viewed = pictures[index]
            PicturePage(chat, viewed, index == pager.settledPage, motion) {
                arrived = arrived + viewed.picture.name
            }
        }
        val current = pictures.getOrNull(pager.currentPage)
        Column(
            Modifier.fillMaxSize().safeDrawingPadding().graphicsLayer {
                alpha = motion.shown.value * (1 - motion.fallen * 3).coerceAtLeast(0f)
            }
        ) {
            Row(
                Modifier.fillMaxWidth().height(KEYS_ROOM).padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                KodosiQuietKey(AppSymbol.CLOSE, stringResource(R.string.close), { motion.leave() })
                if (pictures.size > 1) {
                    Text(
                        stringResource(R.string.chat_picture_of, pager.currentPage + 1, pictures.size),
                        style = KodosiType.footnote,
                        color = colors.inkMuted
                    )
                }
                Spacer(Modifier.weight(1f))
                KodosiQuietKey(
                    AppSymbol.SHARE,
                    stringResource(R.string.share),
                    {
                        val name = current?.picture?.name
                        if (name != null && sharing?.isActive != true) {
                            sharing = scope.launch { sharePicture(context, chat, name) }
                        }
                    },
                    enabled = current != null && current.picture.name in arrived
                )
            }
            Spacer(Modifier.weight(1f))
            val words = current?.words.orEmpty()
            if (words.isNotEmpty()) {
                Box(Modifier.fillMaxWidth().padding(bottom = BOTTOM_ROOM), contentAlignment = Alignment.Center) {
                    // The picture says these words already.
                    Text(
                        words,
                        Modifier.widthIn(max = 560.dp).padding(horizontal = 24.dp)
                            .raised(colors, RoundedCornerShape(Radius.md), fill = colors.raised, Elevation.LIFTED)
                            .padding(horizontal = 12.dp, vertical = 8.dp)
                            .clearAndSetSemantics {},
                        style = KodosiType.footnote,
                        color = colors.inkMuted,
                        textAlign = TextAlign.Center,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        }
    }
}

/**
 * One picture of the viewer, on a raised card between the keys and its words: its small copy, then, while it is the
 * [current] page, the picture itself once it comes, which [arrived] hears. Only the current page keeps its zoom.
 */
@Composable
private fun PicturePage(
    chat: SessionChat,
    viewed: ViewedPicture,
    current: Boolean,
    motion: ViewerMotion,
    arrived: () -> Unit
) {
    val colors = KodosiTheme.colors
    val name = viewed.picture.name
    val words = viewed.words.ifEmpty { stringResource(R.string.chat_picture) }
    val zoom = remember(name) { PageZoom() }
    val scope = rememberCoroutineScope()
    val zooming = snappy<Float>()
    val fading = fade<Float>()
    LaunchedEffect(current) { if (!current) zoom.reset() }
    val room = pictureRoom(captioned = viewed.words.isNotEmpty())
    val layout = LocalLayoutDirection.current
    BoxWithConstraints(
        Modifier.fillMaxSize()
            .pointerInput(zoom) { detectTapGestures(onDoubleTap = { at -> zoom.toggle(at, scope) }) }
            .pointerInput(zoom, motion) { pictureGestures(zoom, motion) }
    ) {
        val area = with(LocalDensity.current) {
            Rect(
                room.calculateLeftPadding(layout).toPx(),
                room.calculateTopPadding().toPx(),
                constraints.maxWidth - room.calculateRightPadding(layout).toPx(),
                constraints.maxHeight - room.calculateBottomPadding().toPx()
            )
        }
        val small = shownPicture(chat, PictureKey(name, small = true, Int.MAX_VALUE, Int.MAX_VALUE, fills = false))
        // Sharp up to a double tap's zoom of the whole page, whose size, unlike the room between the keys and the
        // system bars, holds while the viewer opens.
        val full = if (current) {
            val box = Size(constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat()) * TAP_ZOOM
            val key = PictureKey(name, small = false, box.width.roundToInt(), box.height.roundToInt(), fills = false)
            shownPicture(chat, key)
        } else {
            PictureShown()
        }
        val arriving by rememberUpdatedState(arrived)
        LaunchedEffect(full.image != null) { if (full.image != null) arriving() }
        val shown = full.image ?: small.image
        val fit = fitted(viewed.picture, shown, area.size)
        SideEffect {
            zoom.area = area
            zoom.fit = fit
            zoom.spec = zooming
        }
        val shape = RoundedCornerShape(Radius.md)
        Box(Modifier.fillMaxSize().padding(room), contentAlignment = Alignment.Center) {
            Box(
                Modifier.size(with(LocalDensity.current) { fit.toDpSize() })
                    .graphicsLayer {
                        scaleX = zoom.scale
                        scaleY = zoom.scale
                        translationX = zoom.offset.x
                        translationY = zoom.offset.y
                    }
                    .raised(colors, shape, fill = colors.surface, Elevation.FLOATING)
                    .clip(shape),
                contentAlignment = Alignment.Center
            ) {
                Crossfade(shown, animationSpec = fading, label = "picture") { image ->
                    when {
                        image != null -> Image(image, words, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)

                        small.lost && full.lost ->
                            Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                AppIcon(AppSymbol.PICTURE, Modifier.size(28.dp), tint = colors.inkMuted)
                            }
                    }
                }
            }
        }
    }
}

/** Where a picture fits on its page: between the keys above it and its words under it, within the system bars. */
@Composable
private fun pictureRoom(captioned: Boolean): PaddingValues {
    val bars = WindowInsets.safeDrawing.asPaddingValues()
    val layout = LocalLayoutDirection.current
    return PaddingValues(
        start = bars.calculateStartPadding(layout) + SIDE_ROOM,
        top = bars.calculateTopPadding() + KEYS_ROOM,
        end = bars.calculateEndPadding(layout) + SIDE_ROOM,
        bottom = bars.calculateBottomPadding() + BOTTOM_ROOM + if (captioned) CAPTION_ROOM else 0.dp
    )
}

/**
 * The picture's size unzoomed: whole within [room], at most [MOST_GROWTH] times its own size, and a square of half the
 * room while neither the chat nor a copy of it says its shape.
 */
private fun fitted(picture: ChatPicture, shown: ImageBitmap?, room: Size): Size {
    val known = picture.width > 0 && picture.height > 0
    val shape = when {
        known -> Size(picture.width.toFloat(), picture.height.toFloat())
        shown != null -> Size(shown.width.toFloat(), shown.height.toFloat())
        else -> return Size(room.minDimension / 2, room.minDimension / 2)
    }
    val scale = minOf(room.width / shape.width, room.height / shape.height, if (known) MOST_GROWTH else Float.MAX_VALUE)
    return Size(shape.width * scale, shape.height * scale)
}

private enum class Hold { UNDECIDED, ZOOM, FALL, ELSEWHERE }

/**
 * Pinching zooms and moves the picture, and so does a drag once it is zoomed in. A drag down of a picture that is not
 * zoomed in takes it along to close the viewer, and a drag to the side goes to the pager.
 */
private suspend fun PointerInputScope.pictureGestures(zoom: PageZoom, motion: ViewerMotion) {
    awaitEachGesture {
        awaitFirstDown(requireUnconsumed = false)
        val velocity = VelocityTracker()
        var hold = Hold.UNDECIDED
        var pinched = 1f
        var moved = Offset.Zero
        do {
            val event = awaitPointerEvent()
            val pinch = event.calculateZoom()
            val pan = event.calculatePan()
            if (hold == Hold.UNDECIDED) {
                pinched *= pinch
                moved += pan
                val slop = viewConfiguration.touchSlop
                val spread = abs(1 - pinched) * event.calculateCentroidSize(useCurrent = false)
                val fingers = event.changes.count { it.pressed }
                hold = when {
                    event.changes.any { it.isConsumed } -> Hold.ELSEWHERE
                    fingers > 1 && (spread > slop || moved.getDistance() > slop) -> Hold.ZOOM
                    zoom.scale > 1f && moved.getDistance() > slop -> Hold.ZOOM
                    abs(moved.y) > slop && abs(moved.y) > abs(moved.x) -> Hold.FALL
                    moved.getDistance() > slop -> Hold.ELSEWHERE
                    else -> Hold.UNDECIDED
                }
                if (hold == Hold.FALL) motion.hold()
            }
            when (hold) {
                Hold.ZOOM -> {
                    val centroid = event.calculateCentroid(useCurrent = false)
                    if (centroid.isSpecified) zoom.transform(centroid, pan, pinch)
                }

                Hold.FALL -> {
                    motion.drag(pan.y)
                    event.changes.firstOrNull()?.let(velocity::addPointerInputChange)
                }

                Hold.UNDECIDED, Hold.ELSEWHERE -> Unit
            }
            if (hold == Hold.ZOOM || hold == Hold.FALL) {
                event.changes.forEach { if (it.positionChanged()) it.consume() }
            }
        } while (event.changes.any { it.pressed })
        if (hold == Hold.FALL) motion.release(velocity.calculateVelocity().y)
    }
}

/**
 * How a page shows its picture: zoomed by [scale] and moved by [offset] from where it fits as [fit] in the middle of
 * [area], whose edges a zoomed picture's edges stop at.
 */
private class PageZoom {
    var scale by mutableFloatStateOf(1f)
        private set
    var offset by mutableStateOf(Offset.Zero)
        private set
    var area = Rect.Zero
    var fit = Size.Zero
    var spec: AnimationSpec<Float> = snap()
    private var moving: Job? = null

    /** Zooms by [pinch] around [centroid] on the page, and moves by [pan]. */
    fun transform(centroid: Offset, pan: Offset, pinch: Float) {
        moving?.cancel()
        val next = (scale * pinch).coerceIn(1f, MOST_ZOOM)
        val factor = next / scale
        offset = held((centroid - area.center) * (1 - factor) + offset * factor + pan, next)
        scale = next
    }

    /** Zooms in on [at] on the page, or back out when zoomed in. */
    fun toggle(at: Offset, scope: CoroutineScope) {
        val target = if (scale > 1f) 1f else TAP_ZOOM
        val goal = if (target == 1f) Offset.Zero else held((at - area.center) * (1 - target), target)
        val from = scale
        val start = offset
        moving?.cancel()
        moving = scope.launch {
            animate(0f, 1f, animationSpec = spec) { done, _ ->
                scale = lerp(from, target, done)
                offset = lerp(start, goal, done)
            }
        }
    }

    fun reset() {
        moving?.cancel()
        scale = 1f
        offset = Offset.Zero
    }

    /** [offset] as far as it keeps the edges of the picture, zoomed by [scale], at or past those of the area. */
    private fun held(offset: Offset, scale: Float): Offset {
        val x = max(0f, (fit.width * scale - area.width) / 2)
        val y = max(0f, (fit.height * scale - area.height) / 2)
        return Offset(offset.x.coerceIn(-x, x), offset.y.coerceIn(-y, y))
    }
}

/**
 * How far the viewer [shown] shows as it opens and closes, from 0 to 1, and how far a drag took its picture down to
 * close it, or up, which the picture resists.
 */
private class ViewerMotion(private val scope: CoroutineScope, private val close: () -> Unit) {
    val shown = Animatable(0f)
    var fall by mutableFloatStateOf(0f)
        private set
    var height = 0f
    var flingCloses = 0f
    var fading: AnimationSpec<Float> = snap()
    var settling: AnimationSpec<Float> = snap()
    private var pulled = 0f
    private var leaving = false
    private var settle: Job? = null

    /** How much of the chat a fall let through the backdrop, from 0 to 1. */
    val fallen: Float get() = if (height > 0f) (max(fall, 0f) * 2 / height).coerceAtMost(1f) else 0f

    suspend fun enter() {
        shown.animateTo(1f, fading)
    }

    /** Takes the picture up where it is, as a drag starts. */
    fun hold() {
        settle?.cancel()
        pulled = if (fall >= 0f) fall else fall / RESISTED
    }

    fun drag(by: Float) {
        pulled += by
        fall = if (pulled >= 0f) pulled else pulled * RESISTED
    }

    /** Closes the viewer when the picture went down far or fast enough, and else puts it back from its [velocity]. */
    fun release(velocity: Float) {
        if (fall > height * FALL_CLOSES || (fall > 0f && velocity > flingCloses)) {
            leave(height)
        } else {
            val moving = if (fall < 0f) velocity * RESISTED else velocity
            settle = scope.launch { animate(fall, 0f, moving, settling) { value, _ -> fall = value } }
        }
    }

    /** Fades the viewer out and closes it, its picture going on down to [toward] when a drag let it go. */
    fun leave(toward: Float = 0f) {
        if (leaving) return
        leaving = true
        settle?.cancel()
        scope.launch {
            if (toward != 0f) launch { animate(fall, toward, animationSpec = fading) { value, _ -> fall = value } }
            shown.animateTo(0f, fading)
            close()
        }
    }
}

/** Gives the viewer's window the system bar icons that the app's theme has. */
@Composable
private fun BarIcons(dark: Boolean) {
    val view = LocalView.current
    val window = (view.parent as? DialogWindowProvider)?.window ?: return
    SideEffect {
        WindowCompat.getInsetsController(window, view).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
    }
}

/**
 * Offers the chat's picture [name] to the system's share sheet, which also saves it. It goes as a copy that the app's
 * file provider serves, since the runtime may let its own file go while another app reads it. The copy replaces the
 * one before it, and goes as the viewer closes.
 */
private suspend fun sharePicture(context: Context, chat: SessionChat, name: String) {
    val copy = try {
        val file = chat.pictureFile(name, small = false)
        withContext(Dispatchers.IO) {
            val folder = File(context.cacheDir, SHARED_PICTURES)
            folder.deleteRecursively()
            folder.mkdirs()
            // A viewer that closed meanwhile has emptied the folder already.
            file.copyTo(File(folder, file.name)).also { if (!isActive) it.delete() }
        }
    } catch (_: RuntimeFailure) {
        return
    } catch (_: IOException) {
        return
    }
    val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", copy)
    val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(copy.extension.lowercase()) ?: "image/*"
    val send = Intent(Intent.ACTION_SEND).setType(type).putExtra(Intent.EXTRA_STREAM, uri)
        .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    send.clipData = ClipData.newRawUri(null, uri)
    context.startActivity(Intent.createChooser(send, null))
}
