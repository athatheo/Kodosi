package com.kodosi.mobile.chat

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.snappy
import java.io.IOException
import kotlin.math.ceil

/** Where the chat's pictures come from, and what opens one of them large. */
internal class ChatPictureSource(val chat: SessionChat, val open: (ChatPicture) -> Unit)

internal val LocalChatPictures = staticCompositionLocalOf<ChatPictureSource?> { null }

/** A picture of the chat as the viewer shows it, with [words], what the agent said that it shows. */
internal data class ViewedPicture(val picture: ChatPicture, val words: String = "")

/** The chat's pictures that open large, each once, in the order that its thread and then its queue show them. */
internal fun viewedPictures(items: List<ChatItem>, queued: List<ChatQueued>): List<ViewedPicture> {
    val viewed = LinkedHashMap<String, ViewedPicture>()
    fun add(pictures: List<ChatPicture>, words: String = "") {
        for (picture in pictures) {
            if (picture.name.isNotEmpty()) viewed.putIfAbsent(picture.name, ViewedPicture(picture, words))
        }
    }
    for (item in items) {
        when (val body = item.body) {
            is ChatBody.Person -> add(body.pictures)
            is ChatBody.Tool -> add(body.tool.pictures)
            is ChatBody.Pictures -> add(body.pictures, body.text)
            else -> Unit
        }
    }
    queued.forEach { add(it.pictures) }
    return viewed.values.toList()
}

private val MessagePicture = DpSize(240.dp, 180.dp)
private val MessageTile = 88.dp
private val QueuedTile = 24.dp
private val StepPictureHeight = 60.dp
private val AgentPicture = DpSize(320.dp, 240.dp)

/** How much longer than wide, or wide than long, a frame gets; a picture beyond that fills it cropped. */
private const val MOST_STRETCH = 3f

/** The pictures of a person's message in its bubble of [fill]: one in its own shape, several as square tiles. */
@Composable
internal fun MessagePictures(pictures: List<ChatPicture>, fill: Color) {
    val words = stringResource(R.string.chat_picture)
    val shape = RoundedCornerShape(Radius.sm)
    val single = pictures.singleOrNull()
    if (single != null) {
        PictureThumbnail(single, single.within(MessagePicture), shape, fill, words)
    } else {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            pictures.forEach { PictureThumbnail(it, DpSize(MessageTile, MessageTile), shape, fill, words) }
        }
    }
}

/** A small square of each picture of a waiting message, in its bubble of [fill]. */
@Composable
internal fun PictureTiles(pictures: List<ChatPicture>, fill: Color) {
    val words = stringResource(R.string.chat_picture)
    val shape = RoundedCornerShape(Radius.xs)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        pictures.forEach { PictureThumbnail(it, DpSize(QueuedTile, QueuedTile), shape, fill, words) }
    }
}

/** The pictures that a tool call gave the agent, small in a row of its opened step. */
@Composable
internal fun StepPictures(pictures: List<ChatPicture>) {
    val words = stringResource(R.string.chat_picture)
    val shape = RoundedCornerShape(Radius.sm)
    val fill = KodosiTheme.colors.surface
    Row(Modifier.horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        pictures.forEach { picture ->
            val wide = picture.ratio.coerceIn(1 / MOST_STRETCH, MOST_STRETCH)
            PictureThumbnail(picture, DpSize(StepPictureHeight * wide, StepPictureHeight), shape, fill, words)
        }
    }
}

/** Pictures that the agent shows, in a row of their own: larger, with what it said that they show under them. */
@Composable
internal fun ShownPictures(pictures: List<ChatPicture>, text: String) {
    val colors = KodosiTheme.colors
    val words = text.ifEmpty { stringResource(R.string.chat_picture) }
    val shape = RoundedCornerShape(Radius.md)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            pictures.forEach { PictureThumbnail(it, it.within(AgentPicture), shape, colors.surface, words) }
        }
        if (text.isNotEmpty()) {
            // Each picture says these words already.
            Text(text, Modifier.clearAndSetSemantics {}, style = KodosiType.footnote, color = colors.inkMuted)
        }
    }
}

/**
 * [picture] cropped to a frame of [frame], in its small copy once it comes. Until then the frame keeps its room in a
 * quiet fill over [fill], and a picture that the chat does not have, or that does not come, shows the picture glyph
 * there. A tap opens the picture large.
 */
@Composable
private fun PictureThumbnail(picture: ChatPicture, frame: DpSize, shape: Shape, fill: Color, words: String) {
    val colors = KodosiTheme.colors
    val source = LocalChatPictures.current
    val name = picture.name
    val side = picture.covering(frame, LocalDensity.current)
    var image by remember(source, name, side) { mutableStateOf(source?.chat?.shownPicture(name, true, side)) }
    var failed by remember(source, name, side) { mutableStateOf(false) }
    val appearing = remember(source, name, side) { Animatable(if (image == null) 0f else 1f) }
    val fading = fade<Float>()
    LaunchedEffect(source, name, side) {
        if (source == null || name.isEmpty() || image != null) return@LaunchedEffect
        image = quietly { source.chat.picture(name, small = true, side) }
        failed = image == null
    }
    LaunchedEffect(image) { if (image != null) appearing.animateTo(1f, fading) }
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.96f else 1f, snappy(), label = "picture press")
    Box(
        Modifier.width(frame.width).aspectRatio(frame.width / frame.height)
            .graphicsLayer {
                scaleX = scale
                scaleY = scale
            }
            .clip(shape)
            .background(lerp(fill, colors.ink, 0.08f))
            .then(
                if (source != null && name.isNotEmpty()) {
                    Modifier.clickable(interaction, indication = null, role = Role.Image) { source.open(picture) }
                        .semantics { contentDescription = words }
                } else {
                    Modifier.clearAndSetSemantics { contentDescription = words }
                }
            ),
        contentAlignment = Alignment.Center
    ) {
        val shown = image
        when {
            shown != null -> Image(
                shown,
                null,
                Modifier.fillMaxSize().graphicsLayer { alpha = appearing.value }.border(0.5.dp, colors.hairline, shape),
                contentScale = ContentScale.Crop
            )

            source == null || name.isEmpty() || failed ->
                AppIcon(AppSymbol.PICTURE, Modifier.size(glyph(frame)), tint = colors.inkMuted)
        }
    }
}

/** The picture glyph in a frame of [frame], larger in a larger frame. */
private fun glyph(frame: DpSize): Dp = (minOf(frame.width, frame.height) * 0.5f).coerceIn(13.dp, 24.dp)

/** The frame of the picture's shape that fits in [box]. */
private fun ChatPicture.within(box: DpSize): DpSize {
    val wide = ratio.coerceIn(1 / MOST_STRETCH, MOST_STRETCH)
    return if (wide >= box.width / box.height) {
        DpSize(box.width, box.width / wide)
    } else {
        DpSize(box.height * wide, box.height)
    }
}

/**
 * The pixels on the longer side at which the picture covers [frame], or as many as its small copy has when its size is
 * unknown.
 */
private fun ChatPicture.covering(frame: DpSize, density: Density): Int {
    if (width <= 0 || height <= 0) return Int.MAX_VALUE
    val scale = with(density) { maxOf(frame.width.toPx() / width, frame.height.toPx() / height) }
    return ceil(maxOf(width, height) * scale).toInt()
}

/** What [work] gives, or nothing when the picture that it needs did not come or could not be read. */
internal suspend fun <T> quietly(work: suspend () -> T): T? = try {
    work()
} catch (_: RuntimeFailure) {
    null
} catch (_: IOException) {
    null
}
