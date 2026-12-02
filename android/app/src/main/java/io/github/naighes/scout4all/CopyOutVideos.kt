package io.github.naighes.scout4all

import android.net.Uri
import android.provider.DocumentsContract
import android.text.format.Formatter
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.VideoToCollect
import io.github.naighes.scout4all.core.videoCopyName
import java.io.FileNotFoundException
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** How a copy being written ends, as in the archive. */
private const val PART = ".s4a.part"

/** A name Android doesn't add an extension to. */
private const val ANY_TYPE = "application/octet-stream"

/** Where the copying out of the videos of the open archive is. */
sealed interface CopyOut {
    /** to confirm choosing the folder, or only to tell why there's nothing
     * to copy */
    data class Asked(val files: List<VideoToCollect>) : CopyOut {
        val found get() = files.filter { it.size != null }

        val missing get() = files.filter { it.size == null }
    }

    data class Running(val progress: CopyProgress) : CopyOut

    /** how it ended: how many are in the folder, the ones there under
     * another name, the ones that failed and why (none: the copy differs),
     * the ones not found */
    data class Over(
        val copied: Int,
        val renamed: List<Pair<String, String>>,
        val failed: List<Pair<String, String?>>,
        val missing: List<VideoToCollect>,
        val cancelled: Boolean,
    ) : CopyOut

    /** not started: no room in the folder for all of them */
    data class NoSpace(val needed: Long, val free: Long) : CopyOut

    /** The folder doesn't let its files be renamed, and a copy is written
     * under a temporary name first: nothing is copied. */
    data object NoRename : CopyOut

    data class Failed(val why: String) : CopyOut
}

/** A file in the folder chosen. */
private class There(val name: String, val uri: Uri)

private class Mismatch : IOException()

/** The folder chosen, written only by the app: the same steps as the core
 * on the desktop, with its names. */
private class Folder(private val app: Scout4AllApplication, private val tree: Uri) {
    private val resolver = app.contentResolver
    private val root =
        DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))

    private fun files() = filesOfFolder(app, tree).map { There(it.name, Uri.parse(it.path)) }

    /** What the copies cut short left. */
    fun clean() = files().filter { it.name.endsWith(PART) }.forEach {
        DocumentsContract.deleteDocument(resolver, it.uri)
    }

    /** The bytes left on the disk of the folder, asked through a file made
     * there only for it; none when its provider doesn't tell. */
    fun free(): Long? = try {
        DocumentsContract.createDocument(resolver, root, ANY_TYPE, "space$PART")?.let { probe ->
            try {
                resolver.openFileDescriptor(probe, "w")?.use { app.freeSpaceOf(it) }
            } finally {
                runCatching { DocumentsContract.deleteDocument(resolver, probe) }
            }
        }
    } catch (_: IOException) {
        null
    } catch (_: RuntimeException) {
        null
    }

    /** Whether the provider of the folder renames its files, asked of a file
     * made there only for it; yes when it can't be asked (the copy then
     * fails on its own). */
    fun renames(): Boolean = try {
        DocumentsContract.createDocument(resolver, root, ANY_TYPE, "rename$PART")?.let { probe ->
            try {
                resolver.query(probe, arrayOf(DocumentsContract.Document.COLUMN_FLAGS), null, null, null)?.use {
                    if (it.moveToFirst()) {
                        it.getInt(0) and DocumentsContract.Document.FLAG_SUPPORTS_RENAME != 0
                    } else {
                        null
                    }
                }
            } finally {
                runCatching { DocumentsContract.deleteDocument(resolver, probe) }
            }
        } ?: true
    } catch (_: IOException) {
        true
    } catch (_: RuntimeException) {
        true
    }

    /** The bytes of `files` not in the folder already: a file of the name,
     * numbered or not, and of the size may be the same one. */
    fun needed(files: List<VideoToCollect>): Long {
        val there = files()
        return files.sumOf { file ->
            val size = file.size?.toLong() ?: 0L
            val taken = mutableListOf<String>()
            val namesakes = generateSequence {
                val name = videoCopyName(file.name, taken)
                there.firstOrNull { it.name == name }?.also { taken += name }
            }
            if (namesakes.any { sizeOf(app, it.uri.toString()) == size }) 0L else size
        }
    }

    /** `file` there, under the name returned: the one of the same content
     * kept, a different one left as it is. */
    fun take(file: VideoToCollect, stop: () -> Boolean, progress: (Int) -> Unit): Pair<String, Content> {
        val size = file.size?.toLong() ?: 0L
        val there = files()
        val taken = mutableListOf<String>()
        var name = videoCopyName(file.name, taken)
        var original: Content? = null
        while (true) {
            val same = there.firstOrNull { it.name == name } ?: break
            if (sizeOf(app, same.uri.toString()) == size) {
                val read = original ?: read(file.source, stop).also { original = it }
                if (read(same.uri.toString(), stop) == read) return name to read
            }
            taken += name
            name = videoCopyName(file.name, taken)
        }
        return write(file.source, name, size, stop, progress)
    }

    private fun read(source: String, stop: () -> Boolean): Content =
        open(app, source).use { from -> pour(from, null) { !stop() } }

    private fun write(source: String, name: String, size: Long, stop: () -> Boolean, progress: (Int) -> Unit): Pair<String, Content> {
        var part = DocumentsContract.createDocument(resolver, root, ANY_TYPE, name + PART)
            ?: throw IOException(name)
        try {
            val original = open(app, source).use { from ->
                val to = resolver.openOutputStream(part, "wt") ?: throw IOException(name)
                to.use {
                    pour(from, it) { done ->
                        // the rest is reading the copy back
                        if (size > 0) progress((done * 100 / size).toInt().coerceIn(0, 99))
                        !stop()
                    }
                }
            }
            if (read(part.toString(), stop) != original) throw Mismatch()
            part = DocumentsContract.renameDocument(resolver, part, name) ?: throw IOException(name)
            // the folder may name it its own way
            return displayName(app, part) to original
        } catch (e: Exception) {
            // gone, or to leave: what stays is cleaned the next time
            runCatching { DocumentsContract.deleteDocument(resolver, part) }
            throw e
        }
    }
}

