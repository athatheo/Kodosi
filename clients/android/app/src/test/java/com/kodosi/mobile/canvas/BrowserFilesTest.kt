package com.kodosi.mobile.canvas

import com.kodosi.mobile.runtime.fields
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.test.runTest
import kotlinx.serialization.json.JsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class BrowserFilesTest {
    private val files = BrowserFiles()
    private val request = fields("id" to "first", "several" to true)
    private val replacement = fields("id" to "next", "several" to false)
    private val sent = mutableListOf<JsonObject>()

    @Test
    fun waitsForTheReturningWatchBeforeCopyingAnyFiles() = runTest {
        files.received(request)
        assertTrue(files.begin(request))
        assertFalse(files.begin(request))
        files.disconnected()
        val copied = mutableListOf<String>()
        val answer = async(start = CoroutineStart.UNDISPATCHED) {
            files.finish(listOf("a", "b"), sent::add) {
                copied += it
                it
            }
        }
        assertTrue(copied.isEmpty())
        assertEquals(fields("type" to "watch", "chooser" to "first"), files.watch(fields("type" to "watch")))
        files.received(request)
        answer.await()
        assertEquals(listOf("a", "b"), copied)
        assertEquals(fields("kind" to "files", "chooser" to "first", "paths" to copied), sent.single())
        assertNull(files.state.value.pending)
    }

    @Test
    fun dropsAStaleResultAndStopsAnUploadWhenThePageChanges() = runTest {
        files.received(request)
        assertTrue(files.begin(request))
        files.received(replacement)
        files.finish(listOf("x"), sent::add) { error("wrong page") }
        files.received(request)
        assertTrue(files.begin(request))
        files.finish(listOf("a", "b"), sent::add) {
            assertEquals("a", it)
            files.received(replacement)
            it
        }
        files.cancel(request, sent::add)
        assertTrue(sent.isEmpty())
        assertNull(files.state.value.pending)
        assertTrue(files.begin(replacement))
        files.finish(listOf("x", "y"), sent::add) { it }
        assertEquals(fields("kind" to "files", "chooser" to "next", "paths" to listOf("x")), sent.single())
    }

    @Test
    fun cancellingOrFailingAnUploadNeverSubmitsAPartialSelection() = runTest {
        files.received(request)
        assertTrue(files.begin(request))
        files.finish(listOf("a", "b"), sent::add) { it.takeIf { it == "a" } }
        assertEquals(fields("kind" to "files", "chooser" to "first", "paths" to emptyList<String>()), sent.single())
        assertNull(files.state.value.pending)
        files.received(request)
        assertNull(files.state.value.dialog)
        assertFalse(files.begin(request))
        files.received(null)
        files.received(request)
        assertTrue(files.begin(request))
        files.disconnected()
        files.finish(listOf("a"), sent::add) { error("host did not return") }
        assertNull(files.state.value.pending)
        assertEquals(1, sent.size)
    }
}
