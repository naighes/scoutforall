package io.github.naighes.scout4all

import android.content.Intent
import android.net.Uri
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
import io.github.naighes.scout4all.core.MissingVideo
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.RelinkPlan
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Where the finding of the missing videos of the open archive is. */
sealed interface ArchiveRelink {
    /** the folder to choose, or only to tell that nothing is missing */
    data class Asked(val missing: List<MissingVideo>) : ArchiveRelink

    /** what would be found in the folder chosen, to confirm */
    data class Planned(val plan: RelinkPlan, val tree: Uri) : ArchiveRelink

    /** how many are linked again, the names still missing, why it failed */
    data class Over(val linked: Int, val left: List<MissingVideo>, val failed: String?) : ArchiveRelink

    data class Failed(val why: String) : ArchiveRelink
}

/** The missing videos of the open archive found again by name in a folder,
 * as on the desktop: which they are said first, then what would be found
 * there, done once confirmed. Only where the files are changes. */
class ArchiveRelinkModel : ViewModel() {
    var state by mutableStateOf<ArchiveRelink?>(null)
        private set
    private var busy = false

    fun ask(app: Scout4AllApplication) {
        if (state != null) return
        step {
            // only the app reads the documents: the ones it can aren't missing
            val found = app.core { it.missingVideos() }
            ArchiveRelink.Asked(
                withContext(Dispatchers.IO) { found.filterNot { it.document && sizeOf(app, it.source) != null } },
            )
        }
    }

    /** What would be found in the folder: nothing changed. */
    fun lookIn(app: Scout4AllApplication, tree: Uri) {
        val asked = state as? ArchiveRelink.Asked ?: return
        step {
            val candidates = withContext(Dispatchers.IO) { filesOfFolder(app, tree) }
            ArchiveRelink.Planned(app.core { it.relinkPlan(asked.missing, candidates) }, tree)
        }
    }

    /** What was shown done: the folder kept readable only now. */
    fun confirm(app: Scout4AllApplication) {
        val planned = (state as? ArchiveRelink.Planned)?.takeIf { it.plan.found.isNotEmpty() } ?: return
        step {
            // kept readable after the phone restarts
            runCatching {
                app.contentResolver.takePersistableUriPermission(planned.tree, Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            keepWritable(app, planned.tree)
            val failed = try {
                app.core { it.relinkVideos(planned.plan.found) }
                app.videosChanged()
                null
            } catch (e: MobileException) {
                e.reason
            }
            val linked = if (failed == null) planned.plan.found.size else 0
            ArchiveRelink.Over(linked, planned.plan.left, failed)
        }
    }

    /** One step at a time, a second touch meanwhile ignored. */
    private fun step(next: suspend () -> ArchiveRelink) {
        if (busy) return
        busy = true
        viewModelScope.launch {
            state = try {
                next()
            } catch (e: MobileException) {
                ArchiveRelink.Failed(e.reason)
            } catch (e: IOException) {
                ArchiveRelink.Failed(e.localizedMessage ?: e.toString())
            } catch (e: RuntimeException) {
                // what the provider of the folder throws: gone, not readable
                ArchiveRelink.Failed(e.localizedMessage ?: e.toString())
            } finally {
                busy = false
            }
        }
    }

    fun close() {
        state = null
    }
}

/** The dialog of the finding, if any, with the choice of the folder. */
@Composable
fun ArchiveRelinkDialog(model: ArchiveRelinkModel) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val folder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
        tree?.let { model.lookIn(app, it) }
    }
    val s = model.state ?: return
    val yes = when {
        s is ArchiveRelink.Asked && s.missing.isNotEmpty() ->
            stringResource(R.string.relink_choose_folder) to { folder.launch(null) }
        s is ArchiveRelink.Planned && s.plan.found.isNotEmpty() ->
            stringResource(R.string.relink_yes) to { model.confirm(app) }
        else -> null
    }
    SaidDialog(stringResource(R.string.relink_archive), relinkSaid(s), onClose = model::close, yes = yes)
}

@Composable
private fun relinkSaid(state: ArchiveRelink): List<Notice> = when (state) {
    is ArchiveRelink.Asked -> listOf(
        Notice.info(
            when {
                state.missing.isEmpty() -> stringResource(R.string.relink_nothing)
                else -> stringResource(R.string.relink_archive_ask, filesSaid(state.missing.map { it.name to it.users }))
            },
        ),
    )
    is ArchiveRelink.Planned -> listOfNotNull(
        state.plan.found.takeIf { it.isNotEmpty() }?.let { found ->
            val files = filesSaid(found.map { it.missing.name to it.missing.users })
            Notice.info(stringResource(R.string.relink_preview, files))
        },
        leftSaid(state.plan.left),
    )
    is ArchiveRelink.Over -> listOfNotNull(
        state.failed?.let { Notice.error(it) }
            ?: Notice.info(pluralStringResource(R.plurals.video_relinked, state.linked, state.linked)),
        leftSaid(state.left),
    )
    is ArchiveRelink.Failed -> listOf(Notice.error(state.why))
}

/** The files still missing, as the user knows them. */
@Composable
private fun leftSaid(left: List<MissingVideo>): Notice? =
    left.takeIf { it.isNotEmpty() }
        ?.let { files ->
            val said = filesSaid(files.map { it.name to it.users }).trim().split("\n").joinToString("; ")
            Notice.warning(stringResource(R.string.video_relink_left, said))
        }
