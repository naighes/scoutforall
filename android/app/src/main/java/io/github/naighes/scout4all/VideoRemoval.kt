package io.github.naighes.scout4all

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.MediaStore
import android.text.format.Formatter
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.DialogProperties
import io.github.naighes.scout4all.core.RemovableVideo
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

private const val EXTERNAL = "com.android.externalstorage.documents"
private const val DOWNLOADS = "com.android.providers.downloads.documents"
private const val MEDIA = "com.android.providers.media.documents"

/** Whether the app can delete the document: allowed to write it (itself, or
 * the folder chosen that holds it), and its provider says it can go. */
private fun deletable(context: Context, uri: Uri): Boolean {
    val resolver = context.contentResolver
    val document = uri.toString()
    val written = resolver.persistedUriPermissions.any {
        it.isWritePermission && (document == it.uri.toString() || document.startsWith("${it.uri}/"))
    }
    return written && try {
        resolver.query(uri, arrayOf(Document.COLUMN_FLAGS), null, null, null)?.use { c ->
            c.moveToFirst() && c.getInt(0) and Document.FLAG_SUPPORTS_DELETE != 0
        } ?: false
    } catch (_: RuntimeException) {
        // gone, or no longer readable
        false
    }
}

/** The files told by the core that the app can really delete: the documents
 * it can't are left out, the others given the weight only the app knows. */
internal suspend fun deletableVideos(context: Context, files: List<RemovableVideo>): List<RemovableVideo> =
    withContext(Dispatchers.IO) {
        files.mapNotNull { video ->
            when {
                !video.document -> video
                deletable(context, Uri.parse(video.source)) ->
                    video.copy(size = sizeOf(context, video.source)?.toULong())
                else -> null
            }
        }
    }

/** The files deleted for good, after their removal from the app: the names of
 * the ones that couldn't go. */
internal suspend fun deleteVideos(context: Context, files: List<RemovableVideo>): List<String> =
    withContext(Dispatchers.IO) {
        files.filterNot { video ->
            try {
                when {
                    video.document ->
                        DocumentsContract.deleteDocument(context.contentResolver, Uri.parse(video.source))
                    else -> File(video.source).delete()
                }
            } catch (_: IOException) {
                false
            } catch (_: RuntimeException) {
                // what the provider throws: not allowed, not supported
                false
            }
        }.map { it.name }
    }

/** The permission to write the document or the folder chosen kept, to delete
 * its videos when asked: not all of them give it. */
internal fun keepWritable(context: Context, uri: Uri) {
    runCatching {
        context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
    }
}

/** The path of the document in the folders of the phone, when it can be
 * told: written in its id, or asked to the media library. */
private fun pathOf(context: Context, uri: Uri): String? = runCatching {
    when (uri.authority) {
        EXTERNAL -> DocumentsContract.getDocumentId(uri).substringAfter(':')
        DOWNLOADS -> DocumentsContract.getDocumentId(uri).takeIf { it.startsWith("raw:") }?.removePrefix("raw:")
        MEDIA -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            MediaStore.getMediaUri(context, uri)?.let { media ->
                val columns = arrayOf(MediaStore.MediaColumns.RELATIVE_PATH, MediaStore.MediaColumns.DISPLAY_NAME)
                context.contentResolver.query(media, columns, null, null, null)?.use { c ->
                    if (c.moveToFirst()) c.getString(0) + c.getString(1) else null
                }
            }
        } else {
            null
        }
        else -> null
    }
}.getOrNull()

/** Where the file is, as it can be read: in the archive the path saved, of a
 * document of the phone its path, otherwise the name of the app holding it. */
private fun whereIs(context: Context, video: RemovableVideo): String = when {
    video.inArchive -> video.path
    !video.document -> video.source
    else -> {
        val uri = Uri.parse(video.source)
        pathOf(context, uri)
            ?: uri.authority
                ?.let { context.packageManager.resolveContentProvider(it, 0) }
                ?.loadLabel(context.packageManager)?.toString()
            ?: video.source
    }
}

