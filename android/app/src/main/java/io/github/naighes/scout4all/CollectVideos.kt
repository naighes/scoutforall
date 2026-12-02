package io.github.naighes.scout4all

import android.net.Uri
import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.naighes.scout4all.core.CollectSummary
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.VideoUser
import io.github.naighes.scout4all.core.VideoToCollect
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Where the collecting of the videos of the open archive is. */
sealed interface Collect {
    /** to confirm, or only to tell why there's nothing to start */
    data class Asked(val files: List<VideoToCollect>, val summary: CollectSummary, val free: Long) : Collect {
        /** something to copy, and the room for it */
        val startable get() = summary.files > 0u && summary.needed.toLong() <= free
    }

    data class Running(val progress: CopyProgress) : Collect

    /** how it ended: the names copied, the ones that failed and why (none:
     * the copy differs), the ones not found */
    data class Over(
        val copied: List<String>,
        val failed: List<Pair<String, String?>>,
        val missing: List<VideoToCollect>,
        val cancelled: Boolean,
    ) : Collect

    data class Failed(val why: String) : Collect
}

/** The videos of the matches of the open archive collected into it, as on
 * the desktop: said first what there is, then one file at a time, every
 * match using it pointing to its copy as soon as made. The originals are
 * only read. */
class CollectModel : ViewModel() {
    var state by mutableStateOf<Collect?>(null)
        private set
    private var asking = false
    @Volatile
    private var stop = false

    /** What there is to collect, to confirm. */
    fun ask(app: Scout4AllApplication) {
        if (asking || state != null) return
        asking = true
        viewModelScope.launch {
            state = try {
                // only the app reads the documents: it tells their sizes
                val files = app.core { it.videosToCollect() }.let { found ->
                    withContext(Dispatchers.IO) {
                        found.map { f ->
                            if (f.document) f.copy(size = sizeOf(app, f.source)?.toULong()) else f
                        }
                    }
                }
                Collect.Asked(files, app.core { it.collectSummary(files) }, app.freeSpace())
            } catch (e: MobileException) {
                Collect.Failed(e.reason)
            } finally {
                asking = false
            }
        }
    }

    fun start(app: Scout4AllApplication) {
        val asked = (state as? Collect.Asked)?.takeIf { it.startable } ?: return
        stop = false
        val found = asked.files.filter { it.size != null }
        state = Collect.Running(CopyProgress(0, found.size, 0))
        viewModelScope.launch {
            val copied = mutableListOf<String>()
            val failed = mutableListOf<Pair<String, String?>>()
            var cancelled = false
            app.identities.copying {
                for ((i, file) in found.withIndex()) {
                    state = Collect.Running(CopyProgress(i, found.size, 0))
                    val result = collectOne(app, file) { state = Collect.Running(CopyProgress(i, found.size, it)) }
                    when (result) {
                        is Copied.Done -> copied += file.name
                        is Copied.Failed -> failed += file.name to result.why
                        Copied.Cancelled -> cancelled = true
                    }
                    if (cancelled) break
                }
            }
            state = Collect.Over(copied, failed, asked.summary.missing, cancelled)
        }
    }

    private suspend fun collectOne(app: Scout4AllApplication, file: VideoToCollect, progress: (Int) -> Unit): Copied {
        val result = copyIntoArchive(app, Wanted(file.source, file.name), { stop }, progress)
        if (result !is Copied.Done) return result
        return try {
            app.core { it.repointVideo(file.path, result.path, file.name, result.size.toULong(), result.digest) }
            result
        } catch (e: MobileException) {
            Copied.Failed(e.reason)
        }
    }

    /** Stopped after what's copied: the one being copied left out. */
    fun cancel() {
        stop = true
    }

    fun close() {
        state = null
    }
}

/** The dialog of the collecting, if any. */
@Composable
fun CollectDialog(model: CollectModel) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    when (val s = model.state) {
        null -> {}
        is Collect.Running -> RunningDialog(
            stringResource(R.string.collect_videos),
            R.string.video_copying,
            s.progress,
            model::cancel,
        )
        is Collect.Asked -> SaidDialog(
            stringResource(R.string.collect_videos),
            askedSaid(s),
            onClose = model::close,
            yes = (stringResource(R.string.collect_yes) to { model.start(app) }).takeIf { s.startable },
        )
        is Collect.Over -> SaidDialog(stringResource(R.string.collect_videos), overSaid(s), onClose = model::close)
        is Collect.Failed ->
            SaidDialog(stringResource(R.string.collect_videos), listOf(Notice.error(s.why)), onClose = model::close)
    }
}