/** The videos in the open archive copied out into a folder, as on the
 * desktop: said first what there is, the folder chosen, then one file at a
 * time. The archive is only read. */
class CopyOutModel : ViewModel() {
    var state by mutableStateOf<CopyOut?>(null)
        private set
    private var asking = false
    @Volatile
    private var stop = false

    fun ask(app: Scout4AllApplication) {
        if (asking || state != null) return
        asking = true
        viewModelScope.launch {
            state = try {
                CopyOut.Asked(app.core { it.videosToCopyOut() })
            } catch (e: MobileException) {
                CopyOut.Failed(e.reason)
            } finally {
                asking = false
            }
        }
    }

    fun start(app: Scout4AllApplication, tree: Uri) {
        val asked = (state as? CopyOut.Asked)?.takeIf { it.found.isNotEmpty() } ?: return
        stop = false
        val found = asked.found
        state = CopyOut.Running(CopyProgress(0, found.size, 0))
        viewModelScope.launch {
            var copied = 0
            val renamed = mutableListOf<Pair<String, String>>()
            val failed = mutableListOf<Pair<String, String?>>()
            var cancelled = false
            val folder: Folder
            val short: CopyOut?
            try {
                withContext(Dispatchers.IO) {
                    val chosen = Folder(app, tree).also { it.clean() }
                    val free = chosen.free()
                    val needed = free?.let { chosen.needed(found) }
                    chosen to when {
                        !chosen.renames() -> CopyOut.NoRename
                        free != null && needed != null && needed > free -> CopyOut.NoSpace(needed, free)
                        else -> null
                    }
                }.let { (chosen, missing) ->
                    folder = chosen
                    short = missing
                }
            } catch (e: IOException) {
                state = CopyOut.Failed(why(e))
                return@launch
            } catch (e: RuntimeException) {
                // what the provider of the folder throws: gone, not writable
                state = CopyOut.Failed(why(e))
                return@launch
            }
            if (short != null) {
                state = short
                return@launch
            }
            app.identities.copying {
                for ((i, file) in found.withIndex()) {
                    state = CopyOut.Running(CopyProgress(i, found.size, 0))
                    try {
                        val (name, content) = withContext(Dispatchers.IO) {
                            folder.take(file, { stop }) { state = CopyOut.Running(CopyProgress(i, found.size, it)) }
                        }
                        // what the file in the archive is, read to copy it: a help to find it again,
                        // so a failure to keep it doesn't undo the copy
                        runCatching { app.core { it.saveVideoIdentity(file.path, content.size.toULong(), content.digest) } }
                        copied++
                        if (name != file.name) renamed += file.name to name
                    } catch (_: CopyStopped) {
                        cancelled = true
                        break
                    } catch (_: Mismatch) {
                        failed += file.name to null
                    } catch (e: IOException) {
                        failed += file.name to why(e)
                    } catch (e: RuntimeException) {
                        failed += file.name to why(e)
                    }
                }
            }
            state = CopyOut.Over(copied, renamed, failed, asked.missing, cancelled)
        }
    }

