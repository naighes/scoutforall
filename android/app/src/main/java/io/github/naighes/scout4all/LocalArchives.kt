package io.github.naighes.scout4all

import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.viewmodel.compose.viewModel
import io.github.naighes.scout4all.core.LocalArchiveEntry
import io.github.naighes.scout4all.core.LocalArchiveVideos
import io.github.naighes.scout4all.core.MobileException
import kotlinx.coroutines.launch

private sealed interface LocalArchivesState {
    data object Loading : LocalArchivesState
    data class Loaded(val archives: List<LocalArchiveEntry>) : LocalArchivesState
    data class Failed(val message: String) : LocalArchivesState
}

/** The archive created has no id yet, in the dialog of its name. */
private const val NEW = ""

/** The archives, as on the desktop: a touch opens one, and the app starts
 * again on it; new ones, new or imported from a file, their names and their
 * deletion, confirmed by writing the name. The default one keeps its name and is never deleted,
 * nor is the open one, which is exported whole and whose videos are
 * collected into it, copied out of it or found again. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LocalArchivesScreen(onBack: () -> Unit) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    var changes by rememberSaveable { mutableIntStateOf(0) }
    val state by produceState<LocalArchivesState>(LocalArchivesState.Loading, changes) {
        value = try {
            LocalArchivesState.Loaded(app.core { it.localArchives() })
        } catch (e: MobileException) {
            LocalArchivesState.Failed(e.reason)
        }
    }
    // the id of the archive whose name is written, NEW for a new one
    var naming by rememberSaveable { mutableStateOf<String?>(null) }
    var deleting by rememberSaveable { mutableStateOf<String?>(null) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    FailureDialog(error) { error = null }
    val collect = viewModel<CollectModel>()
    CollectDialog(collect)
    val copyOut = viewModel<CopyOutModel>()
    CopyOutDialog(copyOut)
    val relink = viewModel<ArchiveRelinkModel>()
    ArchiveRelinkDialog(relink)
    val export = viewModel<ExportArchiveModel>()
    ExportArchiveDialog(export)
    val import = viewModel<ImportArchiveModel>()
    val list = rememberLazyListState()
    // the one imported shown, not opened
    val imported = (state as? LocalArchivesState.Loaded)?.archives?.indexOfFirst { it.id == import.imported } ?: -1
    LaunchedEffect(import.imported, imported) {
        if (import.imported != null && imported >= 0) {
            list.animateScrollToItem(imported)
            import.shown()
        }
    }
    LaunchedEffect(import.count) { if (import.count > 0) changes++ }
    val chooseFile = rememberArchiveChoice(import)
    // the terms take the whole screen
    if (import.state is ImportWhole.Terms) {
        ImportArchiveTerms(import)
        return
    }
    ImportArchiveDialog(import)
    val open = { archive: LocalArchiveEntry ->
        scope.launch {
            try {
                app.core { it.chooseArchive(archive.id) }
                // the open one only remembered, e.g. in place of one that
                // couldn't be opened
                if (!archive.open) app.startAgain()
            } catch (e: MobileException) {
                error = e.reason
            }
        }
        Unit
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.local_archives), Modifier.title()) },
                navigationIcon = { BackButton(onBack) },
                actions = {
                    IconButton(onClick = chooseFile) {
                        Icon(painterResource(R.drawable.ic_import), contentDescription = stringResource(R.string.import_local_archive))
                    }
                },
            )
        },
        floatingActionButton = {
            FloatingActionButton(onClick = { naming = NEW }) {
                Icon(Icons.Filled.Add, contentDescription = stringResource(R.string.new_local_archive))
            }
        },
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        when (val s = state) {
            LocalArchivesState.Loading -> Centered(modifier) { CircularProgressIndicator() }
            is LocalArchivesState.Failed -> LoadFailed(s.message, modifier)
            is LocalArchivesState.Loaded -> {
                // the last one scrolls above the button
                LazyColumn(modifier, state = list, contentPadding = PaddingValues(bottom = 88.dp)) {
                    items(s.archives, key = { it.id.orEmpty() }) { archive ->
                        ArchiveRow(
                            archive,
                            onClick = { open(archive) },
                            onRename = { naming = archive.id },
                            onDelete = { deleting = archive.id },
                            onExport = { export.ask(app) },
                            onCollect = { collect.ask(app) },
                            onCopyOut = { copyOut.ask(app) },
                            onRelink = { relink.ask(app) },
                        )
                    }
                }
                naming?.let { id ->
                    val renamed = s.archives.firstOrNull { it.id == id }
                    NameDialog(
                        renamed,
                        onSaved = {
                            naming = null
                            changes++
                        },
                        onDismiss = { naming = null },
                    )
                }
                s.archives.firstOrNull { it.id != null && it.id == deleting }?.let { archive ->
                    TypedDeletionDialog(
                        archive,
                        onConfirm = {
                            deleting = null
                            scope.launch {
                                try {
                                    app.core { core -> archive.id?.let(core::deleteLocalArchive) }
                                    changes++
                                } catch (e: MobileException) {
                                    error = e.reason
                                }
                            }
                        },
                        onDismiss = { deleting = null },
                        onFailed = {
                            deleting = null
                            error = it
                        },
                    )
                }
            }
        }
    }
}

/** One archive: touched, it opens. Everything else about it is in its own
 * menu, so that it is clear whose it is: renaming and deleting, and, for the
 * open one only (the others are never read), its export and its videos. */
