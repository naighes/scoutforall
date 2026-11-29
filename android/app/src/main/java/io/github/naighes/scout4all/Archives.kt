package io.github.naighes.scout4all

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.selectable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.work.ExistingWorkPolicy
import io.github.naighes.scout4all.core.ArchivePreview
import io.github.naighes.scout4all.core.ExportedArchive
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.Scout4All
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** The archives are the zip of the CLI. */
const val ZIP = "application/zip"

/** What shares the archive `export` makes (Quick Share, WhatsApp, e-mail…)
 * or saves it to a file the user chooses (Download, Drive, a USB stick). The
 * archive is made again for each, so it has the latest data. */
class Exporter(
    val share: () -> Unit,
    val save: () -> Unit,
    /** whether the archives carry the contacts of the persons, remembered
     * by the core */
    val contacts: Boolean,
    val setContacts: (Boolean) -> Unit,
    /** whether the archive of a team carries its matches, remembered too;
     * null where there's nothing to choose */
    val matches: Boolean? = null,
    val setMatches: (Boolean) -> Unit = {},
)

/** The `Exporter` of `export`, with the dialog of what goes wrong. */
@Composable
fun rememberExporter(ofTeam: Boolean = false, export: (Scout4All) -> ExportedArchive): Exporter {
    val context = LocalContext.current
    val app = context.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    FailureDialog(error) { error = null }
    var contacts by remember { mutableStateOf(false) }
    var matches by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        contacts = app.core { it.archiveContacts() }
        matches = app.core { it.archiveMatches() }
    }
    val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument(ZIP)) { uri ->
        uri?.let {
            scope.launch {
                context.report({ error = it }) {
                    val archive = app.core(export)
                    context.write(it, archive.bytes)
                    R.string.archive_saved
                }
            }
        }
    }
    return Exporter(
        share = {
            scope.launch {
                context.report({ error = it }) {
                    context.share(app.core(export))
                    null
                }
            }
        },
        save = {
            scope.launch {
                context.report({ error = it }) {
                    save.launch(app.core(export).fileName)
                    null
                }
            }
        },
        contacts = contacts,
        setContacts = { included ->
            scope.launch {
                context.report({ error = it }) {
                    app.core { it.setArchiveContacts(included) }
                    contacts = included
                    null
                }
            }
        },
        matches = matches.takeIf { ofTeam },
        setMatches = { included ->
            scope.launch {
                context.report({ error = it }) {
                    app.core { it.setArchiveMatches(included) }
                    matches = included
                    null
                }
            }
        },
    )
}

/** The entries of a `MoreMenu` that export: share, or save to a file, with
 * the contacts or without. */
@Composable
fun ColumnScope.ExportEntries(exporter: Exporter, close: () -> Unit) {
    MenuEntry(stringResource(R.string.share), Icons.Filled.Share, close, exporter.share)
    MenuEntry(stringResource(R.string.save_to_file), painterResource(R.drawable.ic_save), close, exporter.save)
    exporter.matches?.let { included ->
        TickEntry(R.string.include_matches, included, exporter.setMatches)
        // what the matches bring, told once they're in
        if (included) {
            Text(
                stringResource(R.string.include_matches_note),
                Modifier.widthIn(max = 280.dp).padding(horizontal = 12.dp, vertical = 4.dp),
                style = MaterialTheme.typography.bodySmall,
            )
        }
    }
    TickEntry(R.string.include_contacts, exporter.contacts, exporter.setContacts)
}

/** Ticked or not, the menu stays open to export. */
@Composable
private fun TickEntry(label: Int, ticked: Boolean, onTick: (Boolean) -> Unit) =
    DropdownMenuItem(
        text = { Text(stringResource(label)) },
        leadingIcon = { Checkbox(checked = ticked, onCheckedChange = null) },
        onClick = { onTick(!ticked) },
        modifier = Modifier.semantics { toggleableState = ToggleableState(ticked) },
    )

/** Exports from a button of the top bar: a menu to share or save. */
@Composable
fun ExportButton(description: String, export: (Scout4All) -> ExportedArchive) = Box {
    val exporter = rememberExporter(export = export)
    var open by rememberSaveable { mutableStateOf(false) }
    IconButton(onClick = { open = true }) {
        Icon(Icons.Filled.Share, contentDescription = description)
    }
    Menu(expanded = open, onDismissRequest = { open = false }) {
        ExportEntries(exporter) { open = false }
    }
}

/** An archive chosen to import, with what it holds. */
private class Chosen(val bytes: ByteArray, val fileName: String?, val preview: ArchivePreview)

