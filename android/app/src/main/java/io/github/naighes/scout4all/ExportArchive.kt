package io.github.naighes.scout4all

import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.naighes.scout4all.core.ExportedArchive
import io.github.naighes.scout4all.core.LocalArchiveContents
import io.github.naighes.scout4all.core.MobileException
import java.io.IOException
import kotlinx.coroutines.launch

/** Where the export of the whole open archive is. */
sealed interface ExportWhole {
    /** to confirm */
    data class Asked(
        val held: LocalArchiveContents,
        val contacts: Boolean,
        /** whether there's a choice about the statistics, to say it stays out */
        val statistics: Boolean,
    ) : ExportWhole

    data object Making : ExportWhole

    /** the file made, to share or to save */
    class Made(val archive: ExportedArchive, val share: Boolean) : ExportWhole

    /** where to save it being chosen by the user */
    class Saving(val archive: ExportedArchive) : ExportWhole
}

/** The whole open archive exported, as on the desktop: what goes in the file
 * and what stays out said first, with the contacts to choose; then the file
 * made once, to share or to save. */
class ExportArchiveModel : ViewModel() {
    var state by mutableStateOf<ExportWhole?>(null)
        private set
    var error by mutableStateOf<String?>(null)
    private var asking = false

    fun ask(app: Scout4AllApplication) {
        if (asking || state != null) return
        asking = true
        viewModelScope.launch {
            try {
                state = app.core {
                    ExportWhole.Asked(it.localArchiveContents(), it.archiveContacts(), it.offersStatisticsUpload())
                }
            } catch (e: MobileException) {
                error = e.reason
            } finally {
                asking = false
            }
        }
    }

    /** The choice remembered, as for the other exports. */
    fun setContacts(app: Scout4AllApplication, included: Boolean) {
        viewModelScope.launch {
            try {
                app.core { it.setArchiveContacts(included) }
                (state as? ExportWhole.Asked)?.let { state = it.copy(contacts = included) }
            } catch (e: MobileException) {
                error = e.reason
            }
        }
    }

    fun make(app: Scout4AllApplication, share: Boolean) {
        if (state !is ExportWhole.Asked) return
        state = ExportWhole.Making
        viewModelScope.launch {
            state = try {
                ExportWhole.Made(app.core { it.exportLocalArchive() }, share)
            } catch (e: MobileException) {
                error = e.reason
                null
            }
        }
    }

    /** Written where chosen, if anywhere; here, as it outlives the activity
     * made again behind the choice. */
    fun save(app: Scout4AllApplication, uri: Uri?) {
        val made = (state as? ExportWhole.Saving)?.archive
        state = null
        if (uri == null) return
        viewModelScope.launch {
            try {
                // made again when the app was closed meanwhile
                val archive = made ?: app.core { it.exportLocalArchive() }
                app.write(uri, archive.bytes)
                Toast.makeText(app, R.string.archive_saved, Toast.LENGTH_SHORT).show()
            } catch (e: MobileException) {
                error = e.reason
            } catch (e: IOException) {
                error = e.localizedMessage ?: app.getString(R.string.archive_not_saved)
            } catch (_: SecurityException) {
                error = app.getString(R.string.archive_not_saved)
            }
        }
    }

    fun saving(archive: ExportedArchive) {
        state = ExportWhole.Saving(archive)
    }

    fun close() {
        state = null
    }
}

/** The dialog of the export, if any, then the share sheet or the choice of
 * where to save. */
@Composable
fun ExportArchiveDialog(model: ExportArchiveModel) {
    val context = LocalContext.current
    val app = context.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    FailureDialog(model.error) { model.error = null }
    val notRead = stringResource(R.string.archive_not_saved)
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(ZIP)) { model.save(app, it) }
    when (val s = model.state) {
        null, is ExportWhole.Saving -> {}
        is ExportWhole.Asked -> AskedDialog(
            s,
            onContacts = { model.setContacts(app, it) },
            onShare = { model.make(app, share = true) },
            onSave = { model.make(app, share = false) },
            onCancel = model::close,
        )
        ExportWhole.Making -> MakingDialog()
        is ExportWhole.Made -> {
            MakingDialog()
            LaunchedEffect(s) {
                if (s.share) {
                    model.close()
                    // not in this effect, gone once closed
                    scope.launch {
                        try {
                            context.share(s.archive)
                        } catch (e: IOException) {
                            model.error = e.localizedMessage ?: notRead
                        }
                    }
                } else {
                    model.saving(s.archive)
                    save.launch(s.archive.fileName)
                }
            }
        }
    }
}

@Composable
private fun AskedDialog(
    asked: ExportWhole.Asked,
    onContacts: (Boolean) -> Unit,
    onShare: () -> Unit,
    onSave: () -> Unit,
    onCancel: () -> Unit,
) = AlertDialog(
    onDismissRequest = onCancel,
    title = { Text(stringResource(R.string.export_local_archive)) },
    text = {
        val held = asked.held
        Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Heading(R.string.export_holds)
            val counts = listOf(
                R.string.teams to held.teams,
                R.string.persons to held.persons,
                R.string.matches to held.matches,
                R.string.tr_sessions to held.sessions,
            ).map { (what, n) -> "${stringResource(what)}: $n" }
            Text(counts.joinToString(" · "))
            Text(stringResource(R.string.export_also, held.videos.toInt()))
            Heading(R.string.export_leaves)
            Text(
                stringResource(
                    if (asked.statistics) R.string.export_left_out else R.string.export_left_out_without_statistics,
                ),
            )
            val inside = held.videosInside.toInt()
            if (inside > 0) {
                Banner(Level.WARNING, pluralStringResource(R.plurals.export_videos_inside, inside, inside))
            }
            Row(
                Modifier.fillMaxWidth().toggleable(asked.contacts, role = Role.Checkbox, onValueChange = onContacts),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Checkbox(checked = asked.contacts, onCheckedChange = null)
                Text(stringResource(R.string.include_contacts))
            }
            if (!asked.contacts) {
                Text(stringResource(R.string.export_without_contacts), style = MaterialTheme.typography.bodySmall)
            }
        }
    },
    confirmButton = {
        TextButton(onClick = onShare) { Text(stringResource(R.string.share)) }
        TextButton(onClick = onSave) { Text(stringResource(R.string.save_to_file)) }
    },
    dismissButton = { TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) } },
)

@Composable
private fun Heading(text: Int) = Text(stringResource(text), style = MaterialTheme.typography.titleSmall)

/** The file being made: nothing else is done meanwhile. */
@Composable
private fun MakingDialog() = AlertDialog(
    onDismissRequest = {},
    title = { Text(stringResource(R.string.export_local_archive)) },
    text = {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stringResource(R.string.export_in_progress))
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    },
    confirmButton = {},
)
