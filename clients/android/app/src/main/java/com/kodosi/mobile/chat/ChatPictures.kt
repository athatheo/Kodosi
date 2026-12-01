package com.kodosi.mobile.chat

import android.content.Context
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AgentPictures
import com.kodosi.mobile.R
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.scale
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ComposerPictures
import com.kodosi.mobile.ui.KodosiQuietKey
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.Radius
import com.kodosi.mobile.ui.Unfolding
import com.kodosi.mobile.ui.bezel
import com.kodosi.mobile.ui.snappy
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A picture of the next message: the file of its bytes as the agent gets them, their size, and a small view of it. */
class DraftPicture(val file: File, val bytes: Long, val thumbnail: Painter) {
    suspend fun discard() {
        withContext(NonCancellable + Dispatchers.IO) { file.delete() }
    }
}

/** The pictures of a chat message, made ready for an agent by the runtime's rule for every app. */
internal object ChatPictures {
    /** The pictures of one message, and their bytes together. */
    val MOST: Int by lazy { NativeRuntime.messagePictures() }
    val MOST_BYTES: Long by lazy { NativeRuntime.messagePictureBytes() }

    /** The picture at [uri] as it goes to an agent, with a thumbnail of [side] pixels on its shorter side. */
    suspend fun ready(context: Context, uri: Uri, side: Int): DraftPicture {
        val file = AgentPictures.file(context)
        var made = false
        try {
            AgentPictures.ready(context, uri, file)
            return withContext(Dispatchers.IO) {
                try {
                    DraftPicture(file, file.length(), BitmapPainter(thumbnail(file, side).asImageBitmap()))
                } catch (_: IOException) {
                    AgentPictures.unreadable(context)
                }
            }.also { made = true }
        } finally {
            if (!made) withContext(NonCancellable + Dispatchers.IO) { file.delete() }
        }
    }

    /** Whether the message takes [picture] as well as the pictures that it holds. */
    fun fits(attached: List<DraftPicture>, picture: DraftPicture): Boolean =
        attached.size < MOST && attached.sumOf { it.bytes } + picture.bytes <= MOST_BYTES

    private fun thumbnail(file: File, side: Int): Bitmap =
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
            decoder.scale(info.size, side.toFloat() / minOf(info.size.width, info.size.height))
        }
}

/**
 * The pictures of the chat's next message in the dock, how many still get ready, and why the last pictures that the
 * person gave did not all join the message.
 */
internal class DockPictures(
    val attached: List<DraftPicture>,
    val preparing: Int,
    refused: MutableState<String?>,
    private val take: (List<Uri>) -> Unit,
    private val pick: () -> Unit,
    private val remove: (DraftPicture) -> Unit
) {
    var refusal: String? by refused

    fun composer(enabled: Boolean, sendable: Boolean, ready: Boolean) = ComposerPictures(
        sendable,
        ready,
        take,
        key = {
            KodosiQuietKey(
                AppSymbol.PICTURE,
                stringResource(R.string.chat_add_picture),
                pick,
                Modifier.testTag("chat.picture.add"),
                enabled && attached.size + preparing < ChatPictures.MOST
            )
        },
        attached = {
            Unfolding(attached.isNotEmpty() || preparing > 0) { DraftPictureRow(attached, preparing, remove) }
        }
    )
}

