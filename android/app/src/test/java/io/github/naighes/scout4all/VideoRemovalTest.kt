package io.github.naighes.scout4all

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Intent
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Bundle
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import io.github.naighes.scout4all.core.MatchListing
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.NewVideoFile
import io.github.naighes.scout4all.core.RemovableVideo
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

private const val AUTHORITY = "removal.test"

/** Documents of 7 bytes: `kept` can't be deleted, `gone` isn't there. */
class DeletableDocumentsTest : ContentProvider() {
    override fun onCreate() = true

    override fun query(uri: Uri, projection: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor {
        val columns = projection!!
        val id = uri.lastPathSegment
        val flags = if (id == "kept") 0 else Document.FLAG_SUPPORTS_DELETE
        val row = mapOf<String, Any>(Document.COLUMN_FLAGS to flags, OpenableColumns.SIZE to 7L)
        return MatrixCursor(columns).apply { if (id != "gone") addRow(columns.map { row[it] }) }
    }

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
        @Suppress("DEPRECATION")
        deleted += extras?.getParcelable<Uri>("uri").toString()
        return Bundle()
    }

    override fun getType(uri: Uri) = "video/mp4"
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, s: String?, a: Array<String>?) = 0
    override fun update(uri: Uri, v: ContentValues?, s: String?, a: Array<String>?) = 0

    companion object {
        val deleted = mutableListOf<String>()
    }
}

/** The files of the videos deleted removing a match, a team or a file, only
 * when asked twice (000, step 16). */
@RunWith(RobolectricTestRunner::class)
class VideoRemovalTest {
    @get:Rule val rule = createComposeRule()

    private var removed = 0

    private fun document(id: String) = "content://$AUTHORITY/document/$id"

    private fun inArchive(name: String) =
        File(app.filesDir, "scout4all/.videos/$name").apply {
            parentFile!!.mkdirs()
            writeText("a video")
        }

    private fun aMatch(vararg paths: String): Pair<String, String> {
        val team = saveNationalTeam()
        val match = startFirstSet(team)
        val files = paths.map { NewVideoFile(it, it.substringAfterLast('/')) }
        core { c -> c.videoReview(team, match, MatchSide.A, null).addFiles(files, 7200) }
        return team to match
    }

    private fun touch(id: Int) = rule.onNodeWithText(string(id)).performClick()

    private fun askMatchDeletion(team: String, match: String) {
        rule.setContent {
            Scout4AllTheme {
                MatchScreen(
                    team, match, onBack = {}, onEdit = {}, onStartSet = {}, onResumeSet = {}, onSet = {}, onStats = {},
                    onDeleted = { removed++ },
                )
            }
        }
        rule.waitForText(string(R.string.resume_set_n, 1))
        rule.onNodeWithContentDescription(string(R.string.more_actions)).performClick()
        touch(R.string.delete_match)
        rule.waitForText(string(R.string.permanent_deletion))
    }

    private fun choose() = rule.onNodeWithText(app.getString(R.string.video_delete_too, "", "").substringBefore(" ("), substring = true)
        .performClick()

    /** Off every time: the match goes, its videos stay. */
    @Test
    fun theVideosStayUnlessChosen() {
        val file = inArchive("a.mp4")
        val (team, match) = aMatch(file.path)
        askMatchDeletion(team, match)
        touch(R.string.delete)
        rule.waitFor { removed == 1 }
        assertTrue(file.exists())
        assertEquals(emptyList<MatchListing>(), core { it.matches(team) })
    }