/** The choice to delete the files with what is removed: off every time. */
@Composable
internal fun AlsoDelete(label: String, also: Boolean, onChange: (Boolean) -> Unit) = Row(
    Modifier.fillMaxWidth().heightIn(min = 48.dp).toggleable(also, role = Role.Checkbox, onValueChange = onChange),
    verticalAlignment = Alignment.CenterVertically,
    horizontalArrangement = Arrangement.spacedBy(8.dp),
) {
    Checkbox(also, onCheckedChange = null)
    Text(label)
}

/** "Also delete the video files (2 files, 1.2 GB)" */
@Composable
internal fun deleteTooLabel(files: List<RemovableVideo>): String = stringResource(
    R.string.video_delete_too,
    pluralStringResource(R.plurals.video_files_count, files.size, files.size),
    Formatter.formatShortFileSize(LocalContext.current, files.sumOf { it.size?.toLong() ?: 0L }),
)

/** The second warning, before the files go: each of them, where it is, the
 * matches left without it, and what may be lost elsewhere. */
@Composable
internal fun VideoDeletionWarning(files: List<RemovableVideo>, onConfirm: () -> Unit, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val error = MaterialTheme.colorScheme.error
    // no Trash on the phone: always for good, so understood first, off every time
    var understood by rememberSaveable { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onDismiss,
        // wide, for the names and the paths of the files
        modifier = Modifier.padding(horizontal = 24.dp),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        icon = { Icon(Icons.Filled.Warning, contentDescription = null, tint = error) },
        title = { Text(stringResource(R.string.video_deletion_title), color = error) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text(stringResource(R.string.video_deletion_text), fontWeight = FontWeight.Bold)
                files.forEach { video ->
                    Column {
                        val size = video.size?.let { " · ${Formatter.formatShortFileSize(context, it.toLong())}" }
                        Text(video.name + size.orEmpty(), fontWeight = FontWeight.Bold)
                        Text(whereIs(context, video), style = MaterialTheme.typography.bodySmall)
                        if (!video.inArchive) {
                            Text(stringResource(R.string.video_outside_archive), color = error)
                        }
                        if (video.leftWithout.isNotEmpty()) {
                            val matches = video.leftWithout
                                .map { "${it.team} – ${it.opponent} (${usedDay(it.day)})" }
                                .joinToString()
                            Text(stringResource(R.string.video_left_without, matches), color = error)
                        }
                    }
                }
                Text(stringResource(R.string.irreversible), color = error, fontWeight = FontWeight.Bold)
                AlsoDelete(stringResource(R.string.video_understood), understood) { understood = it }
            }
        },
        confirmButton = {
            Button(
                onClick = onConfirm,
                enabled = understood,
                colors = ButtonDefaults.buttonColors(
                    containerColor = error,
                    contentColor = MaterialTheme.colorScheme.onError,
                ),
            ) { Text(stringResource(R.string.video_delete_yes)) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}

/** A file the archive holds taken off a match: whether to delete it too, then
 * the second warning on it. */
@Composable
internal fun FileRemovalDialog(file: RemovableVideo, onRemove: (delete: Boolean) -> Unit, onDismiss: () -> Unit) {
    var also by rememberSaveable { mutableStateOf(false) }
    var warned by rememberSaveable { mutableStateOf(false) }
    if (warned) {
        VideoDeletionWarning(listOf(file), onConfirm = { onRemove(true) }, onDismiss = onDismiss)
        return
    }
    val size = Formatter.formatShortFileSize(LocalContext.current, file.size?.toLong() ?: 0L)
    AlertDialog(
        onDismissRequest = onDismiss,
        modifier = Modifier.padding(horizontal = 24.dp),
        properties = DialogProperties(usePlatformDefaultWidth = false),
        title = { Text(stringResource(R.string.video_remove_title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(R.string.video_remove_text, file.name))
                AlsoDelete(stringResource(R.string.video_delete_file_too, size), also) { also = it }
            }
        },
        confirmButton = {
            Button(onClick = { if (also) warned = true else onRemove(false) }) {
                Text(stringResource(if (also) R.string.delete else R.string.video_remove_yes))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}