/** The archive being imported, or why it wasn't: they outlive the activity
 * made again (another language, the dark theme, a split window). Not in
 * the saved state: an archive may be larger than it allows. */
private class ImportViewModel : ViewModel() {
    var chosen by mutableStateOf<Chosen?>(null)
    var error by mutableStateOf<String?>(null)
}

/** Imports an archive from a file the user chooses (Download, Drive, a USB
 * stick): a team, or a match into `teamId` (any team of its players when
 * null). */
@Composable
fun ImportButton(
    description: String,
    teamId: String?,
    onTeam: (String) -> Unit,
    onMatch: (teamId: String, matchId: String) -> Unit,
    onDvw: (() -> Unit)? = null,
) {
    val import = rememberImport(teamId, onTeam, onMatch, onDvw)
    // some apps don't say a zip is a zip; a DataVolley file has no type of
    // its own
    val types = listOfNotNull(ZIP, "application/x-zip-compressed", "application/octet-stream", onDvw?.let { "text/plain" })
    val open = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let(import)
    }
    IconButton(onClick = { open.launch(types.toTypedArray()) }) {
        Icon(painterResource(R.drawable.ic_import), contentDescription = description)
    }
}

/** Reads the archive at a uri and shows what it holds; imported once
 * confirmed, then shows what was imported. Also for the archives another
 * app opens with this one ("Open with", Quick Share, WhatsApp…). A
 * DataVolley file, given `onDvw`, is kept by the app and imported on a
 * screen of its own. */
@Composable
fun rememberImport(
    teamId: String?,
    onTeam: (String) -> Unit,
    onMatch: (teamId: String, matchId: String) -> Unit,
    onDvw: (() -> Unit)? = null,
): (Uri) -> Unit {
    val context = LocalContext.current
    val app = context.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    val state = viewModel(key = "import-$teamId") { ImportViewModel() }
    FailureDialog(state.error) { state.error = null }
    state.chosen?.let { c ->
        ImportDialog(c.preview, teamId, onDismiss = { state.chosen = null }) { into ->
            state.chosen = null
            scope.launch {
                context.report({ state.error = it }) {
                    when (into) {
                        null -> {
                            val team = app.core { it.importTeam(c.bytes, c.fileName) }
                            app.sendUploads(ExistingWorkPolicy.APPEND_OR_REPLACE)
                            onTeam(team.id)
                            context.imported(R.string.team_imported, team.summary)
                        }
                        else -> {
                            val m = app.core { it.importMatch(c.bytes, into) }
                            app.sendUploads(ExistingWorkPolicy.APPEND_OR_REPLACE)
                            onMatch(into, m.id)
                            context.imported(R.string.match_imported, m.summary)
                        }
                    }
                }
            }
        }
    }
    return { uri ->
        scope.launch {
            context.report({ state.error = it }) {
                val (bytes, fileName) = context.read(uri)
                when {
                    onDvw != null && isDvw(fileName) -> {
                        app.dvw = DvwOpened(bytes, fileName, teamId)
                        // the navigation, on the main thread only
                        withContext(Dispatchers.Main) { onDvw() }
                    }
                    else -> {
                        val preview = app.core { core -> core.previewArchive(bytes, fileName, teamId) }
                        state.chosen = Chosen(bytes, fileName, preview)
                    }
                }
                null
            }
        }
    }
}

/** What the archive holds, to confirm importing it: `onImport` gets the team
 * a match goes into, null for a team. */