    /** Chosen, a second warning: cancelled, nothing goes. */
    @Test
    fun theVideosGoOnlyAfterTheSecondWarning() {
        val file = inArchive("a.mp4")
        val (team, match) = aMatch(file.path)
        askMatchDeletion(team, match)
        choose()
        touch(R.string.delete)
        rule.waitForText(string(R.string.video_deletion_title))
        touch(R.string.cancel)
        assertTrue(file.exists())
        assertEquals(1, core { it.matches(team) }.size)
        rule.onNodeWithContentDescription(string(R.string.more_actions)).performClick()
        touch(R.string.delete_match)
        rule.waitForText(string(R.string.permanent_deletion))
        choose()
        touch(R.string.delete)
        rule.waitForText(string(R.string.video_deletion_title))
        touch(R.string.video_understood)
        touch(R.string.video_delete_yes)
        rule.waitFor { removed == 1 }
        assertFalse(file.exists())
    }

    /** Nothing goes before the loss for good is understood. */
    @Test
    fun theVideosGoOnlyOnceUnderstood() {
        val file = inArchive("a.mp4")
        val (team, match) = aMatch(file.path)
        askMatchDeletion(team, match)
        choose()
        touch(R.string.delete)
        rule.waitForText(string(R.string.video_deletion_title))
        rule.onNodeWithText(string(R.string.video_delete_yes)).assertIsNotEnabled()
        touch(R.string.video_understood)
        rule.onNodeWithText(string(R.string.video_delete_yes)).assertIsEnabled()
        touch(R.string.video_delete_yes)
        rule.waitFor { removed == 1 }
        assertFalse(file.exists())
    }

    /** A document only when the app may write it and its provider deletes
     * it; then deleted by the provider. */
    @Test
    fun onlyTheDocumentsThatCanGo() {
        Robolectric.setupContentProvider(DeletableDocumentsTest::class.java, AUTHORITY)
        DeletableDocumentsTest.deleted.clear()
        val both = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        listOf("free", "kept", "gone").forEach {
            app.contentResolver.takePersistableUriPermission(Uri.parse(document(it)), both)
        }
        app.contentResolver.takePersistableUriPermission(Uri.parse(document("read")), Intent.FLAG_GRANT_READ_URI_PERMISSION)
        val told = listOf("free", "kept", "gone", "read").map {
            RemovableVideo(document(it), document(it), "$it.mp4", true, false, null, emptyList())
        }
        val found = runBlocking { deletableVideos(app, told) }
        assertEquals(listOf("free.mp4" to 7uL), found.map { it.name to it.size })
        assertEquals(emptyList<String>(), runBlocking { deleteVideos(app, found) })
        assertEquals(listOf(document("free")), DeletableDocumentsTest.deleted)
    }

    private fun fileTakenOff(): Triple<File, String, String> {
        val file = inArchive("a.mp4")
        val (team, match) = aMatch(file.path)
        var model: VideoModel? = null
        rule.setContent {
            Scout4AllTheme {
                VideoScreen(VideoRequest.Match(team, match), onBack = {})
                model = androidx.lifecycle.viewmodel.compose.viewModel<VideoModel>()
            }
        }
        rule.waitFor { model?.loading == false }
        rule.runOnUiThread { model!!.removeFile(0) }
        rule.waitForText(string(R.string.video_remove_title))
        return Triple(file, team, match)
    }

    private fun files(team: String, match: String): Int {
        var count = 0
        core { c -> count = c.videoReview(team, match, MatchSide.A, null).files().size }
        return count
    }

    @Test
    fun aFileTakenOffStaysUnlessChosen() {
        val (file, team, match) = fileTakenOff()
        touch(R.string.video_remove_yes)
        rule.waitFor { files(team, match) == 0 }
        assertTrue(file.exists())
    }

    @Test
    fun aFileTakenOffDeletedAfterTheWarning() {
        val (file, team, match) = fileTakenOff()
        rule.onNodeWithText(app.getString(R.string.video_delete_file_too, "").substringBefore(" ("), substring = true).performClick()
        touch(R.string.delete)
        rule.waitForText(string(R.string.video_deletion_title))
        assertEquals(1, files(team, match))
        touch(R.string.video_understood)
        touch(R.string.video_delete_yes)
        rule.waitFor { !file.exists() }
        assertEquals(0, files(team, match))
    }
}
