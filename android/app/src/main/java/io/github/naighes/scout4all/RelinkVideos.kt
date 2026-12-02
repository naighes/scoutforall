package io.github.naighes.scout4all

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import io.github.naighes.scout4all.core.NewVideoFile
import java.io.IOException

/** The files of the folder chosen (a tree of documents), not the ones of its
 * folders: where each one is and its name. */
internal fun filesOfFolder(context: Context, tree: Uri): List<NewVideoFile> {
    val children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
    val columns = arrayOf(Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE, Document.COLUMN_SIZE)
    val cursor = context.contentResolver.query(children, columns, null, null, null) ?: throw IOException(tree.toString())
    return cursor.use { c ->
        generateSequence { c.takeIf { it.moveToNext() } }
            .filter { it.getString(2) != Document.MIME_TYPE_DIR && it.getString(1) != null }
            .map {
                NewVideoFile(
                    DocumentsContract.buildDocumentUriUsingTree(tree, it.getString(0)).toString(),
                    it.getString(1),
                    it.takeUnless { c -> c.isNull(3) }?.getLong(3)?.toULong(),
                )
            }
            .toList()
    }
}
