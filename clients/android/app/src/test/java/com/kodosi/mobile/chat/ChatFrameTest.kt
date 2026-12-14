package com.kodosi.mobile.chat

import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import com.kodosi.mobile.canvas.CanvasStore
import com.kodosi.mobile.runtime.RuntimeJson
import com.kodosi.mobile.runtime.SentCommands
import com.kodosi.mobile.runtime.TestWords
import com.kodosi.mobile.runtime.answer
import com.kodosi.mobile.runtime.event
import com.kodosi.mobile.runtime.string
import java.util.Base64
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatFrameTest {
    @Test
    fun findKeepsTheSelectedToolWhenEarlierMatchesArriveOrDisappear() {
        val hits = listOf(ChatFindHit(0, "reply"), ChatFindHit(1, "one"), ChatFindHit(1, "two"))
        assertEquals(2, hits.matchIndex("two", 1))
        assertEquals(1, hits.drop(1).matchIndex("two", 2))
        assertEquals(1, hits.take(2).matchIndex("two", 2))
        assertEquals(0, hits.matchIndex(null, -1))
        assertEquals(-1, emptyList<ChatFindHit>().matchIndex("two", 1))
    }

    @Test
    fun unfinishedAnswersSurviveReopeningOnlyTheirOriginalForm() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        fun show(destination: String = "one", title: String = "Where?"): QuestionDraft {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                    {"id":"form","body":{"kind":"question","questions":[
                        {"question":"$title","options":[]},{"question":"Route","optional":true,"options":[{"label":"Rail"}]}
                    ]}}
                ]}}""".encodeToByteArray()
            )
            return chat.questions(requireNotNull(chat.view.value.question))
        }
        val draft = show()
        draft.fields[0]!!.setTextAndPlaceCursorAtEnd(" ")
        assertTrue(!draft.complete)
        draft.fields[0]!!.setTextAndPlaceCursorAtEnd(" Zürich 🚃 ")
        assertTrue(draft.complete)
        assertEquals(ChatAnswer.Answers(listOf(listOf("Zürich 🚃"), emptyList())), draft.answers())
        draft.picked[1] = listOf("Rail")
        val restored = show()
        assertTrue(restored.complete)
        assertEquals(ChatAnswer.Answers(listOf(listOf("Zürich 🚃"), listOf("Rail"))), restored.answers())
        val next = show(title = "When?")
        assertTrue(next.fields[0]!!.text.isEmpty() && next.picked.isEmpty())
        next.fields[0]!!.setTextAndPlaceCursorAtEnd("Tomorrow")
        assertTrue(show("two", "When?").fields[0]!!.text.isEmpty())
    }

    @Test
    fun settlingSpeechAndLateSendTapsCannotAnswerAReplacementQuestion() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.opened", """"pipe":"$pipe""""))

        fun question(id: String) {
            chat.receive(
                """{"snapshot":{"destination":"one","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                    {"id":"$id","body":{"kind":"plan","text":"$id","choices":["go"]}}
                ]}}""".encodeToByteArray()
            )
        }
        question("first")
        val target = chat.view.value.target
        val turn = TalkTurn(0)
        turn.hearing("keep original", 1000, true)
        assertEquals(TalkTurn.Step.Wait, turn.askToSend(1010, true))
        question("second")
        val step = turn.settling("keep original", 1100, true) as TalkTurn.Step.Send
        if (!chat.submit(target, step.message)) chat.keep(step.message)
        assertTrue(!chat.submit(target))
        assertEquals("keep original", chat.draft.text.toString())
        assertEquals("second", chat.view.value.question?.id)
        assertEquals(listOf("document.open"), sent.types)
    }

    @Test
    fun closingBeforeTheFirstSnapshotOffersOneRetryWithoutLosingTheDraft() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val old = sent.last("document.open").string("pipe")
        chat.draft.setTextAndPlaceCursorAtEnd("keep this")
        store.receive(event("document.closed", """"pipe":"$old""""))
        assertTrue(chat.view.value.canReopen)
        chat.reopen()
        chat.reopen()
        val current = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.closed", """"pipe":"$old""""))
        assertTrue(current != old && !chat.view.value.canReopen)
        assertEquals(2, sent.types.count { it == "document.open" })
        assertEquals("keep this", chat.draft.text.toString())
    }

    @Test
    fun aSendKeepsTheConversationAtSubmitEvenIfThePipeResetsBeforeDispatch() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.opened", """"pipe":"$pipe""""))
        val first = "01927cb7-97ae-727d-a720-751ee686bbc3"
        val second = "01927cb7-97ae-727d-a720-751ee686bbc4"
        chat.receive(
            """{"snapshot":{"destination":"$first","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.draft.setTextAndPlaceCursorAtEnd("First")
        assertTrue(chat.submit(ChatTarget(first)))
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"reset","destination":"$second"}]}}""".encodeToByteArray()
        )
        testScheduler.runCurrent()
        val request = sent.last("chat.send")
        assertEquals(first, request.string("destination"))
        val requestId = request.string("requestId")
        sent.sink.receive(answer("chat.error", requestId, "chat.send", """"message":"Conversation changed""""))
        testScheduler.runCurrent()
        assertEquals("First", chat.draft.text.toString())
        assertEquals("Conversation changed", chat.unsent.value)
        assertTrue(!chat.submit(ChatTarget(first), "Late dictation"))
        chat.draft.setTextAndPlaceCursorAtEnd("Second")
        assertTrue(chat.submit(ChatTarget(second)))
        testScheduler.runCurrent()
        assertEquals(second, sent.last("chat.send").string("destination"))
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("", chat.draft.text.toString())
    }

    @Test
    fun sendSettlesAfterLeavingTheScreenAndIgnoresOldSavedState() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        chat.restore(null)
        val watching = backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.opened", """"pipe":"$pipe""""))
        chat.receive(
            """{"snapshot":{"destination":"one","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.draft.setTextAndPlaceCursorAtEnd("one message")
        assertTrue(chat.submit(ChatTarget("one")))
        val saved = checkNotNull(chat.attempt.value)
        watching.cancel()
        testScheduler.runCurrent()
        assertTrue(chat.sending.value)
        assertTrue(!chat.submit(ChatTarget("one")))
        assertEquals(listOf("document.open", "chat.send"), sent.types)
        sent.reply("chat.send")
        testScheduler.runCurrent()
        chat.restore(saved)
        assertEquals("", chat.draft.text.toString())
        assertTrue(!chat.sending.value)
        assertEquals(null, chat.attempt.value)
        assertEquals(listOf("document.open", "chat.send", "document.close"), sent.types)
    }

    @Test
    fun restoredAttachmentsCannotSilentlyBecomeATextOnlyRetry() = runTest {
        for (words in listOf("Look at this", "")) {
            val sent = SentCommands()
            val store = CanvasStore(sent.sink, TestWords, backgroundScope)
            val chat = store.chat("session")
            val saved = SessionChat.Attempt("original", words, listOf("photo.jpg", "report.pdf")).saved()
            chat.restore(SessionChat.Attempt.of(saved))
            backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
            val pipe = sent.last("document.open").string("pipe")
            sent.reply("document.open")
            store.receive(event("document.opened", """"pipe":"$pipe""""))
            chat.receive(
                """{"snapshot":{"destination":"one","revision":1,"state":"idle","facts":{},"items":[]}}"""
                    .encodeToByteArray()
            )
            assertEquals(words, chat.draft.text.toString())
            assertTrue(!chat.submit(ChatTarget("one"), "More"))
            assertEquals(listOf("document.open"), sent.types)
            assertEquals(listOf("photo.jpg", "report.pdf"), chat.missingFiles)
            chat.removeMissingFiles()
            assertNull(chat.attempt.value)
            assertTrue(chat.submit(ChatTarget("one"), "More"))
            assertTrue(sent.last("chat.send").string("messageId") != "original")
            sent.reply("chat.send")
            testScheduler.runCurrent()
        }
    }

    @Test
    fun lostSpokenReplyKeepsItsWordsAndRetryIdAndLateSuccessLeavesEditsAlone() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.opened", """"pipe":"$pipe""""))
        chat.receive(
            """{"snapshot":{"destination":"one","revision":1,"state":"idle","facts":{},"items":[]}}"""
                .encodeToByteArray()
        )
        chat.draft.setTextAndPlaceCursorAtEnd("typed   ")
        assertTrue(chat.submit(ChatTarget("one"), "spoken"))
        val id = sent.last("chat.send").string("messageId")
        sent.sink.abandonPending()
        testScheduler.runCurrent()
        assertTrue(chat.submit(ChatTarget("one")))
        assertEquals(id, sent.last("chat.send").string("messageId"))
        assertEquals("typed spoken", chat.draft.text.toString())
        chat.draft.setTextAndPlaceCursorAtEnd("new draft")
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("new draft", chat.draft.text.toString())
        assertTrue(chat.submit(ChatTarget("one")))
        chat.draft.edit { append("  indented") }
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("  indented", chat.draft.text.toString())
        assertTrue(chat.submit(ChatTarget("one")))
        chat.draft.edit { append(" and") }
        sent.reply("chat.send")
        testScheduler.runCurrent()
        assertEquals("and", chat.draft.text.toString())
    }

    @Test
    fun canvasWordsJoinTheSameDraftEvenWithNoChatScreen() = runTest {
        val store = CanvasStore(SentCommands().sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        chat.draft.setTextAndPlaceCursorAtEnd("Review")
        chat.write("the selected passage")
        assertEquals("Review the selected passage", chat.draft.text.toString())
        assertTrue(chat.focusDraft)
        store.reset()
        chat.write("Late text")
        assertEquals("", chat.draft.text.toString())
        assertTrue(!chat.submit(ChatTarget("one")))
    }

    @Test
    fun controlsUseTheVisibleConversationAndTheLatestStreamedRevision() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.opened", """"pipe":"$pipe""""))
        val destination = "01927cb7-97ae-727d-a720-751ee686bbc3"
        chat.receive(
            """{"snapshot":{"destination":"$destination","revision":7,"state":"working","facts":{},
                "items":[{"id":"a","at":1,"body":{"kind":"text","text":"Hi","live":true}}],
                "peers":[{"terminal":"other","name":"Review","agent":"codex"}],
                "settings":[{"key":"mode","kind":"choice","label":"Mode","value":"ask","options":["ask","auto"]}]}}"""
                .encodeToByteArray()
        )
        chat.receive(
            """{"update":{"revision":8,"changes":[{"change":"text","id":"a","text":"!"}]}}""".encodeToByteArray()
        )
        fun control(name: String) = Base64.getDecoder().decode(sent.last("document.send").string("data")).let {
            val action = RuntimeJson.parseToJsonElement(it.decodeToString()).jsonObject
            assertEquals(name, action.string("do"))
            assertEquals(destination, action.string("destination"))
            action
        }
        chat.stop()
        assertEquals("8", control("stop").string("revision"))
        val peer = chat.view.value.peers.single()
        assertTrue(!chat.handOff(peer.copy(terminal = "removed")))
        assertTrue(chat.handOff(peer))
        control("handOff")
        chat.askSettings()
        control("settings")
        val setting = chat.view.value.settings.single()
        chat.set(setting, "auto")
        control("set")
        chat.set(setting, "ask")
        assertEquals("auto", chat.view.value.settings.single().value)
    }

    @Test
    fun approvalsKeepTheDurationOfARuleSeparateFromItsSubject() {
        for (session in listOf(true, false)) {
            val permission = RuntimeJson.decodeFromString<AskBody>(
                """{"kind":"permission","tool":{"kind":"command","name":"shell","state":"asking"},
                    "always":{"kind":"rule","text":"python3","session":$session}}"""
            ) as AskBody.Permission
            assertEquals(AskAlways.Rule("python3", session), permission.always)
        }
    }

    @Test
    fun answersAdvanceTheCardAndComposerTogetherBeforeConfirmation() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.opened", """"pipe":"$pipe""""))
        chat.receive(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                {"id":"first","body":{"kind":"plan","text":"Read","choices":["go"]}},
                {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
            ]}}""".encodeToByteArray()
        )
        val first = requireNotNull(chat.view.value.displayedQuestion)
        assertTrue(!chat.answer(chat.view.value.asks[1], ChatAnswer.Plan(PlanChoice.GO)))
        assertTrue(chat.answer(first, ChatAnswer.Deny(null)))
        assertEquals("second", chat.view.value.displayedQuestion?.id)
        assertEquals(chat.view.value.displayedQuestion, chat.view.value.question)
        assertTrue(!chat.answer(first, ChatAnswer.Plan(PlanChoice.GO)))
        chat.draft.setTextAndPlaceCursorAtEnd("Only read")
        assertTrue(chat.submit(chat.view.value.target))
        assertEquals(ChatAnswer.Deny("Only read"), chat.view.value.answers["second"])
        assertEquals("second", chat.view.value.displayedQuestion?.id)
        assertEquals(null, chat.view.value.question)
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"asks","asks":[{"id":"native","body":{"kind":"terminal"}}]}]}}"""
                .encodeToByteArray()
        )
        assertEquals(AskBody.Terminal, chat.view.value.displayedQuestion?.body)
        assertTrue(!chat.view.value.canCompose)
        chat.draft.setTextAndPlaceCursorAtEnd("Private")
        assertTrue(!chat.submit(chat.view.value.target))
    }

    @Test
    fun reconnectRecoversOnlyUnconfirmedRepliesInQuestionOrder() = runTest {
        val sent = SentCommands()
        val store = CanvasStore(sent.sink, TestWords, backgroundScope)
        val chat = store.chat("session")
        backgroundScope.launch(start = CoroutineStart.UNDISPATCHED) { chat.watch() }
        val pipe = sent.last("document.open").string("pipe")
        sent.reply("document.open")
        store.receive(event("document.opened", """"pipe":"$pipe""""))

        fun show(destination: String = "one", first: String = "Read") {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                    {"id":"first","body":{"kind":"plan","text":"$first","choices":["go"]}},
                    {"id":"second","body":{"kind":"plan","text":"Write","choices":["go"]}}
                ]}}""".encodeToByteArray()
            )
        }

        fun reply(text: String) {
            chat.draft.setTextAndPlaceCursorAtEnd(text)
            assertTrue(chat.submit(chat.view.value.target))
        }
        show()
        reply("Wait")
        reply("Do not write")
        show()
        assertEquals("Wait", chat.draft.text.toString())
        assertEquals(2, sent.types.count { it == "document.send" })
        assertTrue(chat.submit(chat.view.value.target))
        assertEquals("Do not write", chat.draft.text.toString())
        assertTrue(chat.submit(chat.view.value.target))
        chat.draft.setTextAndPlaceCursorAtEnd("My newer draft")
        show()
        assertEquals("My newer draft", chat.draft.text.toString())
        reply("For the old plan")
        show(first = "Publish")
        assertTrue(chat.draft.text.isEmpty())
        reply("For this conversation")
        show(destination = "two", first = "Publish")
        assertTrue(chat.draft.text.isEmpty())
        assertEquals(6, sent.types.count { it == "document.send" })

        val closed = """{"update":{"revision":2,"changes":[{"change":"asks","asks":[]}]}}""".encodeToByteArray()
        for (edited in listOf(false, true)) {
            show()
            reply("For review")
            show()
            assertEquals("For review", chat.draft.text.toString())
            assertTrue("first" in chat.view.value.unconfirmed)
            if (edited) chat.draft.setTextAndPlaceCursorAtEnd("My changes")
            chat.receive(closed)
            assertTrue(chat.view.value.unconfirmed.isEmpty())
            assertEquals(if (edited) "My changes" else "", chat.draft.text.toString())
        }
        assertEquals(8, sent.types.count { it == "document.send" })

        show()
        reply("Check")
        reply("Keep")
        val rejected = """{"answerRejected":"first"}""".encodeToByteArray()
        chat.receive(rejected)
        assertEquals("Check", chat.draft.text.toString())
        assertEquals("first", chat.view.value.question?.id)
        assertEquals(ChatAnswer.Deny("Keep"), chat.view.value.answers["second"])
        chat.draft.setTextAndPlaceCursorAtEnd("Edit")
        chat.receive(rejected)
        assertEquals("Edit", chat.draft.text.toString())
        assertEquals(10, sent.types.count { it == "document.send" })
    }

    @Test
    fun aDelayedMenuCannotWriteToANewConversationOrAnswerAQuestion() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        fun show(destination: String, asks: String = "[]") {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"idle","facts":{},"items":[],"asks":$asks}}"""
                    .encodeToByteArray()
            )
        }
        show("one")
        var talking = false
        val menu = chat.messageActions("one") { talking }
        menu.reuse("First")
        assertEquals("First", chat.draft.text.toString())
        chat.draft.setTextAndPlaceCursorAtEnd("")
        talking = true
        menu.quote("During voice input")
        talking = false
        show("one", """[{"id":"question","body":{"kind":"plan","text":"Read","choices":["go"]}}]""")
        menu.reuse("Late")
        menu.quote("Later")
        assertTrue(chat.draft.text.isEmpty())
        show("two")
        menu.reuse("First")
        menu.quote("First")
        assertTrue(chat.draft.text.isEmpty())
        chat.messageActions("two") { false }.quote("Second")
        assertEquals("> Second\n\n", chat.draft.text.toString())
    }

    @Test
    fun aStaleApprovalCannotAnswerAChangedPlanAfterReconnecting() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        fun show(plan: String) {
            chat.receive(
                """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"asking","facts":{},"items":[],"asks":[
                    {"id":"plan","body":{"kind":"plan","text":"$plan","choices":["go"]}}
                ]}}""".encodeToByteArray()
            )
        }
        show("Read the report")
        val earlier = requireNotNull(chat.view.value.question)
        show("Publish the report")
        chat.answer(earlier, ChatAnswer.Plan(PlanChoice.GO))
        assertEquals(AskBody.Plan("Publish the report", listOf(PlanChoice.GO)), chat.view.value.question?.body)
    }

    @Test
    fun reconnectKeepsTheLiveRowButAReplacementConversationCannotRewriteIt() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        fun show(destination: String, words: String) {
            chat.receive(
                """{"snapshot":{"destination":"$destination","revision":1,"state":"working","facts":{},"items":[
                    {"id":"a","at":1,"body":{"kind":"text","text":"$words","live":true}}
                ]}}""".encodeToByteArray()
            )
        }
        chat.draft.setTextAndPlaceCursorAtEnd("Keep my words")
        show("one", "Here")
        val old = checkNotNull(chat.writing("a"))
        show("one", "Here again")
        assertTrue(chat.writing("a") === old)
        show("two", "Elsewhere")
        assertEquals("Here again", old.text)
        assertEquals("Elsewhere", chat.writing("a")?.text)
        assertEquals("Keep my words", chat.draft.text.toString())
    }

    @Test
    fun helpersCanOutliveTheTurnAndLeaveWhenTheConversationChanges() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        chat.receive(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"idle","facts":{},"items":[],
                "helpers":[{"id":"child:a","name":"check","task":"small","steps":0,"said":""}]}}""".encodeToByteArray()
        )
        assertEquals(listOf("check"), chat.view.value.helpers.map { it.name })
        chat.receive(
            """{"update":{"revision":2,"changes":[{"change":"helpers","helpers":[
                {"id":"child:b","name":"review","task":"large","steps":1,"said":"Ready"}
            ]}]}}""".encodeToByteArray()
        )
        assertEquals(listOf("Ready"), chat.view.value.helpers.map { it.said })
        chat.receive(
            """{"update":{"revision":3,"changes":[
                {"change":"reset","destination":"01927cb7-97ae-727d-a720-751ee686bbc4"}
            ]}}""".encodeToByteArray()
        )
        assertTrue(chat.view.value.helpers.isEmpty())
    }

    @Test
    fun commandPreviewAndPlanGrowIndependentlyWithoutSplittingEmoji() {
        val snapshot = RuntimeJson.decodeFromString<ChatFrame>(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
                {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
                 "detail":{"kind":"command","command":"list","output":"🙂a middle","background":true}}}},
                {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":"α"}}}}
            ]}}"""
        ).snapshot!!
        val update = RuntimeJson.decodeFromString<ChatFrame>(
            """{"update":{"revision":2,"changes":[
                {"change":"toolText","id":"c","text":"🧑β","clip":{"head":3,"tail":3,"separator":"\n…\n"}},
                {"change":"toolText","id":"p","text":"β"}
            ]}}"""
        ).update!!
        val tools = requireNotNull(snapshot.applying(update)).items.map { (it.body as ChatBody.Tool).tool.detail }
        assertEquals(ChatToolDetail.Command("list", "🙂a\n…\n🧑β", background = true), tools[0])
        assertEquals(ChatToolDetail.Plan("αβ"), tools[1])
    }

    @Test
    fun searchTracksPlansAndClippedOutputWithoutReplacingTheTranscript() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        chat.receive(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
                {"id":"c","at":1,"body":{"kind":"tool","tool":{"name":"shell","kind":"command","state":"running",
                 "detail":{"kind":"command","command":"list","output":""}}}},
                {"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"running","detail":{"kind":"plan","text":""}}}}
            ]}}""".encodeToByteArray()
        )
        val empty = chat.view.value
        chat.receive(
            """{"update":{"revision":2,"changes":[
                {"change":"toolText","id":"c","text":"before"},{"change":"toolText","id":"p","text":"first"}
            ]}}""".encodeToByteArray()
        )
        val shown = chat.view.value
        assertTrue(empty !== shown)
        val itemsBefore = shown.chat!!.items
        val rows = ChatRow.rows(itemsBefore, live = true)
        val folded = ChatRow.rows(itemsBefore.reversed(), live = true)
        fun matches(query: String, history: List<ChatRow> = rows) = history.flatMapIndexed { index, row ->
            row.findHits(index, query, includeLive = true)
        }.filter { it.matches(query, chat::writing) }.map { it.targetId }
        assertEquals(listOf("c"), matches("before"))
        assertTrue(matches("second").isEmpty())
        chat.receive(
            """{"update":{"revision":3,"changes":[
                {"change":"toolText","id":"c","text":"second","clip":{"head":0,"tail":6,"separator":""}},
                {"change":"toolText","id":"p","text":" second"}
            ]}}""".encodeToByteArray()
        )
        assertTrue(shown === chat.view.value)
        assertTrue(matches("before").isEmpty())
        assertEquals(listOf("c"), matches("list"))
        assertEquals(listOf("c", "p"), matches("SECOND"))
        assertEquals(listOf("p", "c"), matches("SECOND", folded))
        chat.receive(
            """{"update":{"revision":4,"changes":[
                {"change":"toolText","id":"p","text":" third"},{"change":"state","state":"working"}
            ]}}""".encodeToByteArray()
        )
        assertEquals("first second third", chat.writing("p")?.text)
        chat.receive(
            """{"update":{"revision":5,"changes":[
                {"change":"item","item":{"id":"p","at":2,"body":{"kind":"tool","tool":{"name":"plan","kind":"plan","state":"done",
                 "detail":{"kind":"plan","text":"final"}}}}}
            ]}}""".encodeToByteArray()
        )
        assertEquals(null, chat.writing("p"))
        val items = chat.view.value.chat!!.items
        val tools = items.map { (it.body as ChatBody.Tool).tool.detail }
        assertEquals(ChatToolDetail.Command("list", "second"), tools[0])
        assertEquals(ChatToolDetail.Plan("final"), tools[1])
    }

    @Test
    fun earlierMessagesDoNotRestartTheStreamingReply() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        chat.receive(
            """{"snapshot":{"destination":"one","revision":1,"state":"working","facts":{},"items":[
                {"id":"b","at":2,"body":{"kind":"text","text":"Here","live":true}}
            ]}}""".encodeToByteArray()
        )
        val writing = checkNotNull(chat.writing("b"))
        chat.receive(
            """{"update":{"revision":2,"changes":[
                {"change":"insert","index":0,"items":[{"id":"a","at":1,"body":{"kind":"text","text":"Checking."}}]},
                {"change":"text","id":"b","text":" again"}
            ]}}""".encodeToByteArray()
        )
        assertEquals(listOf("a", "b"), chat.view.value.chat?.items?.map { it.id })
        assertTrue(chat.writing("b") === writing)
        assertEquals("Here again", writing.text)
        chat.receive(
            """{"update":{"revision":3,"changes":[
                {"change":"insert","index":4,"items":[]},
                {"change":"text","id":"b","text":" wrong"}
            ]}}""".encodeToByteArray()
        )
        assertTrue(!chat.view.value.linked)
        assertEquals("Here again", writing.text)
    }

    @Test
    fun publicRepliesRemainVisibleBetweenCommands() = runTest {
        val chat = CanvasStore(SentCommands().sink, TestWords, backgroundScope).chat("session")
        val replay = checkNotNull(javaClass.getResourceAsStream("/replies.jsonl"))
        val frames = replay.bufferedReader().readLines().iterator()
        fun next(): List<ChatRow> {
            chat.receive(frames.next().encodeToByteArray())
            val view = chat.view.value
            return ChatRow.rows(view.items, view.working)
        }
        next()
        assertNull(chat.view.value.now)
        val live = next()
        assertEquals(ChatNow.Retrying, chat.view.value.now)
        val closed = next()
        assertNull(chat.view.value.now)
        assertEquals(closed, next())
        val first = listOf("intro", "work.first", "middle")
        assertEquals(first + "work.third", live.map { it.id })
        assertEquals(first + listOf("middle:sources", "work.third", "final"), closed.map { it.id })
        assertEquals(ChatRow.Kind.Answer("The first sample is ready.", true), live[2].kind)
        assertEquals(ChatRow.Kind.Answer("The first sample is ready.", false), closed[2].kind)
        assertEquals(live.take(2), closed.take(2))
        assertEquals(live.last(), closed[4])
        assertEquals(ChatRow.Kind.Answer("I can help with that.", false), live.first().kind)
        assertEquals(
            ChatRow.Kind.Answer("Both checks are complete.", false, ChatRow.End(ms = 42000)),
            closed.last().kind
        )
        val interrupted = next()
        assertEquals(listOf("intro", "work.first", "foot.intro"), interrupted.map { it.id })
        assertEquals(
            ChatRow.Kind.Ended(ChatRow.End(TurnEnd.STOPPED), "I can help with that."),
            interrupted.last().kind
        )
    }

    @Test
    fun streamedReasoningAndAnswerKeepTheirOwnTextAndPositionAmongResults() {
        val snapshot = RuntimeJson.decodeFromString<ChatFrame>(
            """{"snapshot":{"destination":"01927cb7-97ae-727d-a720-751ee686bbc3","revision":1,"state":"working","facts":{},"items":[
                {"id":"r","at":1,"body":{"kind":"reasoning","text":"One","live":true}},
                {"id":"f","at":2,"body":{"kind":"canvasFile","key":"/shown/report.md","name":"report.md"}},
                {"id":"a","at":3,"body":{"kind":"text","text":"An","live":true}},
                {"id":"s","at":4,"body":{"kind":"sources","sources":[{"label":"Docs","url":"https://example.org/"}]}}
            ]}}"""
        ).snapshot!!
        val update = RuntimeJson.decodeFromString<ChatFrame>(
            """{"update":{"revision":2,"changes":[
                {"change":"text","id":"r","text":" thought"},{"change":"text","id":"a","text":" answer"},
                {"change":"state","state":"idle"}
            ]}}"""
        ).update!!
        val received = requireNotNull(snapshot.applying(update))
        val rows = ChatRow.rows(received.items, live = false)
        assertEquals(listOf("work.r", "a", "f", "s", "foot.a"), rows.map { it.id })
        val trail = rows[0].kind as ChatRow.Kind.Work
        assertEquals(listOf("r"), trail.items.map { it.id })
        assertEquals("An answer", (rows[1].kind as ChatRow.Kind.Answer).text)
        assertEquals(ChatRow.Kind.CanvasFile("/shown/report.md", "report.md"), rows[2].kind)
        assertEquals("https://example.org/", (rows[3].kind as ChatRow.Kind.Sources).sources.single().url)
        assertEquals("An answer", (rows[4].kind as ChatRow.Kind.Ended).words)
        assertEquals(listOf(ChatFindHit(0, "r")), rows[0].findHits(0, "thought"))
        assertEquals(listOf(ChatFindHit(3, "s")), rows[3].findHits(3, "example.org"))
    }
}
