package io.github.naighes.scout4all

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.text.format.Formatter
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.VideoUser
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** A video to copy into the archive: where it is and as the user knows it. */
data class Wanted(val source: String, val name: String)

/** What the copies of a file came to. */
sealed interface Copied {
    /** the path to save, and what the original is (read to copy it) */
    data class Done(val path: String, val size: Long, val digest: String) : Copied

    /** why not, in the words of the system; none: the copy read back isn't
     * the original */
    data class Failed(val why: String?) : Copied

    data object Cancelled : Copied
}

/** The copies being made: the file (from 0), of how many, how far. */
data class CopyProgress(val file: Int, val count: Int, val percent: Int)

/** What to say about the files copied or chosen. */
sealed interface Told {
    data class NoSpace(val needed: Long, val free: Long) : Told

    /** `added` false: files of the video already, which stay as they are */
    data class NotCopied(val added: Boolean, val files: List<Pair<String, String?>>) : Told

    /** the names of the ones copied */
    data class Originals(val names: List<String>) : Told

    /** the names of the files not deleted */
    data class NotDeleted(val names: List<String>) : Told

    /** how many missing files were found again, and the names of the ones
     * still missing */
    data class Relinked(val found: Int, val left: List<String>) : Told

    /** each file with the other matches of the archive using it */
    data class UsedBy(val files: List<Pair<String, List<VideoUser>>>) : Told
}

/** The preference of copying the files added into the archive, remembered on
 * this phone: off until chosen. */
internal object CopyChoice {
    private const val NAME = "video_files"
    private const val KEY = "copy_into_archive"

    private fun saved(context: Context) = context.getSharedPreferences(NAME, Context.MODE_PRIVATE)

    fun chosen(context: Context): Boolean = saved(context).getBoolean(KEY, false)

    fun choose(context: Context, copy: Boolean) = saved(context).edit().putBoolean(KEY, copy).apply()
}

/** How long the file is: none when it isn't told or the file isn't there. */
internal fun sizeOf(context: Context, source: String): Long? = when {
    !source.startsWith("content://") -> File(source).takeIf { it.isFile }?.length()
    else -> try {
        context.contentResolver.query(Uri.parse(source), arrayOf(OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst() && !c.isNull(0)) c.getLong(0) else null
        }
    } catch (_: RuntimeException) {
        // gone, or no longer readable
        null
    }
}

internal class CopyStopped : IOException()

internal data class Content(val size: Long, val digest: String)

/** The bytes read, and written to `to`; `proceed` is told how many so far,
 * and stops the copy answering false. */
internal fun pour(from: InputStream, to: OutputStream?, proceed: (Long) -> Boolean): Content {
    val hash = MessageDigest.getInstance("SHA-256")
    val buffer = ByteArray(1 shl 20)
    var size = 0L
    while (true) {
        if (!proceed(size)) throw CopyStopped()
        val read = from.read(buffer)
        if (read < 0) break
        hash.update(buffer, 0, read)
        to?.write(buffer, 0, read)
        size += read
    }
    to?.flush()
    return Content(size, hash.digest().joinToString("") { "%02x".format(it) })
}

internal fun open(context: Context, source: String): InputStream =
    context.contentResolver.openInputStream(uriOf(source)) ?: throw IOException(source)

/** The file copied into the archive open: only the app reads the documents,
 * so it writes the bytes to the temporary file of the core, which checks
 * them and gives the copy its name. The one there already is reused. The
 * original is only read. */
internal suspend fun copyIntoArchive(
    app: Scout4AllApplication,
    wanted: Wanted,
    stop: () -> Boolean,
    progress: (Int) -> Unit,
): Copied = try {
    val size = withContext(Dispatchers.IO) { sizeOf(app, wanted.source) }
    val there = size?.takeIf { app.core { c -> c.videoMayReuse(wanted.name, it.toULong()) } }?.let {
        val content = withContext(Dispatchers.IO) { open(app, wanted.source).use { from -> pour(from, null) { !stop() } } }
        app.core { c -> c.reusableVideo(wanted.name, content.size.toULong(), content.digest) }
            ?.let { path -> Copied.Done(path, content.size, content.digest) }
    }
    there ?: write(app, wanted, size, stop, progress)
} catch (_: CopyStopped) {
    Copied.Cancelled
} catch (e: IOException) {
    Copied.Failed(e.localizedMessage ?: e.toString())
} catch (e: SecurityException) {
    Copied.Failed(e.localizedMessage ?: e.toString())
} catch (e: MobileException.CopyNoSpace) {
    val size = { bytes: ULong -> Formatter.formatShortFileSize(app, bytes.toLong()) }
    Copied.Failed(app.getString(R.string.video_copy_no_space, size(e.needed), size(e.free)))
} catch (_: MobileException.CopyCancelled) {
    Copied.Cancelled
} catch (_: MobileException.CopyDiffers) {
    // told in the words of the screens
    Copied.Failed(null)
} catch (e: MobileException) {
    Copied.Failed(e.reason)
}

private suspend fun write(
    app: Scout4AllApplication,
    wanted: Wanted,
    size: Long?,
    stop: () -> Boolean,
    progress: (Int) -> Unit,
): Copied {
    val free = app.freeSpace()
    val part = app.core { it.startVideoCopy(wanted.name, (size ?: 0L).toULong(), free.toULong()) }
    try {
        val content = withContext(Dispatchers.IO) {
            open(app, wanted.source).use { from ->
                FileOutputStream(part).use { to ->
                    pour(from, to) { done ->
                        // the rest is the core reading the copy back
                        size?.takeIf { it > 0 }?.let { progress((done * 100 / it).toInt().coerceIn(0, 99)) }
                        !stop()
                    }
                }
            }
        }
        val path = app.core { it.finishVideoCopy(part, wanted.name, content.size.toULong(), content.digest) }
        return path?.let { Copied.Done(it, content.size, content.digest) } ?: Copied.Failed(null)
    } finally {
        // gone already once finished
        File(part).delete()
    }
}
