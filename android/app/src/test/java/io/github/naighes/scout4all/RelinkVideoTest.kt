package io.github.naighes.scout4all

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performSemanticsAction
import androidx.lifecycle.viewmodel.compose.viewModel
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.NewVideoFile
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

private const val AUTHORITY = "folders.test"
private const val FOUND = "20261025 175500.mp4"
private const val GONE = "20261025 190000.mp4"
private const val FOUND_SIZE = 4096L

/** A folder of documents: a video, and a folder named as the other one. */
class FolderOfTest : ContentProvider() {
    override fun onCreate() = true

    override fun query(uri: Uri, projection: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor {
        val columns = projection!!
        val children = listOf(
            Triple("found", FOUND, "video/mp4"),
            Triple("inside", GONE, Document.MIME_TYPE_DIR),
        )
        return MatrixCursor(columns).apply {
            children.forEach { (id, name, type) ->
                val row = mapOf(
                    Document.COLUMN_DOCUMENT_ID to id,
                    Document.COLUMN_DISPLAY_NAME to name,
                    Document.COLUMN_MIME_TYPE to type,
                    Document.COLUMN_SIZE to FOUND_SIZE.takeIf { id == "found" },
                )
                addRow(columns.map { row[it] })
            }
        }
    }

    override fun getType(uri: Uri) = "video/mp4"
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, s: String?, a: Array<String>?) = 0
    override fun update(uri: Uri, v: ContentValues?, s: String?, a: Array<String>?) = 0
}

/** The missing videos found again in a folder (000, step 15). */
@RunWith(RobolectricTestRunner::class)
class RelinkVideoTest {
    @get:Rule val rule = createComposeRule()

    private val tree = DocumentsContract.buildTreeDocumentUri(AUTHORITY, "root")
    private val found = DocumentsContract.buildDocumentUriUsingTree(tree, "found")

    @Before
    fun aFolder() {
        Robolectric.setupContentProvider(FolderOfTest::class.java, AUTHORITY)
        readable(found)
    }

    private fun readable(uri: Uri) = org.robolectric.shadows.ShadowMediaMetadataRetriever.addMetadata(
        org.robolectric.shadows.util.DataSource.toDataSource(app, uri),
        android.media.MediaMetadataRetriever.METADATA_KEY_DURATION,
        "600000",
    )

    /** The files of a folder come with their size, none when the folder
     * doesn't tell: what tells two videos of one name apart. */
    @Test
    fun theCandidatesCarryTheirSize() {
        val files = filesOfFolder(app, tree)
        assertEquals(listOf(FOUND to FOUND_SIZE.toULong()), files.map { it.name to it.size })
    }

    /** A match with the files `names`, none of them there. */
    private fun aMatch(vararg names: String): Pair<String, String> {
        val team = saveNationalTeam()
        val match = startFirstSet(team)
        val files = names.mapIndexed { i, name -> NewVideoFile("content://gone.test/$i", name) }
        core { c -> c.videoReview(team, match, MatchSide.A, null).addFiles(files, 7200) }
        return team to match
    }

    private fun saved(team: String, match: String): List<String> {
        var paths = emptyList<String>()
        core { c -> paths = c.videoReview(team, match, MatchSide.A, null).files().map { it.path } }
        return paths
    }

    private fun filesTab(team: String, match: String): () -> VideoModel {
        var model: VideoModel? = null
        rule.setContent {
            Scout4AllTheme {
                VideoScreen(VideoRequest.Match(team, match), onBack = {})
                model = viewModel<VideoModel>()
            }
        }
        rule.waitFor { model?.loading == false }
        rule.onNode(hasText(string(R.string.video_files)) and hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
        return { model!! }
    }

    /** Found by name among the files of the folder, not in its folders: the
     * one found linked, the other said; then played. */
    @Test
    fun theMissingFilesFoundInTheFolder() {
        val (team, match) = aMatch(FOUND, GONE)
        val model = filesTab(team, match)
        rule.onNodeWithText(string(R.string.video_relink)).assertExists()
        rule.runOnUiThread { model().relinkIn(tree) }
        rule.waitFor { model().told.isNotEmpty() }
        assertEquals(listOf(Told.Relinked(1, listOf(GONE))), model().told)
        assertEquals(listOf(found.toString(), "content://gone.test/1"), saved(team, match))
        assertEquals(GONE, model().missing)
        rule.waitForText(app.getString(R.string.video_relink_left, GONE), substring = true)
    }

    /** With every file found, nothing is left to look for. */
    @Test
    fun noButtonOnceAllFound() {
        val (team, match) = aMatch(FOUND)
        val model = filesTab(team, match)
        rule.runOnUiThread { model().relinkIn(tree) }
        rule.waitFor { model().told.isNotEmpty() && model().missing == null }
        assertEquals(emptySet<String>(), model().lost)
        rule.onNodeWithText(string(R.string.video_relink)).assertDoesNotExist()
        assertEquals(listOf(tree), app.contentResolver.persistedUriPermissions.map { it.uri })
    }

    /** Nothing found: nothing changes, and the folder isn't kept. */
    @Test
    fun nothingFoundNothingChanged() {
        val (team, match) = aMatch(GONE)
        val model = filesTab(team, match)
        rule.runOnUiThread { model().relinkIn(tree) }
        rule.waitFor { model().told.isNotEmpty() }
        assertEquals(listOf(Told.Relinked(0, listOf(GONE))), model().told)
        assertEquals(listOf("content://gone.test/0"), saved(team, match))
        assertEquals(emptyList<Uri>(), app.contentResolver.persistedUriPermissions.map { it.uri })
    }
}
