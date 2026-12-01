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
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kodosi.mobile.AgentPictures
import com.kodosi.mobile.R
import com.kodosi.mobile.SentFiles
import com.kodosi.mobile.runtime.NativeRuntime
import com.kodosi.mobile.runtime.RuntimeFailure
import com.kodosi.mobile.scale
import com.kodosi.mobile.ui.AppIcon
import com.kodosi.mobile.ui.AppSymbol
import com.kodosi.mobile.ui.ComposerAttachments
import com.kodosi.mobile.ui.FileIcon
import com.kodosi.mobile.ui.KodosiMenu
import com.kodosi.mobile.ui.KodosiMenuItem
import com.kodosi.mobile.ui.KodosiQuietKey
import com.kodosi.mobile.ui.KodosiSpinner
import com.kodosi.mobile.ui.KodosiTheme
import com.kodosi.mobile.ui.KodosiType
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

/** A file of the next message as it goes with the message, and its bytes. */
sealed class DraftAttachment(val file: File, val bytes: Long) {
    abstract suspend fun discard()
}

/** A picture of the next message: the file of its bytes as the agent gets them, their size, and a small view of it. */
class DraftPicture(file: File, bytes: Long, val thumbnail: Painter) : DraftAttachment(file, bytes) {
    override suspend fun discard() {
        withContext(NonCancellable + Dispatchers.IO) { file.delete() }
    }
}

/** Any other file of the next message, which goes as it is under its own name. */
class DraftFile(file: File, bytes: Long) : DraftAttachment(file, bytes) {
    override suspend fun discard() = SentFiles.discard(file)
}

/** The files of a chat message, with its pictures made ready for an agent by the runtime's rule for every app. */
internal object ChatAttachments {
    /** The files of one message, pictures among them, and their bytes together. */
    val MOST: Int by lazy { NativeRuntime.messageFiles() }
    val MOST_BYTES: Long by lazy { NativeRuntime.messageBytes() }

    /**
     * The item at [uri] as it goes with a message that holds [attached]: a picture that the app decodes as the agent
     * gets it, with a thumbnail of [side] pixels on its shorter side, and anything else as a copy of its file, which
     * does not go when the message has no room for it, as [tooMany] says.
     */
    suspend fun ready(
        context: Context,
        uri: Uri,
        side: Int,
        attached: List<DraftAttachment>,
        tooMany: String
    ): DraftAttachment {
        if (AgentPictures.decodes(context, uri)) return picture(context, uri, side)
        val room = minOf(SentFiles.MOST_BYTES, MOST_BYTES - attached.sumOf { it.bytes })
        val file = SentFiles.copy(context, uri, room, tooMany)
        return DraftFile(file, withContext(Dispatchers.IO) { file.length() })
    }

    /** Whether the message takes [added] as well as the files that it holds. */
    fun fits(attached: List<DraftAttachment>, added: DraftAttachment): Boolean =
        attached.size < MOST && attached.sumOf { it.bytes } + added.bytes <= MOST_BYTES

    private suspend fun picture(context: Context, uri: Uri, side: Int): DraftPicture {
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

    private fun thumbnail(file: File, side: Int): Bitmap =
        ImageDecoder.decodeBitmap(ImageDecoder.createSource(file)) { decoder, info, _ ->
            decoder.scale(info.size, side.toFloat() / minOf(info.size.width, info.size.height))
        }
}

/**
 * The files of the chat's next message in the dock, how many still get ready, and why the last files that the person
 * gave did not all join the message.
 */
internal class DockAttachments(
    val attached: List<DraftAttachment>,
    val preparing: Int,
    refused: MutableState<String?>,
    private val take: (List<Uri>) -> Unit,
    private val pickPhotos: () -> Unit,
    private val pickFiles: () -> Unit,
    private val remove: (DraftAttachment) -> Unit
) {
    var refusal: String? by refused

    fun composer(enabled: Boolean, sendable: Boolean, ready: Boolean) = ComposerAttachments(
        sendable,
        ready,
        take,
        key = { AttachKey(enabled && attached.size + preparing < ChatAttachments.MOST, pickPhotos, pickFiles) },
        attached = {
            Unfolding(attached.isNotEmpty() || preparing > 0) { DraftRow(attached, preparing, remove) }
        }
    )
}

/** The files of the dock, which the attach key takes from the system's photo picker or its file picker. */
@Composable
internal fun rememberDockAttachments(chat: SessionChat): DockAttachments {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val side = with(LocalDensity.current) { DraftThumbnailSide.roundToPx() }
    val tooMany = pluralStringResource(
        R.plurals.chat_files_too_many,
        ChatAttachments.MOST,
        ChatAttachments.MOST,
        ChatAttachments.MOST_BYTES shr 20
    )
    val attached by chat.attached.collectAsStateWithLifecycle()
    val preparing by chat.preparing.collectAsStateWithLifecycle()
    val refused = remember(chat) { mutableStateOf<String?>(null) }
    val take: (List<Uri>) -> Unit = { given ->
        refused.value = null
        val room = ChatAttachments.MOST - chat.attached.value.size - chat.preparing.value
        if (given.size > room) refused.value = tooMany
        for (uri in given.take(maxOf(room, 0))) {
            scope.launch {
                try {
                    val joined = chat.attach(
                        { held -> ChatAttachments.ready(context, uri, side, held, tooMany) },
                        ChatAttachments::fits
                    )
                    if (!joined) refused.value = tooMany
                } catch (failure: RuntimeFailure) {
                    refused.value = failure.message
                }
            }
        }
    }
    val photos = rememberLauncherForActivityResult(
        remember { ActivityResultContracts.PickMultipleVisualMedia(ChatAttachments.MOST) },
        take
    )
    val files = rememberLauncherForActivityResult(remember { ActivityResultContracts.OpenMultipleDocuments() }, take)
    return DockAttachments(
        attached,
        preparing,
        refused,
        take,
        pickPhotos = { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
        pickFiles = { files.launch(arrayOf("*/*")) }
    ) { attachment ->
        refused.value = null
        scope.launch { chat.detach(attachment) }
    }
}

/** The key that adds pictures from the system's photo picker or any files from its file picker. */
@Composable
private fun AttachKey(enabled: Boolean, pickPhotos: () -> Unit, pickFiles: () -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        KodosiQuietKey(
            AppSymbol.ADD,
            stringResource(R.string.chat_attach),
            { open = true },
            Modifier.testTag("chat.attach"),
            enabled
        )
        KodosiMenu(open, onDismissRequest = { open = false }) {
            KodosiMenuItem(text = { Text(stringResource(R.string.photos)) }, onClick = {
                open = false
                pickPhotos()
            })
            KodosiMenuItem(text = { Text(stringResource(R.string.files)) }, onClick = {
                open = false
                pickFiles()
            })
        }
    }
}

internal val DraftThumbnailSide = 56.dp
private val RemoveReach = 10.dp
private val DraftFileWidth = 176.dp

/**
 * The files of the next message above the composer's words, each with its remove key: a picture as a small view of it
 * and any other file as its icon and name, then a quiet mark for each of the [preparing] files that still get ready.
 */
@Composable
internal fun DraftRow(attached: List<DraftAttachment>, preparing: Int, remove: (DraftAttachment) -> Unit) {
    Row(
        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())
            .padding(start = 7.dp, end = 7.dp + RemoveReach, top = RemoveReach, bottom = 2.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        attached.forEachIndexed { index, attachment ->
            key(attachment) {
                Removable(index, { remove(attachment) }) {
                    when (attachment) {
                        is DraftPicture -> DraftThumbnail(attachment)
                        is DraftFile -> DraftFileChip(attachment)
                    }
                }
            }
        }
        repeat(preparing) { index -> Preparing(index) }
    }
}

@Composable
private fun Preparing(index: Int) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    val words = stringResource(R.string.chat_file)
    Box(
        Modifier.size(DraftThumbnailSide).clip(shape).border(0.5.dp, colors.hairline, shape)
            .testTag("chat.draft.preparing.$index")
            .semantics { contentDescription = words },
        contentAlignment = Alignment.Center
    ) {
        KodosiSpinner()
    }
}

