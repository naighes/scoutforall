package io.github.naighes.scout4all

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.Alignment
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import kotlinx.coroutines.withContext
import kotlinx.coroutines.NonCancellable
import io.github.naighes.scout4all.core.RemovableVideo
import androidx.compose.runtime.remember
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.Scout4All
import kotlinx.coroutines.launch

/** A deletion to confirm, as loud as it is for good: the warning in red
 * over what goes, the answer red too. */
@Composable
fun DeletionDialog(
    text: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    confirm: String = stringResource(R.string.delete),
    /** another way to delete, with its button over the first */
    also: Pair<String, () -> Unit>? = null,
    /** whether the answer can be given yet */
    enabled: Boolean = true,
    /** what's asked before it, under the warning */
    asked: (@Composable () -> Unit)? = null,
) = AlertDialog(
    onDismissRequest = onDismiss,
    // a field in a dialog of the width of the system never idles in the
    // tests of Robolectric on the oldest Android: the width by hand
    modifier = if (asked == null) Modifier else Modifier.padding(horizontal = 24.dp),
    properties = DialogProperties(usePlatformDefaultWidth = asked == null),
    icon = { Icon(Icons.Filled.Warning, contentDescription = null, tint = MaterialTheme.colorScheme.error) },
    title = { Text(stringResource(R.string.permanent_deletion), color = MaterialTheme.colorScheme.error) },
    text = {
        // scrolled when the keyboard leaves no room for all
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Text(text)
            Spacer(Modifier.height(12.dp))
            Text(
                stringResource(R.string.irreversible),
                color = MaterialTheme.colorScheme.error,
                fontWeight = FontWeight.Bold,
            )
            asked?.let {
                Spacer(Modifier.height(12.dp))
                it()
            }
        }
    },
    confirmButton = {
        val colors = ButtonDefaults.buttonColors(
            containerColor = MaterialTheme.colorScheme.error,
            contentColor = MaterialTheme.colorScheme.onError,
        )
        Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(8.dp)) {
            also?.let { (name, onAlso) -> Button(onClick = onAlso, colors = colors) { Text(name) } }
            Button(onClick = onConfirm, enabled = enabled, colors = colors) { Text(confirm) }
        }
    },
    dismissButton = {
        TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
    },
)

/** What's deleted for good once confirmed, as `DeletionDialog` asks:
 * `onDeleted` after; why not, when the core says so. `asking` shows the
 * question, e.g. from a button. With `videos`, the files that can be deleted
 * with it are asked about too: off every time, a second warning before they
 * go, and deleted only once the removal is done. */
@Composable
fun Deletion(
    text: String,
    asking: Boolean,
    onAsking: (Boolean) -> Unit,
    delete: (Scout4All) -> Unit,
    onDeleted: () -> Unit,
    videos: ((Scout4All) -> List<RemovableVideo>)? = null,
) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    var left by rememberSaveable { mutableStateOf<String?>(null) }
    // none until the files are known: asked before the removal, after it
    // they aren't known any more
    var files by remember { mutableStateOf<List<RemovableVideo>?>(null) }
    var also by rememberSaveable { mutableStateOf(false) }
    var warned by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(asking) {
        files = when {
            !asking -> {
                also = false
                warned = false
                null
            }
            videos == null -> emptyList()
            else -> try {
                deletableVideos(app, app.core(videos))
            } catch (_: MobileException) {
                // not known: removed without touching any file
                emptyList()
            }
        }
    }
    val confirmed = { doomed: List<RemovableVideo> ->
        onAsking(false)
        scope.launch {
            try {
                // once removed, the files go even leaving the screen
                val kept = withContext(NonCancellable) {
                    app.core(delete)
                    deleteVideos(app, doomed)
                }
                when {
                    kept.isEmpty() -> onDeleted()
                    else -> left = kept.joinToString()
                }
            } catch (e: MobileException) {
                error = e.reason
            }
        }
        Unit
    }
    files?.takeIf { asking }?.let { found ->
        when (warned && found.isNotEmpty()) {
            true -> VideoDeletionWarning(found, onConfirm = { confirmed(found) }, onDismiss = { onAsking(false) })
            false -> DeletionDialog(
                text,
                onConfirm = { if (also) warned = true else confirmed(emptyList()) },
                onDismiss = { onAsking(false) },
                asked = if (found.isEmpty()) {
                    null
                } else {
                    { AlsoDelete(deleteTooLabel(found), also) { also = it } }
                },
            )
        }
    }
    left?.let {
        NoticeDialog(Notice.warning(stringResource(R.string.video_not_deleted, it))) {
            left = null
            onDeleted()
        }
    }
    FailureDialog(error) { error = null }
}
