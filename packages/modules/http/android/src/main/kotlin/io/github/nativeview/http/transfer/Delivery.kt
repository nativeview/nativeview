package io.github.nativeview.http.transfer

import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.http.StopSignal
import io.github.nativeview.http.failure
import io.github.nativeview.hybrid.HttpConflictPolicy
import java.io.File
import java.io.FileOutputStream
import java.io.IOException

/**
 * Puts a complete download in its place.
 *
 * The journal records that [stage] is done before [move] starts. A process that dies in between
 * therefore leaves enough behind for [recover] to tell how far the move got.
 */
internal class Delivery(payload: Payload.Download, key: String) {
    private val temp = payload.temp.absoluteFile
    private val dest = File(payload.request.destPath).absoluteFile
    private val exclusive = payload.request.conflictPolicy == HttpConflictPolicy.FailIfExists

    /** The complete file in the destination's directory, because a rename cannot cross file systems. */
    private val staged = if (temp.parentFile == dest.parentFile) temp else File("${dest.path}.nvpart.$key")

    fun checkDestination() {
        if (exclusive && dest.exists()) throw verdict(DEST_EXISTS)
    }

    /** Copies the partial file next to the destination where needed. It stays, as a stop may still come. */
    fun stage(signal: StopSignal) {
        if (staged == temp) return
        try {
            onDisk {
                dest.parentFile?.mkdirs()
                temp.inputStream().use { input ->
                    FileOutputStream(staged).use { output ->
                        val buffer = ByteArray(CHUNK_BYTES)
                        while (signal.cause == null) {
                            val count = input.read(buffer)
                            if (count < 0) break
                            output.write(buffer, 0, count)
                        }
                        output.fd.sync()
                    }
                }
            }
            signal.check()
        } catch (e: Exception) {
            staged.delete()
            throw e
        }
    }

    fun move() = move(claimed = false)

    /** [claimed]: an empty destination may be the one an interrupted move created. */
    private fun move(claimed: Boolean) {
        // Renaming a file over an empty directory replaces it on some systems.
        if (dest.isDirectory) throw verdict("the destination is a directory")
        // Creating the file claims the name atomically. A hard link would too, but Android forbids
        // those to apps, and exFAT storage has none.
        if (exclusive && !onDisk { dest.createNewFile() } && !(claimed && dest.length() == 0L)) throw verdict(DEST_EXISTS)
        if (!staged.renameTo(dest)) {
            if (exclusive) dest.delete()
            throw verdict("the finished file could not be moved to its destination")
        }
        if (staged != temp) temp.delete()
    }

    /** Ends the move of a [size] bytes long file that another process began. False when the file is lost. */
    fun recover(size: Long): Boolean {
        if (staged.exists()) {
            move(claimed = true)
            return true
        }
        if (!dest.isFile || dest.length() != size) return false
        if (staged != temp) temp.delete()
        return true
    }

    fun discard() {
        staged.delete()
        temp.delete()
    }

    companion object {
        private const val DEST_EXISTS = "the destination file already exists"
        const val CHUNK_BYTES = 64 * 1024

        /** Ends the transfer; connection errors stay [IOException]s, which a background transfer retries. */
        fun verdict(message: String) = failure(ModStatus.IO_ERROR, message)

        inline fun <T> onDisk(action: () -> T): T = try {
            action()
        } catch (e: IOException) {
            throw verdict("the file could not be written: ${e.message}")
        }
    }
}