    private fun why(e: Exception) = e.localizedMessage ?: e.toString()

    /** Stopped after what's copied: the one being copied left out. */
    fun cancel() {
        stop = true
    }

    fun close() {
        state = null
    }
}

/** The dialog of the copying out, if any, with the choice of the folder. */
@Composable
fun CopyOutDialog(model: CopyOutModel) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val folder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        tree?.let { model.start(app, it) }
    }
    val title = stringResource(R.string.copy_videos_out)
    when (val s = model.state) {
        null -> {}
        is CopyOut.Running -> RunningDialog(title, R.string.copying_out, s.progress, model::cancel)
        is CopyOut.Asked -> SaidDialog(
            title,
            askedSaid(s),
            onClose = model::close,
            yes = (stringResource(R.string.relink_choose_folder) to { folder.launch(null) })
                .takeIf { s.found.isNotEmpty() },
        )
        is CopyOut.Over -> SaidDialog(title, overSaid(s), onClose = model::close)
        is CopyOut.NoSpace -> SaidDialog(title, listOf(noSpaceSaid(s)), onClose = model::close)
        is CopyOut.NoRename ->
            SaidDialog(title, listOf(Notice.error(stringResource(R.string.copy_out_no_rename))), onClose = model::close)
        is CopyOut.Failed -> SaidDialog(title, listOf(Notice.error(s.why)), onClose = model::close)
    }
}

@Composable
private fun askedSaid(asked: CopyOut.Asked): List<Notice> {
    val context = LocalContext.current
    val found = asked.found
    val what = when {
        found.isNotEmpty() -> {
            val matches = found.flatMap { it.matchIds }.toSet().size
            val bytes = found.sumOf { it.size?.toLong() ?: 0L }
            Notice.info(
                stringResource(
                    R.string.copy_out_ask,
                    pluralStringResource(R.plurals.video_files_count, found.size, found.size),
                    pluralStringResource(R.plurals.matches_count, matches, matches),
                    Formatter.formatShortFileSize(context, bytes),
                ),
            )
        }
        asked.files.isEmpty() -> Notice.info(stringResource(R.string.copy_out_nothing))
        else -> null
    }
    return listOfNotNull(what, missingSaid(asked.missing))
}

@Composable
private fun noSpaceSaid(short: CopyOut.NoSpace): Notice {
    val context = LocalContext.current
    fun size(bytes: Long) = Formatter.formatShortFileSize(context, bytes)
    return Notice.error(stringResource(R.string.video_copy_no_space, size(short.needed), size(short.free)))
}

@Composable
private fun overSaid(over: CopyOut.Over): List<Notice> {
    val cancelled = if (over.cancelled) Notice.warning(stringResource(R.string.collect_cancelled)) else null
    val copied = over.copied.takeIf { it > 0 }?.let {
        Notice.info(pluralStringResource(R.plurals.copy_out_done, it, it))
    }
    val renamed = over.renamed.takeIf { it.isNotEmpty() }?.let { files ->
        val said = files.joinToString("") { (from, to) -> "\n$from → $to" }
        Notice.warning(stringResource(R.string.copy_out_renamed, said))
    }
    val mismatch = stringResource(R.string.video_copy_mismatch)
    val failed = over.failed.takeIf { it.isNotEmpty() }?.let { files ->
        val said = files.joinToString { (name, why) -> "$name (${why ?: mismatch})" }
        Notice.error(stringResource(R.string.video_not_copied, said))
    }
    return listOfNotNull(cancelled, copied, renamed, failed, missingSaid(over.missing))
}
