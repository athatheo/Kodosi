package com.kodosi.mobile.chat

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.sizeIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.dp
import com.kodosi.mobile.R
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.fade
import com.kodosi.mobile.ui.snappy
import com.kodosi.mobile.ui.well
import kotlin.math.ceil

internal class ChatPictureSource(val chat: SessionChat, val open: (ChatPicture) -> Unit)

internal val LocalChatPictures = staticCompositionLocalOf<ChatPictureSource?> { null }

internal data class ViewedPicture(val picture: ChatPicture, val words: String = "")

private val ChatTool.pictureReference: Boolean
    get() = state == ChatToolState.DONE && pictureTarget.isNotEmpty() && pictures.all { it.name.isEmpty() }

internal val ChatTool.detailPictures: List<ChatPicture>
    get() = if (pictureReference) emptyList() else pictures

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
            is ChatBody.Tool -> add(body.tool.pictures, body.tool.pictureTarget)
            is ChatBody.Pictures -> add(body.pictures, body.text)
            else -> Unit
        }
    }
    queued.forEach { add(it.pictures) }
    return viewed.values.toList()
}

internal data class PictureShown(val image: ImageBitmap? = null, val lost: Boolean = false)

@Composable
internal fun shownPicture(chat: SessionChat, key: PictureKey): PictureShown {
    val shown = remember(chat, key) { mutableStateOf(PictureShown(chat.keptPicture(key))) }
    LaunchedEffect(shown) {
        if (shown.value.image == null) chat.picture(key).collect { shown.value = PictureShown(it, lost = it == null) }
    }
    return shown.value
}

private val MessageBox = DpSize(240.dp, 180.dp)
private val MessageTile = 88.dp
private val QueuedTile = 24.dp
private val StepBox = DpSize(180.dp, 60.dp)
private val ShownBox = DpSize(320.dp, 240.dp)

private val Thinnest = 24.dp

@Composable
internal fun MessagePictures(pictures: List<ChatPicture>, fill: Color) {
    val shape = RoundedCornerShape(Radius.sm)
    val single = pictures.singleOrNull()
    if (single != null) {
        PictureThumbnail(single, single.frame(MessageBox, MessageTile), shape, fill)
    } else {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
            pictures.forEach { PictureThumbnail(it, DpSize(MessageTile, MessageTile), shape, fill) }
        }
    }
}

@Composable
internal fun QueuedPictures(pictures: List<ChatPicture>, fill: Color) {
    val shape = RoundedCornerShape(Radius.xs)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        pictures.forEach { PictureThumbnail(it, DpSize(QueuedTile, QueuedTile), shape, fill) }
    }
}

@Composable
internal fun WorkPictures(items: List<ChatItem>, showReferences: Boolean) {
    val pictures = remember(items) { viewedPictures(items, emptyList()) }
    val references = remember(items) {
        items.tools.filter { it.pictureReference }.distinctBy { it.kind to it.pictureTarget }
            .map { it.copy(target = it.pictureTarget) }
    }
    val colors = KodosiTheme.colors
    if (pictures.isNotEmpty()) {
        val viewer = LocalChatPictures.current
        val shape = RoundedCornerShape(Radius.xs)
        FlowRow(
            Modifier.padding(bottom = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            pictures.take(2).forEach { (picture, words) ->
                val width = if (picture.height > 0) 56.dp * picture.width / picture.height else 56.dp
                PictureThumbnail(picture, DpSize(width.coerceIn(48.dp, 96.dp), 56.dp), shape, colors.surface, words)
            }
            if (pictures.size > 2 && viewer != null) {
                val label = stringResource(R.string.chat_open_next_picture)
                Box(
                    Modifier.sizeIn(minWidth = 48.dp, minHeight = 56.dp).well(colors, shape).clip(shape)
                        .clickable(role = Role.Button, onClickLabel = label) { viewer.open(pictures[2].picture) }
                        .padding(horizontal = 8.dp),
                    contentAlignment = Alignment.Center
                ) {
                    Text("+${pictures.size - 2}", style = KodosiType.caption, color = colors.inkMuted)
                }
            }
        }
    }
    if (showReferences && references.isNotEmpty()) {
        Row(
            Modifier.padding(bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp)
        ) {
            AppIcon(AppSymbol.PICTURE, Modifier.size(14.dp), tint = colors.inkMuted)
            Text(
                references.map { ChatWords.step(it) }.joinToString(" · "),
                style = ChatType.monoCaption,
                color = colors.inkMuted,
                maxLines = 1,
                overflow = TextOverflow.MiddleEllipsis
            )
        }
    }
}

@Composable
internal fun StepPictures(pictures: List<ChatPicture>) {
    val shape = RoundedCornerShape(Radius.xs)
    val fill = KodosiTheme.colors.surface
    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        pictures.forEach { PictureThumbnail(it, it.frame(StepBox, StepBox.height), shape, fill) }
    }
}

