package com.kodosi.mobile.share

import android.content.ClipData
import android.content.ContentValues
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.provider.MediaStore
import androidx.core.net.toUri
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.kodosi.mobile.AndroidWords
import com.kodosi.mobile.account.AccountState
import com.kodosi.mobile.account.Device
import com.kodosi.mobile.chat.ChatAttachments
import com.kodosi.mobile.chat.DraftFile
import com.kodosi.mobile.chat.DraftPicture
import com.kodosi.mobile.dosi.DosiComputer
import com.kodosi.mobile.dosi.DosiStore
import com.kodosi.mobile.runtime.CommandSink
import com.kodosi.mobile.runtime.Ffi
import com.kodosi.mobile.runtime.RuntimeEvent
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.fields
import com.kodosi.mobile.runtime.string
import com.kodosi.mobile.runtime.strings
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.joinAll
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

@RunWith(AndroidJUnit4::class)
class ShareTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val read = Intent.FLAG_GRANT_READ_URI_PERMISSION
    private val computer = DosiComputer("chosen", "Chosen")
    private val account = AccountState(
        userId = "owner",
        localDeviceEnrolled = true,
        devices = listOf(Device("chosen", "Chosen"), Device("other", "Other")),
        onlineHosts = setOf("chosen", "other")
    )

    @Test
    fun aCaptionDoesNotAdmitAnUngrantedOrPrivateFile() {
        val own = "content://${context.packageName}.files/preview/private".toUri()
        val intent = Intent(Intent.ACTION_SEND).setType("*/*")
            .putExtra(Intent.EXTRA_TEXT, "Shared caption").addFlags(read)
        val content = "content://media/external/downloads/1".toUri()
        for ((uri, allowed) in listOf(content to false, own to true, Uri.fromFile(context.filesDir) to true)) {
            intent.putExtra(Intent.EXTRA_STREAM, uri)
            assertThrows(IllegalArgumentException::class.java) {
                IncomingShare.read(context, intent, "owner") { allowed }
            }
        }
        intent.putExtra(Intent.EXTRA_STREAM, content).removeFlags(read)
        assertThrows(IllegalArgumentException::class.java) { IncomingShare.read(context, intent, "owner") { true } }
    }

    @Test
    fun oversizedSharedTextIsRefusedRatherThanTruncated() {
        val caption = "界".repeat(8192)
        val intent = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, caption)
        val share = IncomingShare.read(context, intent, "owner") { false }
        assertEquals(caption, share.text)
        assertThrows(IncomingShare.TextTooLong::class.java) { share.combine("extra note") }
        intent.putExtra(Intent.EXTRA_TEXT, caption + "!")
        assertThrows(IncomingShare.TextTooLong::class.java) { IncomingShare.read(context, intent, "owner") { false } }
    }

    @Test
    fun directShareShortcutMapsToDosiOrNamedSessionOnly() {
        val dosiIntent = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, "hi")
            .putExtra(Intent.EXTRA_SHORTCUT_ID, ShareShortcuts.DOSI)
        assertEquals(
            ShareDestination.Dosi(null),
            IncomingShare.read(context, dosiIntent, "owner") { false }.directDestination
        )
        val sessionIntent = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, "hi")
            .putExtra(Intent.EXTRA_SHORTCUT_ID, "${ShareShortcuts.SESSION_PREFIX}sess-42")
        assertEquals(
            ShareDestination.Session("sess-42"),
            IncomingShare.read(context, sessionIntent, "owner") { false }.directDestination
        )
        val unknownIntent = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, "hi")
            .putExtra(Intent.EXTRA_SHORTCUT_ID, "talk")
        assertNull(IncomingShare.read(context, unknownIntent, "owner") { false }.directDestination)
    }

    @Test
    fun onlyAnAcknowledgedSendConsumesThePrivateCopies() = runBlocking {
        val resolver = context.contentResolver
        val uris = mutableListOf<Uri>()
        fun document(name: String, mime: String): Uri {
            val metadata = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
            }
            val uri = requireNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, metadata))
            uris += uri
            context.grantUriPermission(context.packageName, uri, read)
            return uri
        }
        try {
            val pdf = document("share-contract.pdf", "application/pdf")
            resolver.openOutputStream(pdf)!!.use { it.write("%PDF-1.7\nfixture".encodeToByteArray()) }
            val photo = document("share-contract.png", "image/png")
            val bitmap = Bitmap.createBitmap(2, 2, Bitmap.Config.ARGB_8888)
            resolver.openOutputStream(photo)!!.use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
            bitmap.recycle()
            val intent = Intent(Intent.ACTION_SEND_MULTIPLE).setType("*/*").addFlags(read)
                .putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(uris))
                .putExtra(Intent.EXTRA_TEXT, "Shared caption").apply {
                    clipData = ClipData("shared", arrayOf("*/*"), ClipData.Item("Shared caption", null, pdf)).apply {
                        addItem(ClipData.Item(photo))
                    }
                }
            assertThrows(IllegalArgumentException::class.java) {
                IncomingShare.read(context, intent, "owner") { it != pdf }
            }
            val share = IncomingShare.read(context, intent, "owner", uris::contains)
            assertEquals("Shared caption", share.text)
            assertEquals(uris, share.streams)
            withContext(Dispatchers.Main) { submit(share) }
        } finally {
            uris.forEach {
                context.revokeUriPermission(it, read)
                resolver.delete(it, null, null)
            }
        }
    }

    private suspend fun submit(share: IncomingShare) = coroutineScope {
        val seen = mutableListOf<JsonObject>()
        val commands = CommandSink(AndroidWords(context))
        commands.transport = { bytes ->
            seen += RuntimeJson.parseToJsonElement(bytes.decodeToString()).jsonObject
            Ffi.OK
        }
        commands.setAccount("owner", 1)
        fun reply(refused: Boolean = false) {
            val id = seen.last().string("requestId")
            val body = fields("operation" to "dosi.send", "requestId" to id, "refused" to refused)
            commands.receive(RuntimeEvent(if (refused) "dosi.error" else "dosi.result", "owner", 1, body))
        }
        val store = DosiStore(commands, this)
        val draft = store.draft
        suspend fun settled() = draft.scope.coroutineContext[Job]!!.children.toList().joinAll()
        try {
            val last = fields("device" to "other", "name" to "Other")
            val snapshot = fields("state" to "idle", "shared" to true, "last" to last)
            store.receive(RuntimeEvent("dosi.snapshot", "owner", 1, fields("dosi" to snapshot)))
            store.pick(computer.device)
            val staged = share.streams.map { ChatAttachments.ready(context, it, 32, "too many") }
            draft.restore(share.text, staged, null)
            assertEquals(share.text, draft.words.text.toString())
            val file = draft.attachments.items.filterIsInstance<DraftFile>().single().file
            val picture = draft.attachments.items.filterIsInstance<DraftPicture>().single().file
            store.submit(account)
            assertTrue(seen.isEmpty())
            val canvas = fields(
                "id" to "canvas", "incarnationId" to "one", "kind" to "remote", "name" to "Dosi", "dosi" to true,
                "hostDeviceId" to "chosen", "isOwner" to true, "ownerUserId" to "owner", "status" to "running",
                "connectionState" to "connected", "working" to false
            )
            store.receive(RuntimeEvent("dosi.canvases", "owner", 1, fields("canvases" to listOf(canvas))))
            store.submit(account.copy(onlineHosts = setOf("other")))
            assertTrue(seen.isEmpty())
            val standalone = launch(start = CoroutineStart.UNDISPATCHED) { store.send(share.text, computer) }
            reply()
            standalone.join()
            assertFalse("files" in seen.single() || "pictures" in seen.single())
            draft.words.edit { replace(0, length, "") }
            store.submit(account)
            assertEquals("", seen.last().string("text"))
            assertEquals("chosen", seen.last().string("device"))
            assertEquals(listOf(file.absolutePath), seen.last().strings("files"))
            assertEquals(listOf(picture.absolutePath), seen.last().strings("pictures"))
            reply(refused = true)
            settled()
            assertEquals(listOf(file, picture), draft.attachments.items.map { it.file })
            assertTrue(file.exists() && picture.exists())
            assertEquals(2, seen.size)
            store.submit(account)
            reply()
            settled()
            assertTrue(draft.attachments.items.isEmpty())
            assertFalse(file.exists() || picture.exists())
        } finally {
            draft.close()
        }
    }
}
