package io.github.naighes.scout4all

import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import io.github.naighes.scout4all.core.CheckedArchive
import io.github.naighes.scout4all.core.MobileException
import java.io.IOException
import kotlinx.coroutines.launch

/** Where the import of a whole archive is. */
sealed interface ImportWhole {
    /** the file read, and whether it can be imported */
    data object Checking : ImportWhole

    /** the terms of use, to accept again */
    class Terms(val checked: CheckedArchive) : ImportWhole

    /** the name of the new archive, with why the last one was refused */
    class Naming(val checked: CheckedArchive, val refused: String? = null) : ImportWhole

    data object Importing : ImportWhole
}

/** A whole archive imported as a new one, as on the desktop: the file chosen
 * checked first, the terms of use shown again, then the name of the new
 * archive. Here, not in the saved state: an archive may be larger than it
 * allows. The archive checked holds a database as large as it in memory,
 * which the collector of Kotlin doesn't see: it is let go ([CheckedArchive.close])
 * as soon as the import is left, fails or is done. */
class ImportArchiveModel : ViewModel() {
    var state by mutableStateOf<ImportWhole?>(null)
        private set
    var error by mutableStateOf<String?>(null)

    /** the name being written, nothing proposed */
    var name by mutableStateOf("")
        private set

    /** the id of the archive just imported, until shown in the list */
    var imported by mutableStateOf<String?>(null)
        private set

    /** how many were imported: the list is read again */
    var count by mutableIntStateOf(0)
        private set

    fun check(app: Scout4AllApplication, uri: Uri) {
        if (state != null) return
        state = ImportWhole.Checking
        name = ""
        viewModelScope.launch {
            state = try {
                val (bytes, _) = app.read(uri)
                ImportWhole.Terms(app.core { it.checkLocalArchive(bytes) })
            } catch (e: MobileException) {
                refuse(e.reason)
            } catch (e: IOException) {
                refuse(e.localizedMessage ?: app.getString(R.string.file_not_read))
            } catch (_: SecurityException) {
                refuse(app.getString(R.string.file_not_read))
            }
        }
    }

    private fun refuse(why: String): ImportWhole? {
        error = why
        return null
    }

    fun accept() {
        (state as? ImportWhole.Terms)?.let { state = ImportWhole.Naming(it.checked) }
    }

    fun write(text: String) {
        name = text
        (state as? ImportWhole.Naming)?.let { state = ImportWhole.Naming(it.checked) }
    }

    fun start(app: Scout4AllApplication) {
        val naming = state as? ImportWhole.Naming ?: return
        state = ImportWhole.Importing
        viewModelScope.launch {
            state = try {
                imported = app.core { naming.checked.`import`(name) }
                app.videosChanged()
                count++
                null
            } catch (e: MobileException.InvalidArchiveName) {
                // told under it, to write another
                ImportWhole.Naming(naming.checked, e.reason)
            } catch (e: MobileException) {
                refuse(e.reason)
            }
            if (state !is ImportWhole.Naming) naming.checked.close()
        }
    }

    fun shown() {
        imported = null
    }

    fun cancel() {
        held()?.close()
        state = null
    }

    override fun onCleared() {
        held()?.close()
    }

    /** The archive checked, while it waits for the terms or a name. */
    private fun held(): CheckedArchive? = when (val s = state) {
        is ImportWhole.Terms -> s.checked
        is ImportWhole.Naming -> s.checked
        else -> null
    }
}

/** What chooses the file to import. */
@Composable
fun rememberArchiveChoice(model: ImportArchiveModel): () -> Unit {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val open = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        uri?.let { model.check(app, it) }
    }
    // some apps don't say a zip is a zip
    return { open.launch(arrayOf(ZIP, "application/x-zip-compressed", "application/octet-stream")) }
}

/** The terms of use, in place of the screen: back leaves the import. */
@Composable
fun ImportArchiveTerms(model: ImportArchiveModel) {
    BackHandler(onBack = model::cancel)
    TermsScreen(onAccept = { model.accept() }, onBack = {}, onCancel = model::cancel, statistics = false)
}

/** The dialog of the import, if any but the terms. */
@Composable
fun ImportArchiveDialog(model: ImportArchiveModel) {
    FailureDialog(model.error) { model.error = null }
    when (val s = model.state) {
        null, is ImportWhole.Terms -> {}
        is ImportWhole.Naming -> NamingDialog(model, s.refused)
        ImportWhole.Checking, ImportWhole.Importing -> ImportingDialog()
    }
}

@Composable
private fun NamingDialog(model: ImportArchiveModel, refused: String?) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    AlertDialog(
        onDismissRequest = model::cancel,
        // the width by hand, as the other dialogs with a field; a touch
        // outside would throw the import away
        modifier = Modifier.padding(horizontal = 24.dp),
        properties = DialogProperties(usePlatformDefaultWidth = false, dismissOnClickOutside = false),
        title = { Text(stringResource(R.string.import_local_archive)) },
        text = {
            OutlinedTextField(
                value = model.name,
                onValueChange = model::write,
                modifier = Modifier.fillMaxWidth(),
                label = { Text(stringResource(R.string.name)) },
                singleLine = true,
                isError = refused != null,
                supportingText = noteOf(refused),
                keyboardOptions = KeyboardOptions(
                    capitalization = KeyboardCapitalization.Sentences,
                    imeAction = ImeAction.Done,
                ),
                keyboardActions = KeyboardActions(onDone = { model.start(app) }),
            )
        },
        confirmButton = {
            TextButton(onClick = { model.start(app) }) { Text(stringResource(R.string.import_archive)) }
        },
        dismissButton = { TextButton(onClick = model::cancel) { Text(stringResource(R.string.cancel)) } },
    )
}

/** The file being read or written: nothing else is done meanwhile. */
@Composable
private fun ImportingDialog() = AlertDialog(
    onDismissRequest = {},
    title = { Text(stringResource(R.string.import_local_archive)) },
    text = {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(stringResource(R.string.import_local_archive_progress))
            LinearProgressIndicator(Modifier.fillMaxWidth())
        }
    },
    confirmButton = {},
)