@Composable
private fun ImportDialog(
    preview: ArchivePreview,
    teamId: String?,
    onDismiss: () -> Unit,
    onImport: (into: String?) -> Unit,
) {
    val teams = (preview as? ArchivePreview.Match)?.teams.orEmpty()
    // the one team it may go into (a match of the database brings its own),
    // else the team it's imported from, else the first to choose from
    var into by rememberSaveable { mutableStateOf(teams.singleOrNull()?.id ?: teamId ?: teams.firstOrNull()?.id) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Text(stringResource(if (preview !is ArchivePreview.Match) R.string.import_team_title else R.string.import_match_title))
        },
        text = {
            Column {
                when (preview) {
                    is ArchivePreview.Team -> {
                        val players = preview.players.toInt()
                        TeamHead(preview.logo, preview.name)
                        val matches = preview.matches.toInt()
                        val counts = listOfNotNull(
                            "${preview.year}",
                            pluralStringResource(R.plurals.players, players, players),
                            if (matches > 0) pluralStringResource(R.plurals.matches_count, matches, matches) else null,
                        )
                        Text(counts.joinToString(" · "))
                    }
                    // the screen of its own comes with TODO/021 step 24
                    is ArchivePreview.Training -> {
                        TeamHead(preview.logo, preview.name)
                        Text("${preview.year}")
                    }
                    is ArchivePreview.Match -> {
                        val place = stringResource(if (preview.home) R.string.home else R.string.away)
                        Text(preview.opponent, style = MaterialTheme.typography.titleMedium)
                        Text("${matchDate(preview.date)} · $place · ${preview.won}-${preview.lost}")
                        // which team, when it's opened outside of one
                        if (teamId == null) TeamChoices(teams, into) { into = it }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = { onImport(if (preview is ArchivePreview.Match) into else null) }) {
                Text(stringResource(R.string.import_archive))
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/** The team of the archive: its picture and its name. */
@Composable
private fun TeamHead(logo: ByteArray?, name: String) =
    Row(
        Modifier.padding(bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        LogoOrInitials(logo, name, 48.dp, boxed = true)
        Text(name, style = MaterialTheme.typography.titleMedium)
    }

/** The team of the match: its name when there's one, to choose otherwise. */
@Composable
private fun TeamChoices(teams: List<io.github.naighes.scout4all.core.TeamChoice>, chosen: String?, onChoose: (String) -> Unit) {
    Text(
        stringResource(R.string.into_team),
        modifier = Modifier.padding(top = 16.dp),
        style = MaterialTheme.typography.labelLarge,
    )
    when (teams.size) {
        1 -> TeamLine(teams[0])
        else -> teams.forEach { team ->
            Row(
                Modifier.fillMaxWidth().selectable(selected = team.id == chosen, onClick = { onChoose(team.id) }),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                RadioButton(selected = team.id == chosen, onClick = null)
                TeamLine(team, Modifier.padding(start = 8.dp))
            }
        }
    }
}

/** A team to choose: its picture and its name. */
@Composable
private fun TeamLine(team: io.github.naighes.scout4all.core.TeamChoice, modifier: Modifier = Modifier) =
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        LogoOrInitials(team.logo, team.name, 32.dp)
        Text(team.name, modifier = Modifier.padding(start = 8.dp))
    }

/** The content of the file and its name, when the app that has it says. */
private suspend fun Context.read(uri: Uri): Pair<ByteArray, String?> = withContext(Dispatchers.IO) {
    val bytes = contentResolver.openInputStream(uri)?.use { it.readBytes() }
        ?: throw IOException(getString(R.string.file_not_read))
    val name = contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
        if (it.moveToFirst()) it.getString(0) else null
    }
    // a file of the phone (file://) has no provider to tell it
    bytes to (name ?: uri.lastPathSegment)
}

/** What was imported: the message alone (shown briefly by `report`), or
 * with what was found here already, shown longer. */
private fun Context.imported(message: Int, summary: String?): Int? = when (summary) {
    null -> message
    else -> {
        Toast.makeText(this, "${getString(message)}\n$summary", Toast.LENGTH_LONG).show()
        null
    }
}

/** Runs `action`, then shows the message it returns, briefly; what went
 * wrong goes to `onError`, to be read in full. */
private suspend fun Context.report(onError: (String) -> Unit, action: suspend () -> Int?) {
    try {
        action()?.let { Toast.makeText(this, it, Toast.LENGTH_SHORT).show() }
    } catch (e: MobileException) {
        onError(e.reason)
    } catch (e: IOException) {
        onError(e.localizedMessage ?: getString(R.string.file_not_read))
    } catch (_: SecurityException) {
        // the app that has the file didn't let this one read it
        onError(getString(R.string.file_not_read))
    }
}

/** The share sheet, with the archive in a file of the cache that the
 * receiving app may read. */
private suspend fun Context.share(archive: ExportedArchive) {
    val file = withContext(Dispatchers.IO) {
        File(cacheDir, EXPORTS).apply { mkdirs() }.resolve(archive.fileName).apply { writeBytes(archive.bytes) }
    }
    val uri = FileProvider.getUriForFile(this, "$packageName.files", file)
    val send = Intent(Intent.ACTION_SEND).apply {
        type = ZIP
        putExtra(Intent.EXTRA_STREAM, uri)
        // the preview of the sheet shows the name of the file
        clipData = ClipData.newRawUri(archive.fileName, uri)
        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
    }
    startActivity(Intent.createChooser(send, null))
}

private suspend fun Context.write(uri: Uri, bytes: ByteArray) = withContext(Dispatchers.IO) {
    contentResolver.openOutputStream(uri, "wt")?.use { it.write(bytes) }
        ?: throw IOException(getString(R.string.archive_not_saved))
}

/** The folder of the cache with the archives shared, as in `file_paths.xml`. */
private const val EXPORTS = "exports"
