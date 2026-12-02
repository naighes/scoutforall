package io.github.naighes.scout4all

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import io.github.naighes.scout4all.core.FileSeen
import io.github.naighes.scout4all.core.IdentityStop
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.PendingFile
import java.io.File
import java.io.IOException
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.cancellation.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.launch

/** The job in the background that reads the files of the videos and saves
 * their identity (size and SHA-256), TODO/000 `identita_dei_video.md`.
 *
 * The work to do is a query of the core (`pendingIdentities`): nothing is
 * kept of a read cut short, which starts again from the first byte. One
 * file at a time, on a thread of its own at the lowest priority (the
 * threads of the IO pool are shared: never lowered). The files
 * of the archive are read by the core; the documents (`content://`) only
 * the app opens, so it reads them and tells the core what it saw, with the
 * file as it was before and after (a file that changed meanwhile is not
 * saved). It waits while a video plays or a copy runs. Alive with the app only: [stop] when it leaves the screen,
 * [start] when it is back. */
internal class IdentityJob(private val app: Scout4AllApplication) {
    /** One thread, the lowest priority, not holding the process. */
    private val thread = Executors.newSingleThreadExecutor { work ->
        Thread(work, "identity").apply {
            priority = Thread.MIN_PRIORITY
            isDaemon = true
        }
    }.asCoroutineDispatcher()
    private val scope = CoroutineScope(SupervisorJob() + thread)

    @Volatile private var stopped = true
    @Volatile private var playing = false
    private val copies = AtomicInteger(0)
    /** A pass launched and not yet over (guarded by `this`). */
    private var passing = false
    /** Asked again while a pass runs: one more after it (guarded by `this`). */
    private var asked = false

    private val stop = object : IdentityStop {
        override fun stopped(): Boolean = this@IdentityJob.stopped
    }

    /** Looks for the files to read, now and when the app is on screen. */
    @Synchronized
    fun start() {
        stopped = false
        kick()
    }

    /** Looks again for the files to read (something was added, relinked,
     * collected, imported). Nothing while stopped: [start] looks. */
    @Synchronized
    fun kick() {
        if (stopped) return
        if (passing) {
            asked = true
            return
        }
        passing = true
        asked = false
        scope.launch {
            try {
                pass()
            } finally {
                ended()
            }
        }
    }

    /** A pass is over: once more when asked meanwhile, so that no kick (nor
     * a [start] right after a [stop]) is lost. */
    @Synchronized
    private fun ended() {
        passing = false
        if (asked) kick()
    }

    /** Whether a video plays: the disk is for it, the read waits (the file
     * in the middle of it kept open). */
    fun playing(playing: Boolean) {
        this.playing = playing
    }

    /** `copy` done with the read waiting, as while a video plays: the copies
     * read the files themselves. Counted, so that the end of one, or of the
     * playing, doesn't let the job go while another copy is running. */
    suspend fun <T> copying(copy: suspend () -> T): T {
        copies.incrementAndGet()
        return try {
            copy()
        } finally {
            copies.decrementAndGet()
        }
    }

    /** Whether something else needs the disk. */
    private val paused: Boolean get() = playing || copies.get() > 0

    /** The read ends at the next block; nothing is written. */
    fun stop() {
        stopped = true
    }

    /** Whether it waits for the disk (the tests look). */
    fun waits(): Boolean = paused

    /** Whether no pass is running (the tests wait for it). */
    @Synchronized
    fun idle(): Boolean = !passing

    /** Waits while paused; `false` when the job has to end. */
    private fun goOn(): Boolean {
        while (paused && !stopped) Thread.sleep(WAIT_MS)
        return !stopped
    }

    private suspend fun pass() {
        val leftOut = mutableSetOf<String>()
        while (goOn()) {
            val next = try {
                app.coreOn(thread) { it.pendingIdentities() }.firstOrNull { it.path !in leftOut }
            } catch (e: MobileException) {
                app.journal.add("identity of the videos: ${e.message}")
                null
            }
            // asked again meanwhile: [ended] starts another pass
            if (next == null) return
            val saved = try {
                read(next)
            } catch (_: CopyStopped) {
                return
            } catch (_: MobileException.CopyCancelled) {
                return
            } catch (e: MobileException) {
                app.journal.add("identity of a video: ${e.message}")
                false
            } catch (e: IOException) {
                app.journal.add("identity of a video: ${e.message}")
                false
            } catch (e: CancellationException) {
                // a panic of the core (`CorePanic`) too: the app says it
                throw e
            } catch (e: RuntimeException) {
                // a document no longer open to the app (`SecurityException`),
                // or what a provider throws that it shouldn't: never a crash
                // for a job no one sees
                app.journal.add("identity of a video: ${e.message}")
                false
            }
            if (!saved) leftOut += next.path
        }
    }

    /** `true` when the identity was saved. A document of another size than
     * the one saved is another file: not read (the core leaves out the
     * files of the disk alike). */
    private suspend fun read(file: PendingFile): Boolean = when {
        !file.document -> app.coreOn(thread) { it.identifyFileUntil(file.path, stop) }
        else -> {
            val before = seenOf(app, file.path) ?: throw IOException(file.path)
            if (file.size != null && file.size != before.size) return false
            val content = open(app, file.path).use { from -> pour(from, null) { goOn() } }
            if (stopped) throw CopyStopped()
            val after = seenOf(app, file.path) ?: throw IOException(file.path)
            app.coreOn(thread) { it.saveIdentity(file.path, before, after, content.size.toULong(), content.digest) }
        }
    }

    private companion object {
        const val WAIT_MS = 100L
    }
}

/** The file as it is now: how long, and when it was changed when the
 * system tells it; none when it isn't there or can't be read. */
internal fun seenOf(context: Context, source: String): FileSeen? = when {
    !source.startsWith("content://") ->
        File(source).takeIf { it.isFile }?.let { FileSeen(it.length().toULong(), it.lastModified()) }
    else -> sizeOf(context, source)?.let { FileSeen(it.toULong(), modifiedOf(context, Uri.parse(source))) }
}

private fun modifiedOf(context: Context, uri: Uri): Long? = try {
    context.contentResolver.query(uri, arrayOf(DocumentsContract.Document.COLUMN_LAST_MODIFIED), null, null, null)
        ?.use { c -> if (c.moveToFirst() && !c.isNull(0)) c.getLong(0) else null }
} catch (_: RuntimeException) {
    null
}