@Composable
internal fun ShownPictures(pictures: List<ChatPicture>, text: String) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            pictures.forEach { PictureThumbnail(it, it.frame(ShownBox, MessageTile), shape, colors.surface, text) }
        }
        if (text.isNotEmpty()) {
            Text(
                text,
                Modifier.clearAndSetSemantics {},
                style = KodosiType.footnote,
                color = colors.inkMuted,
                maxLines = 4,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

@Composable
private fun PictureThumbnail(picture: ChatPicture, frame: DpSize, shape: Shape, fill: Color, words: String = "") {
    val colors = KodosiTheme.colors
    val source = LocalChatPictures.current
    val label = words.ifEmpty { stringResource(R.string.chat_picture) }
    val shown = if (source != null && picture.name.isNotEmpty()) {
        val (width, height) = with(LocalDensity.current) { ceil(frame.width.toPx()) to ceil(frame.height.toPx()) }
        shownPicture(source.chat, PictureKey(picture.name, small = true, width.toInt(), height.toInt(), fills = true))
    } else {
        PictureShown(lost = true)
    }
    val image = shown.image
    val appearing by animateFloatAsState(if (image != null) 1f else 0f, fade(), label = "picture")
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val focused by interaction.collectIsFocusedAsState()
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
                if (source != null && picture.name.isNotEmpty()) {
                    Modifier.clickable(interaction, indication = null, role = Role.Image) { source.open(picture) }
                        .semantics { contentDescription = label }
                } else {
                    Modifier.clearAndSetSemantics { contentDescription = label }
                }
            )
            .border(1.5.dp, if (focused) colors.accentStrong else Color.Transparent, shape),
        contentAlignment = Alignment.Center
    ) {
        when {
            image != null -> Image(
                image,
                null,
                Modifier.fillMaxSize().graphicsLayer { alpha = appearing }.border(0.5.dp, colors.hairline, shape),
                contentScale = ContentScale.Crop
            )

            shown.lost -> AppIcon(AppSymbol.PICTURE, Modifier.size(glyph(frame)), tint = colors.inkMuted)
        }
    }
}

private fun glyph(frame: DpSize): Dp = (minOf(frame.width, frame.height) * 0.5f).coerceIn(13.dp, 24.dp)

@Composable
@ReadOnlyComposable
private fun ChatPicture.frame(box: DpSize, tile: Dp): DpSize {
    if (name.isEmpty()) return DpSize(tile, tile)
    if (width <= 0 || height <= 0) return minOf(box.width, box.height).let { DpSize(it, it) }
    val own = with(LocalDensity.current) { DpSize(width.toDp(), height.toDp()) }
    val scale = minOf(1f, box.width / own.width, box.height / own.height)
    return DpSize(maxOf(own.width * scale, Thinnest), maxOf(own.height * scale, Thinnest))
}
