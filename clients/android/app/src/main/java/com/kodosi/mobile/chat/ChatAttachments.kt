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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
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
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

sealed class DraftAttachment(val file: File, val bytes: Long, val name: String = file.name) {
    abstract suspend fun discard()
}

class DraftPicture(file: File, bytes: Long, val thumbnail: Painter, name: String) : DraftAttachment(file, bytes, name) {
    override suspend fun discard() {
        withContext(NonCancellable + Dispatchers.IO) { file.delete() }
    }
}

class DraftFile(file: File, bytes: Long) : DraftAttachment(file, bytes) {
    override suspend fun discard() = SentFiles.discard(file)
}

internal object ChatAttachments {
    val MOST: Int by lazy { NativeRuntime.messageFiles() }
    val MOST_BYTES: Long by lazy { NativeRuntime.messageBytes() }

    suspend fun ready(context: Context, uri: Uri, side: Int, tooMany: String): DraftAttachment {
        if (!SentFiles.hasReadGrant(context, uri)) throw RuntimeFailure(context.getString(R.string.file_unreadable))
        // A provider can change its answer between opens or understate its size. Decode only our bounded copy.
        val source = SentFiles.copy(context, uri, SentFiles.MOST_BYTES, tooMany)
        var kept = false
        try {
            if (AgentPictures.decodes(source)) return picture(context, source, side)
            val bytes = withContext(Dispatchers.IO) { source.length() }
            return DraftFile(source, bytes).also { kept = true }
        } finally {
            if (!kept) withContext(NonCancellable) { SentFiles.discard(source) }
        }
    }

    fun fits(attached: List<DraftAttachment>, added: DraftAttachment): Boolean =
        attached.size < MOST && attached.sumOf { it.bytes } + added.bytes <= MOST_BYTES

    suspend fun picture(context: Context, source: File, side: Int, name: String = source.name): DraftPicture {
        val file = AgentPictures.file(context)
        var made = false
        try {
            AgentPictures.ready(context, Uri.fromFile(source), file)
            return withContext(Dispatchers.IO) {
                try {
                    DraftPicture(file, file.length(), BitmapPainter(thumbnail(file, side).asImageBitmap()), name)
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

internal class DockAttachments(
    private val draft: DraftAttachments,
    private val take: (List<Uri>) -> Unit,
    private val pickPhotos: () -> Unit,
    private val pickFiles: () -> Unit,
    private val remove: (DraftAttachment) -> Unit
) {
    val attached get() = draft.items
    val preparing get() = draft.preparing
    var refusal: String?
        get() = draft.refusal
        set(value) {
            draft.refusal = value
        }

    @Composable
    fun Preview() {
        Unfolding(attached.isNotEmpty() || preparing > 0) { DraftRow(attached, preparing, remove) }
    }

    fun composer(enabled: Boolean, sendable: Boolean, ready: Boolean, showPreview: Boolean = true) =
        ComposerAttachments(
            sendable,
            ready,
            take,
            key = { AttachKey(enabled && attached.size + preparing < ChatAttachments.MOST, pickPhotos, pickFiles) },
            attached = { if (showPreview) Preview() }
        )
}

@Composable
internal fun rememberDockAttachments(
    draft: DraftAttachments,
    scope: CoroutineScope = rememberCoroutineScope()
): DockAttachments {
    val context = LocalContext.current.applicationContext
    val side = with(LocalDensity.current) { DraftThumbnailSide.roundToPx() }
    val take: (List<Uri>) -> Unit = { given ->
        scope.launch(start = CoroutineStart.UNDISPATCHED) { draft.add(context, given, side) }
    }
    val photos = rememberLauncherForActivityResult(
        remember { ActivityResultContracts.PickMultipleVisualMedia(ChatAttachments.MOST) },
        take
    )
    val files = rememberLauncherForActivityResult(remember { ActivityResultContracts.OpenMultipleDocuments() }, take)
    return DockAttachments(
        draft,
        take,
        pickPhotos = { photos.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) },
        pickFiles = { files.launch(arrayOf("*/*")) }
    ) { attachment ->
        scope.launch(start = CoroutineStart.UNDISPATCHED) { draft.remove(attachment) }
    }
}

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

@Composable
private fun Removable(index: Int, remove: () -> Unit, content: @Composable () -> Unit) {
    val colors = KodosiTheme.colors
    val removeWords = stringResource(R.string.remove)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val scale by animateFloatAsState(if (pressed && !colors.paper) 0.9f else 1f, snappy(), label = "remove press")
    Box(Modifier.testTag("chat.draft.$index")) {
        content()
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
                }.bezel(colors, CircleShape, if (pressed && colors.paper) colors.well else colors.raised),
                contentAlignment = Alignment.Center
            ) {
                AppIcon(AppSymbol.CLOSE, Modifier.size(10.dp), tint = colors.ink)
            }
        }
    }
}

private val Tile = 24.dp
private val FileTileWidth = 180.dp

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