/** The pictures of the dock, which the picture key takes from the system's photo picker. */
@Composable
internal fun rememberDockPictures(chat: SessionChat): DockPictures {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val side = with(LocalDensity.current) { DraftThumbnailSide.roundToPx() }
    val tooMany = pluralStringResource(
        R.plurals.chat_pictures_too_many,
        ChatPictures.MOST,
        ChatPictures.MOST,
        ChatPictures.MOST_BYTES shr 20
    )
    val attached by chat.pictures.collectAsStateWithLifecycle()
    val preparing by chat.preparing.collectAsStateWithLifecycle()
    val refused = remember(chat) { mutableStateOf<String?>(null) }
    val take: (List<Uri>) -> Unit = { given ->
        refused.value = null
        val room = ChatPictures.MOST - chat.pictures.value.size - chat.preparing.value
        if (given.size > room) refused.value = tooMany
        for (uri in given.take(maxOf(room, 0))) {
            scope.launch {
                try {
                    if (!chat.attach({ ChatPictures.ready(context, uri, side) }, ChatPictures::fits)) {
                        refused.value = tooMany
                    }
                } catch (failure: RuntimeFailure) {
                    refused.value = failure.message
                }
            }
        }
    }
    val picker = rememberLauncherForActivityResult(
        remember { ActivityResultContracts.PickMultipleVisualMedia(ChatPictures.MOST) },
        take
    )
    val pick = { picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
    return DockPictures(attached, preparing, refused, take, pick) { picture ->
        refused.value = null
        scope.launch { chat.detach(picture) }
    }
}

internal val DraftThumbnailSide = 56.dp
private val RemoveReach = 10.dp

/**
 * The pictures of the next message above the composer's words, each with its remove key, and a quiet mark for each
 * of the [preparing] pictures that still get ready.
 */
@Composable
internal fun DraftPictureRow(pictures: List<DraftPicture>, preparing: Int, remove: (DraftPicture) -> Unit) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())
            .padding(start = 7.dp, end = 7.dp + RemoveReach, top = RemoveReach, bottom = 2.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        pictures.forEachIndexed { index, picture ->
            key(picture) { DraftThumbnail(picture, index) { remove(picture) } }
        }
        repeat(preparing) { index -> PreparingThumbnail(index) }
    }
}

@Composable
private fun PreparingThumbnail(index: Int) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    val words = stringResource(R.string.chat_picture)
    Box(
        Modifier.size(DraftThumbnailSide).clip(shape).border(0.5.dp, colors.hairline, shape)
            .testTag("chat.draft.picture.preparing.$index")
            .semantics { contentDescription = words },
        contentAlignment = Alignment.Center
    ) {
        KodosiSpinner()
    }
}

@Composable
private fun DraftThumbnail(picture: DraftPicture, index: Int, remove: () -> Unit) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    val removeWords = stringResource(R.string.remove)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.9f else 1f, snappy(), label = "remove press")
    Box(Modifier.testTag("chat.draft.picture.$index")) {
        Image(
            picture.thumbnail,
            stringResource(R.string.chat_picture),
            Modifier.size(DraftThumbnailSide).clip(shape).border(0.5.dp, colors.hairline, shape),
            contentScale = ContentScale.Crop
        )
        // The key's touch reaches past the corner of the picture to take 48 dp.
        Box(
            Modifier.align(Alignment.TopEnd).offset(x = RemoveReach, y = -RemoveReach).size(48.dp)
                .testTag("chat.draft.picture.remove.$index")
                .clickable(interaction, indication = null, role = Role.Button, onClick = remove)
                .semantics { contentDescription = removeWords },
            contentAlignment = Alignment.Center
        ) {
            Box(
                Modifier.size(22.dp).graphicsLayer {
                    scaleX = scale
                    scaleY = scale
                }.bezel(colors, CircleShape, colors.raised),
                contentAlignment = Alignment.Center
            ) {
                AppIcon(AppSymbol.CLOSE, Modifier.size(10.dp), tint = colors.ink)
            }
        }
    }
}

private val PictureTile = 24.dp

/** A small tile for each picture of a message, in a bubble of [fill]. */
@Composable
internal fun PictureTiles(pictures: List<ChatPicture>, fill: Color) {
    val colors = KodosiTheme.colors
    val words = stringResource(R.string.chat_picture)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        repeat(pictures.size) {
            Box(
                Modifier.size(PictureTile).background(lerp(fill, colors.ink, 0.08f), RoundedCornerShape(Radius.xs))
                    .clearAndSetSemantics { contentDescription = words },
                contentAlignment = Alignment.Center
            ) {
                AppIcon(AppSymbol.PICTURE, Modifier.size(13.dp), tint = colors.inkMuted)
            }
        }
    }
}