@Composable
private fun ArchiveRow(
    archive: LocalArchiveEntry,
    onClick: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
    onExport: () -> Unit,
    onCollect: () -> Unit,
    onCopyOut: () -> Unit,
    onRelink: () -> Unit,
) = BoxRow(
    onClick = onClick,
    modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
    head = { Initials(archive.name.take(1).uppercase()) },
    tail = {
        // the default one is not renamed, and is open when nothing else is
        if (archive.id != null || archive.open) {
            MoreMenu("${stringResource(R.string.more_actions)}: ${archive.name}") { close ->
                if (archive.id != null) {
                    MenuEntry(stringResource(R.string.rename_local_archive), Icons.Filled.Edit, close, onRename)
                }
                if (archive.open) {
                    MenuEntry(stringResource(R.string.export_local_archive), painterResource(R.drawable.ic_save), close, onExport)
                    MenuEntry(stringResource(R.string.collect_videos), painterResource(R.drawable.ic_collect), close, onCollect)
                    MenuEntry(stringResource(R.string.copy_videos_out), painterResource(R.drawable.ic_video), close, onCopyOut)
                    MenuEntry(stringResource(R.string.relink_archive), Icons.Filled.Search, close, onRelink)
                } else if (archive.id != null) {
                    MenuEntry(stringResource(R.string.delete_local_archive), Icons.Filled.Delete, close, onDelete)
                }
            }
        }
    },
) {
    Text(archive.name, style = MaterialTheme.typography.bodyLarge)
    if (archive.open) {
        Text(
            stringResource(R.string.local_archive_in_use),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.primary,
        )
    }
}

/** The name of a new archive, or of `renamed`; a name refused is told
 * under it. A new one is not opened. */
@Composable
private fun NameDialog(renamed: LocalArchiveEntry?, onSaved: () -> Unit, onDismiss: () -> Unit) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    var name by rememberSaveable { mutableStateOf(renamed?.name.orEmpty()) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    val save = {
        scope.launch {
            try {
                app.core { core ->
                    when (val id = renamed?.id) {
                        null -> core.createLocalArchive(name).let {}
                        else -> core.renameLocalArchive(id, name)
                    }
                }
                onSaved()
            } catch (e: MobileException) {
                error = e.reason
            }
        }
        Unit
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        // as the deletion: the width by hand
        modifier = Modifier.padding(horizontal = 24.dp),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        title = {
            Text(stringResource(if (renamed == null) R.string.new_local_archive else R.string.rename_local_archive))
        },
        text = {
            OutlinedTextField(
                value = name,
                onValueChange = {
                    name = it
                    error = null
                },
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.name)) },
                singleLine = true,
                isError = error != null,
                supportingText = noteOf(error),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Sentences,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { save() }),
            )
        },
        confirmButton = { TextButton(onClick = save) { Text(stringResource(R.string.save)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/** How many videos go with the archive, and what they weigh. */
@Composable
private fun videosGone(videos: LocalArchiveVideos): String = when (val count = videos.count.toInt()) {
    0 -> stringResource(R.string.delete_local_archive_no_videos)
    else -> pluralStringResource(
        R.plurals.delete_local_archive_videos,
        count,
        count,
        Formatter.formatShortFileSize(LocalContext.current, videos.bytes.toLong()),
    )
}

/** An archive is deleted only once its name is written, and once told what
 * videos go with it: nothing is asked before they're counted. */
@Composable
private fun TypedDeletionDialog(
    archive: LocalArchiveEntry,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    onFailed: (String) -> Unit,
) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val videos by produceState<LocalArchiveVideos?>(null, archive.id) {
        value = try {
            app.core { core -> archive.id?.let(core::localArchiveVideos) }
        } catch (e: MobileException) {
            onFailed(e.reason)
            null
        }
    }
    val counted = videos ?: return
    val name = archive.name
    var written by rememberSaveable { mutableStateOf("") }
    val named = sameName(written, name)
    DeletionDialog(
        "${stringResource(R.string.delete_local_archive_text, name)}\n\n${videosGone(counted)}",
        onConfirm = onConfirm,
        onDismiss = onDismiss,
        confirm = stringResource(R.string.delete_local_archive),
        enabled = named,
    ) {
        OutlinedTextField(
            value = written,
            onValueChange = { written = it },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.delete_local_archive_name, name)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { if (named) onConfirm() }),
        )
    }
}