/** What there is to say, each part with its level; `yes`, its words and what
 * it does, when there's something to go on with. */
@Composable
internal fun SaidDialog(
    title: String,
    said: List<Notice>,
    onClose: () -> Unit,
    yes: Pair<String, () -> Unit>? = null,
) = AlertDialog(
    onDismissRequest = onClose,
    title = { Text(title) },
    text = {
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            said.forEach { Banner(it.level, it.text) }
        }
    },
    confirmButton = {
        when (yes) {
            null -> TextButton(onClick = onClose) { Text(stringResource(R.string.close)) }
            else -> TextButton(onClick = yes.second) { Text(yes.first) }
        }
    },
    dismissButton = yes?.let { { TextButton(onClick = onClose) { Text(stringResource(R.string.cancel)) } } },
)

/** The copies being made: nothing else is done meanwhile, the page isn't
 * left and the screen stays on. */
@Composable
internal fun RunningDialog(title: String, said: Int, progress: CopyProgress, onCancel: () -> Unit) {
    val view = LocalView.current
    DisposableEffect(view) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
    AlertDialog(
        onDismissRequest = {},
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(said, progress.percent, progress.file + 1, progress.count))
                LinearProgressIndicator(progress = { progress.percent / 100f }, Modifier.fillMaxWidth())
            }
        },
        confirmButton = { TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) } },
    )
}

/** The files not found, each with the matches it is of. */
@Composable
internal fun missingSaid(missing: List<VideoToCollect>): Notice? {
    if (missing.isEmpty()) return null
    val files = filesSaid(missing.map { it.name to it.users })
    return Notice.warning(stringResource(R.string.collect_not_found, files))
}

/** The files, one per line, each with the matches it is of. */
internal fun filesSaid(files: List<Pair<String, List<VideoUser>>>): String =
    files.joinToString("") { (name, users) ->
        val matches = users.joinToString { "${it.team} – ${it.opponent} (${usedDay(it.day)})" }
        "\n$name — $matches"
    }

@Composable
private fun askedSaid(asked: Collect.Asked): List<Notice> {
    val context = LocalContext.current
    val size = { bytes: Long -> Formatter.formatShortFileSize(context, bytes) }
    val summary = asked.summary
    val what = when {
        summary.files > 0u -> {
            val files = summary.files.toInt()
            val matches = summary.matches.toInt()
            val ask = stringResource(
                R.string.collect_ask,
                pluralStringResource(R.plurals.video_files_count, files, files),
                pluralStringResource(R.plurals.matches_count, matches, matches),
                size(summary.bytes.toLong()),
                size(asked.free),
            )
            // what a copy means, as where a file is added
            Notice.info("$ask\n\n${stringResource(R.string.video_copy_explained)}")
        }
        summary.missing.isEmpty() -> Notice.info(stringResource(R.string.collect_nothing))
        else -> null
    }
    val needed = summary.needed.toLong()
    val noSpace = if (needed > asked.free) {
        Notice.error(stringResource(R.string.video_copy_no_space, size(needed), size(asked.free)))
    } else {
        null
    }
    return listOfNotNull(what, noSpace, missingSaid(summary.missing))
}

/** How it ended: what was copied, what failed and what was left. The
 * originals by name: a `content://` says nothing. */
@Composable
private fun overSaid(over: Collect.Over): List<Notice> {
    val cancelled = if (over.cancelled) Notice.warning(stringResource(R.string.collect_cancelled)) else null
    val originals = over.copied.takeIf { it.isNotEmpty() }
        ?.let { Notice.info(stringResource(R.string.video_copied_originals, it.joinToString())) }
    val mismatch = stringResource(R.string.video_copy_mismatch)
    val failed = over.failed.takeIf { it.isNotEmpty() }?.let { files ->
        val said = files.joinToString { (name, why) -> "$name (${why ?: mismatch})" }
        Notice.error(stringResource(R.string.video_not_copied, said))
    }
    return listOfNotNull(cancelled, originals, failed, missingSaid(over.missing))
}
