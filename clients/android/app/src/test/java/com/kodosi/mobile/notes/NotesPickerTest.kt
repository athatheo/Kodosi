package com.kodosi.mobile.notes

import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class NotesPickerTest {
    @Test
    fun overlappingExportCannotReplaceTheBytesGoingToTheFirstDestination() {
        val picker = NotesPicker<ByteArray>()
        val first = byteArrayOf(1, 2)
        assertTrue(picker.launch(first) {})
        assertFalse(picker.launch(byteArrayOf(3)) { error("Second dialog opened") })
        assertSame(first, picker.take())
        assertNull(picker.take())
    }

    @Test
    fun failedOrCancelledPickerCanBeReopened() {
        val picker = NotesPicker<Any>()
        assertFalse(picker.launch(Any()) { throw SecurityException() })
        assertNull(picker.take())
        val cancelled = Any()
        assertTrue(picker.launch(cancelled) {})
        assertSame(cancelled, picker.take())
        val next = Any()
        assertTrue(picker.launch(next) {})
        assertSame(next, picker.take())
    }
}
