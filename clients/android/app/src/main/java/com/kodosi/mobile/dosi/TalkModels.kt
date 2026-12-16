package com.kodosi.mobile.dosi

import android.content.Context
import java.io.File
import java.io.InputStream
import java.security.MessageDigest
import java.util.Properties

internal object TalkModels {
    fun folder(context: Context, detectorOnly: Boolean): File =
        prepare(File(context.noBackupFilesDir, "talk-models"), detectorOnly) { context.assets.open("talk/$it") }

    @Synchronized
    internal fun prepare(root: File, detectorOnly: Boolean = false, open: (String) -> InputStream): File {
        val pin = open("TalkModels.lock").use { it.readBytes() }
        val digest = MessageDigest.getInstance("SHA-256").digest(pin).take(8).joinToString("") { "%02x".format(it) }
        val folder = File(root, digest)

        val sizes = Properties()
        open("TalkModels.sizes").use(sizes::load)
        check(sizes.isNotEmpty())
        val names = if (detectorOnly) setOf("silero_vad_16k_op15.onnx") else sizes.stringPropertyNames()
        val changed = names.mapNotNull { name ->
            val size = sizes.getProperty(name).toLong()
            check(size > 0 && name == File(name).name && name != "..")
            val file = File(folder, name)
            if (file.isFile && file.length() == size) null else file to size
        }
        if (changed.isEmpty()) return folder

        val fresh = !folder.isDirectory
        if (fresh) check(folder.mkdirs())
        val partial = File(folder, ".partial")
        try {
            for ((file, size) in changed) {
                open(file.name).use { input ->
                    val copied = partial.outputStream().use(input::copyTo)
                    check(copied == size)
                }
                check(partial.renameTo(file))
            }
        } catch (error: Exception) {
            partial.delete()
            if (fresh) folder.deleteRecursively()
            throw error
        }
        root.listFiles()?.filter { it != folder }?.forEach { it.deleteRecursively() }
        return folder
    }
}