@Composable
private fun DraftThumbnail(picture: DraftPicture) {
    val shape = RoundedCornerShape(Radius.md)
    Image(
        picture.thumbnail,
        stringResource(R.string.chat_picture),
        Modifier.size(DraftThumbnailSide).clip(shape).border(0.5.dp, KodosiTheme.colors.hairline, shape),
        contentScale = ContentScale.Crop
    )
}

@Composable
private fun DraftFileChip(file: DraftFile) {
    val colors = KodosiTheme.colors
    val shape = RoundedCornerShape(Radius.md)
    val name = file.file.name
    Row(
        Modifier.height(DraftThumbnailSide).widthIn(max = DraftFileWidth)
            .background(lerp(colors.lifted, colors.ink, 0.04f), shape).border(0.5.dp, colors.hairline, shape)
            .padding(start = 10.dp, end = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        FileIcon(name, "", 30.dp)
        Text(
            name,
            style = KodosiType.footnote,
            color = colors.ink,
            maxLines = 1,
            overflow = TextOverflow.MiddleEllipsis
        )
    }
}

/** [content] with a small raised key at its corner that removes it from the next message. */
@Composable
private fun Removable(index: Int, remove: () -> Unit, content: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    val removeWords = stringResource(R.string.remove)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed) 0.9f else 1f, snappy(), label = "remove press")
    Box(Modifier.testTag("chat.draft.$index")) {
        content()
        // The key's touch reaches past the corner of the file to take 48 dp.
        Box(
            Modifier.align(Alignment.TopEnd).offset(x = RemoveReach, y = -RemoveReach).size(48.dp)
                .testTag("chat.draft.remove.$index")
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

private val Tile = 24.dp
private val FileTileWidth = 180.dp

/** A small tile for each picture of a message, in a bubble of [fill]. */
@Composable
internal fun PictureTiles(pictures: List<ChatPicture>, fill: Color) {
    val colors = KodosiTheme.colors
    val words = stringResource(R.string.chat_picture)
    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
        repeat(pictures.size) {
            Box(
                Modifier.size(Tile).background(lerp(fill, colors.ink, 0.08f), RoundedCornerShape(Radius.xs))
                    .clearAndSetSemantics { contentDescription = words },
                contentAlignment = Alignment.Center
            ) {
                AppIcon(AppSymbol.PICTURE, Modifier.size(13.dp), tint = colors.inkMuted)
            }
        }
    }
}

/** A small tile with the icon and the name of each other file of a message, in a bubble of [fill]. */
@Composable
internal fun FileTiles(files: List<ChatFile>, fill: Color) {
    val colors = KodosiTheme.colors
    FlowRow(horizontalArrangement = Arrangement.spacedBy(4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        files.forEach { file ->
            Row(
                Modifier.heightIn(min = Tile).widthIn(max = FileTileWidth)
                    .background(lerp(fill, colors.ink, 0.08f), RoundedCornerShape(Radius.xs))
                    .padding(start = 5.dp, end = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                AppIcon(AppSymbol.FILE, Modifier.size(13.dp), tint = colors.inkMuted)
                Text(
                    file.name,
                    style = KodosiType.caption,
                    color = colors.inkMuted,
                    maxLines = 1,
                    overflow = TextOverflow.MiddleEllipsis
                )
            }
        }
    }
}
