package com.kodosi.mobile.chat

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.painter.ColorPainter
import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.TestWords
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import java.util.Base64
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

@OptIn(ExperimentalCoroutinesApi::class)
class SessionChatTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val sent = SentCommands()
    private val store = CanvasStore(sent.sink, TestWords)
    private val chat = store.chat("terminal")
    private var pipe = ""
    private var sequence = 0

    @Test
    fun aChangeThatWentMissingMakesTheChatAskItsComputerForTheChatAgain() = runTest {
        watch()
        send("""{"snapshot":{"revision":2,"state":"idle","facts":{},"items":[]}}""")
        send(
            """{"update":{"revision":4,"changes":[{"change":"item","item":{"id":"i5","at":5,
              "body":{"kind":"text","text":"Late"}}}]}}"""
        )

        assertTrue(chat.view.value.items.isEmpty())
        assertFalse(chat.view.value.linked)
        assertEquals(listOf("document.close", "document.open"), sent.types.takeLast(2))
        assertEquals(pipe, sent.last("document.close").string("pipe"))
        assertEquals(pipe, sent.last("document.open").string("pipe"))
        opened()
        send(
            """{"snapshot":{"revision":4,"state":"idle","facts":{},"items":[{"id":"i5","at":5,
              "body":{"kind":"text","text":"Late"}}]}}"""
        )
        assertEquals(listOf("i5"), chat.view.value.items.map { it.id })
        assertTrue(chat.view.value.linked)
    }

    @Test
    fun aQuestionThatTheHostStillAsksAfterABreakOfThePipeTakesAnAnswerAgain() = runTest {
        watch()
        val asking =
            """{"snapshot":{"revision":1,"state":"asking","facts":{},"items":[],"asks":[{"id":"a1","item":"i2",
              "body":{"kind":"permission","tool":{"name":"Bash","kind":"command","state":"asking",
                "target":"make test"}}}]}}"""
        send(asking)
        chat.answer(chat.view.value.question!!, ChatAnswer.Allow)
        assertNull(chat.view.value.question)
        store.receive(event("document.lost", """"pipe":"$pipe""""))
        opened()
        send(asking)

        assertEquals("a1", chat.view.value.question?.id)
    }

    @Test
    fun aMessageThatDidNotGoKeepsItsPicturesItsIdAndSaysWhy() = runTest {
        watch()
        send("""{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}""")
        val picture = picture()
        assertTrue(chat.attach({ picture }) { _, _ -> true })
        chat.draft = "What is on it?"

        var taken: Boolean? = null
        assertTrue(chat.submit(chat.draft, this) { taken = it })
        assertFalse("one message at a time", chat.submit("And this?", this) {})
        val lost = failed()

        assertEquals(false, taken)
        assertEquals(listOf(picture), chat.attached.value)
        assertEquals("The message did not go out.", chat.unsent.value)
        assertTrue(chat.submit(chat.draft, this) {})
        assertEquals("the same draft is the same message", lost, failed())
        chat.draft = "What is on it now?"
        assertTrue(chat.submit(chat.draft, this) {})
        assertNotEquals("an edited draft is another message", lost, failed())
    }

    @Test
    fun aDraftThatCameBackAfterTheSystemEndedTheAppKeepsTheIdOfItsMessage() = runTest {
        watch()
        send("""{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}""")
        chat.draft = "continue"
        assertTrue(chat.submit(chat.draft, this) {})
        val lost = failed()
        val kept = chat.attempt.value?.saved()

        val restarted = store.chat("restarted")
        watch(restarted)
        send("""{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}""")
        restarted.resume("continue", kept?.let { SessionChat.Attempt.of(it) })
        assertTrue(restarted.submit(restarted.draft, this) {})

        assertEquals(lost, failed())
    }

    @Test
    fun theViewsOfAPictureShareOneRequestWhichGoesOnceTheChatOpensAndAgainOnceItOpensAnewAfterItFailed() = runTest {
        val key = PictureKey(SHOT, small = true, 240, 180, fills = true)
        val shown = List(2) { mutableListOf<ImageBitmap?>() }
        val views = shown.map { into -> backgroundScope.launch { chat.picture(key).collect { into += it } } }
        runCurrent()
        assertFalse("chat.picture" in sent.types)

        watch()
        send("""{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}""")
        runCurrent()
        val request = sent.last("chat.picture")
        assertEquals(listOf(pipe, SHOT, "true"), listOf("pipe", "name", "small").map(request::string))
        views[0].cancel()
        runCurrent()
        assertEquals(2, sent.types.count { it == "chat.picture" })
        lost(sent.last("chat.picture"))
        assertEquals(listOf<ImageBitmap?>(null), shown[1])

        store.receive(event("document.lost", """"pipe":"$pipe""""))
        opened()
        runCurrent()
        assertEquals(2, sent.types.count { it == "chat.picture" })
        send("""{"snapshot":{"revision":2,"state":"idle","facts":{},"items":[]}}""")
        runCurrent()
        assertEquals(3, sent.types.count { it == "chat.picture" })
        lost(sent.last("chat.picture"))
        assertEquals(listOf<ImageBitmap?>(null, null), shown[1])
    }

    private fun TestScope.lost(request: JsonObject) {
        sent.sink.receive(
            answer(
                "chat.error",
                request.string("requestId"),
                "chat.picture",
                """"message":"This picture is no longer available.""""
            )
        )
        runCurrent()
    }

    private fun TestScope.failed(): String {
        runCurrent()
        val message = sent.last("chat.send")
        sent.sink.receive(
            answer(
                "chat.error",
                message.string("requestId"),
                "chat.send",
                """"message":"The message did not go out.""""
            )
        )
        runCurrent()
        return message.string("messageId")
    }

    private fun picture(): DraftPicture {
        val file = folder.newFile().apply { writeBytes(byteArrayOf(1, 2, 3)) }
        return DraftPicture(file, 3, ColorPainter(Color.Black))
    }

    private fun request(): JsonObject = RuntimeJson.parseToJsonElement(
        Base64.getDecoder().decode(sent.last("document.send").string("data")).decodeToString()
    ).jsonObject

    private fun TestScope.watch(watched: SessionChat = chat) {
        backgroundScope.launch { watched.watch() }
        runCurrent()
        pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        runCurrent()
        opened()
    }

    private fun opened() {
        sequence = 0
        store.receive(event("document.opened", """"pipe":"$pipe""""))
    }

    private fun send(frame: String) {
        val compact = RuntimeJson.parseToJsonElement(frame).toString()
        val data = Base64.getEncoder().encodeToString(compact.encodeToByteArray())
        store.receive(
            event("document.frame", """"pipe":"$pipe","sequence":$sequence,"more":false,"data":"$data"""")
        )
        sequence++
    }

    private companion object {
        const val SHOT = "picture-0a1b2c3d4e5f6a7b.png"
    }
}
