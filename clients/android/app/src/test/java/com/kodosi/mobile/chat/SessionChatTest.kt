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
import java.io.File
import java.util.Base64
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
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
    fun theChatKeepsTheAgentsThatItsAgentReachesAndTheOnesThatAPersonNamedOrHandedOver() = runTest {
        watch()
        send(
            """{"snapshot":{"revision":1,"state":"working","facts":{},
              "peers":[{"terminal":"t2","name":"Timber Elk","agent":"copilot","place":"KodosiWebsite"},
                {"terminal":"t3","name":"Slate Wren","agent":"codex"}],
              "items":[{"id":"i1","at":1,"body":{"kind":"person","text":"Ask @Timber Elk for the schema.",
                  "by":{"id":"u1","name":"Ann"},"mentions":[{"name":"Timber Elk","agent":"copilot"}]}},
                {"id":"i2","at":2,"body":{"kind":"person","text":"","handoff":{"name":"Slate Wren"}}}],
              "queued":[{"id":"q1","text":"","handoff":{"name":"Timber Elk","agent":"copilot"}}]}}"""
        )

        val view = chat.view.value
        assertEquals(
            listOf(
                ChatPeer("t2", "Timber Elk", "copilot", "KodosiWebsite"),
                ChatPeer("t3", "Slate Wren", "codex")
            ),
            view.peers
        )
        assertEquals(listOf(ChatMention("Timber Elk", "copilot")), (view.items[0].body as ChatBody.Person).mentions)
        assertEquals(ChatMention("Slate Wren"), (view.items[1].body as ChatBody.Person).handoff)
        assertEquals(ChatMention("Timber Elk", "copilot"), view.queued.single().handoff)

        send(
            """{"update":{"revision":2,"changes":[
              {"change":"peers","peers":[{"terminal":"t3","name":"Slate Wren","agent":"codex","place":"lab"}]},
              {"change":"reset"}]}}"""
        )
        assertEquals(listOf(ChatPeer("t3", "Slate Wren", "codex", "lab")), chat.view.value.peers)
        assertTrue(chat.view.value.items.isEmpty())
    }

    @Test
    fun picturesGoWithTheNextMessageAndNotWithAnAnswerToAQuestion() = runTest {
        watch()
        send(
            """{"snapshot":{"revision":1,"state":"asking","facts":{},"items":[],"asks":[{"id":"a1",
              "body":{"kind":"question","questions":[{"question":"Which database?","options":[{"label":"Local"}]}]}}]}}"""
        )
        val picture = picture()
        assertTrue(chat.attach({ picture }) { _, _ -> true })

        var answered = false
        assertTrue(chat.submit("The staging one", this) { answered = it })
        assertTrue(answered)
        assertEquals("answer", request().string("do"))
        assertEquals(listOf(picture), chat.attached.value)

        send(
            """{"update":{"revision":2,"changes":[{"change":"asks","asks":[]},{"change":"state","state":"working"}]}}"""
        )
        var taken: Boolean? = null
        assertTrue(chat.submit("", this) { taken = it })
        runCurrent()
        val message = sent.last("chat.send")
        assertEquals(pipe, message.string("pipe"))
        assertEquals("", message.string("text"))
        assertEquals(listOf(picture.file.absolutePath), message.paths("pictures"))
        assertEquals(listOf(picture), chat.attached.value)
        sent.reply("chat.send")
        runCurrent()
        assertEquals(true, taken)
        assertTrue(chat.attached.value.isEmpty())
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
    fun aMessageSendsItsPicturesAsPicturesAndItsOtherFilesAsFiles() = runTest {
        watch()
        send("""{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[]}}""")
        val picture = picture()
        val notes = DraftFile(File(folder.newFolder(), "notes.txt").apply { writeText("plan") }, 4)
        assertTrue(chat.attach({ notes }) { _, _ -> true })
        assertTrue(chat.attach({ picture }) { _, _ -> true })

        assertTrue(chat.submit("Read these", this) {})
        runCurrent()
        val message = sent.last("chat.send")
        assertEquals(listOf(picture.file.absolutePath), message.paths("pictures"))
        assertEquals(listOf(notes.file.absolutePath), message.paths("files"))
        sent.reply("chat.send")
        runCurrent()
        assertTrue(chat.attached.value.isEmpty())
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
    fun wordsFromOutsideTheComposerWaitForItInTheOrderTheyCame() {
        chat.write("About plan.md: ")
        chat.write("About notes.md: ")
        assertEquals("About plan.md: About notes.md: ", chat.take())
        assertEquals("", chat.written.value)
    }

    @Test
    fun theChatShowsThePicturesOfMessagesInTheirStepsAndThoseThatTheAgentShowsInTheirOwnRow() = runTest {
        watch()
        send(
            """{"snapshot":{"revision":1,"state":"idle","facts":{},"items":[
              {"id":"i1","at":1,"body":{"kind":"person","text":"Like this?",
                "pictures":[{"name":"$SHOT","width":1920,"height":1080},{}]}},
              {"id":"i2","at":2,"body":{"kind":"tool","tool":{"name":"Read","kind":"read","state":"done",
                "target":"shot.png","pictures":[{"name":"$SCREEN","width":800,"height":600},{"name":"$SHOT"}]}}},
              {"id":"i3","at":3,"body":{"kind":"pictures","pictures":[{"name":"$FOX"}],"text":"A red fox in the snow"}},
              {"id":"i4","at":4,"body":{"kind":"text","text":"Here it is."}},
              {"id":"i5","at":5,"body":{"kind":"turn","end":"done","ms":1200}}],
              "queued":[{"id":"q1","text":"","pictures":[{"name":"$SKETCH","width":3,"height":4}]}]}}"""
        )

        val view = chat.view.value
        assertEquals(
            listOf(ChatPicture(SHOT, 1920, 1080), ChatPicture()),
            (view.items[0].body as ChatBody.Person).pictures
        )
        assertEquals(
            listOf(ChatPicture(SCREEN, 800, 600), ChatPicture(SHOT)),
            (view.items[1].body as ChatBody.Tool).tool.pictures
        )
        val rows = ChatRow.rows(view.items, live = false).map { it.kind }
        assertEquals(
            listOf(
                ChatRow.Kind.Person::class,
                ChatRow.Kind.Work::class,
                ChatRow.Kind.Pictures::class,
                ChatRow.Kind.Answer::class
            ),
            rows.map { it::class }
        )
        assertEquals(ChatRow.Kind.Pictures(listOf(ChatPicture(FOX)), "A red fox in the snow"), rows[2])
        assertEquals(
            listOf(
                ViewedPicture(ChatPicture(SHOT, 1920, 1080)),
                ViewedPicture(ChatPicture(SCREEN, 800, 600)),
                ViewedPicture(ChatPicture(FOX), "A red fox in the snow"),
                ViewedPicture(ChatPicture(SKETCH, 3, 4))
            ),
            viewedPictures(view.items, view.queued)
        )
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

    private fun JsonObject.paths(key: String) = getValue(key).jsonArray.map { it.jsonPrimitive.content }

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
        const val SCREEN = "picture-1111111111111111.png"
        const val FOX = "picture-2222222222222222.webp"
        const val SKETCH = "picture-3333333333333333.jpg"
    }
}
