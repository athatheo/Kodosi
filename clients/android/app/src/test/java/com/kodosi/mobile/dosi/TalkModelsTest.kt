package com.kodosi.mobile.dosi

import java.io.File
import java.io.IOException
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class TalkModelsTest {
    @get:Rule val temporary = TemporaryFolder()

    private val assets = mutableMapOf(
        "TalkModels.lock" to byteArrayOf(1),
        "TalkModels.sizes" to "voice=3\nweights=2\n".toByteArray(),
        "voice" to byteArrayOf(1, 2, 3),
        "weights" to byteArrayOf(4, 5)
    )
    private val opened = mutableListOf<String>()

    private fun prepare(): File = TalkModels.prepare(temporary.root) { name ->
        opened += name
        assets.getValue(name).inputStream()
    }

    @Test
    fun warmStartsSkipModelReadsAndMissingOrTruncatedFilesAreRepaired() {
        val folder = prepare()
        opened.clear()
        assertEquals(folder, prepare())
        assertEquals(listOf("TalkModels.lock", "TalkModels.sizes"), opened)
        for (name in listOf("voice", "weights")) {
            val file = File(folder, name)
            opened.clear()
            file.delete()
            assertEquals(folder, prepare())
            assertArrayEquals(assets.getValue(name), file.readBytes())
            assertEquals(listOf("TalkModels.lock", "TalkModels.sizes", name), opened)
            opened.clear()
            file.writeBytes(byteArrayOf(7))
            assertEquals(folder, prepare())
            assertArrayEquals(assets.getValue(name), file.readBytes())
            assertEquals(listOf("TalkModels.lock", "TalkModels.sizes", name), opened)
        }
    }

    @Test
    fun anExistingInstallNeedsNoAdditionalSpaceAndShortReadsNeverReplaceIt() {
        // Older builds used the same pin digest and extracted the lock beside the models.
        val existing = File(temporary.root, "4bf5122f344554c5").apply { mkdir() }
        for ((name, bytes) in assets) {
            if (name != "TalkModels.sizes") File(existing, name).writeBytes(bytes)
        }
        assertEquals(existing, prepare())
        assertEquals(listOf("TalkModels.lock", "TalkModels.sizes"), opened)
        val voice = File(existing, "voice")
        voice.writeBytes(byteArrayOf(6))
        assets["voice"] = byteArrayOf(7, 8)
        assertThrows(IllegalStateException::class.java) { prepare() }
        assertArrayEquals(byteArrayOf(6), voice.readBytes())
        assertFalse(File(existing, ".partial").exists())
        assertArrayEquals(assets.getValue("weights"), File(existing, "weights").readBytes())
    }

    @Test
    fun anInterruptedUpgradeLeavesTheWorkingVersionIntactAndCanRetry() {
        val old = prepare()
        assets["TalkModels.lock"] = byteArrayOf(2)
        assertThrows(IOException::class.java) {
            TalkModels.prepare(temporary.root) { name ->
                if (name == "weights") throw IOException("interrupted")
                assets.getValue(name).inputStream()
            }
        }
        assertEquals(listOf(old), temporary.root.listFiles()?.toList())
        assertArrayEquals(assets.getValue("voice"), File(old, "voice").readBytes())
        val updated = prepare()
        assertFalse(old.exists())
        assertArrayEquals(assets.getValue("weights"), File(updated, "weights").readBytes())
    }
}
