package io.github.naighes.scout4all

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.OpenableColumns
import android.text.format.Formatter
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performScrollTo
import androidx.lifecycle.viewmodel.compose.viewModel
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.NewVideoFile
import java.io.File
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

private const val NAME = "20261025 175500.mp4"
private const val AUTHORITY = "videos.test"

/** The documents of the phone: a video with its name and size, read from a
 * file of the test. */
class DocumentsOfTest : ContentProvider() {
    override fun onCreate() = true

    override fun query(uri: Uri, projection: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor {
        val columns = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        return MatrixCursor(columns).apply {
            addRow(columns.map { if (it == OpenableColumns.SIZE) file.length() else NAME })
        }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        onOpen()
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
    }

    override fun getType(uri: Uri) = "video/mp4"
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, s: String?, a: Array<String>?) = 0
    override fun update(uri: Uri, v: ContentValues?, s: String?, a: Array<String>?) = 0

    companion object {
        lateinit var file: File

        /** what a test does as the video is opened */
        var onOpen: () -> Unit = {}
    }
}

/** The videos copied into the archive (000, step 13). */
@RunWith(RobolectricTestRunner::class)
class VideoCopyTest {
    @get:Rule val rule = createComposeRule()

    private val document = Uri.parse("content://$AUTHORITY/1")

    @Before
    fun aDocument() {
        DocumentsOfTest.file = File(app.cacheDir, "original.mp4").apply { writeText("a video") }
        DocumentsOfTest.onOpen = {}
        Robolectric.setupContentProvider(DocumentsOfTest::class.java, AUTHORITY)
    }

    private fun screen(team: String, match: String): () -> VideoModel {
        var model: VideoModel? = null
        rule.setContent {
            Scout4AllTheme {
                VideoScreen(VideoRequest.Match(team, match), onBack = {})
                model = viewModel<VideoModel>()
            }
        }
        rule.waitFor { model?.loading == false }
        return { model!! }
    }

    private fun aMatch(): Pair<String, String> {
        val team = saveNationalTeam()
        return team to startFirstSet(team)
    }

    private fun saved(team: String, match: String): List<String> {
        var paths = emptyList<String>()
        core { c -> paths = c.videoReview(team, match, MatchSide.A, null).files().map { it.path } }
        return paths
    }

    /** Off at first, then remembered: the files added are copied, the match
     * points to the copy, the original left and said. */
    @Test
    fun theFilesAddedCopiedWhenAsked() {
        val (team, match) = aMatch()
        val model = screen(team, match)
        assertTrue(!model().copyAdded)
        rule.onNodeWithText(string(R.string.video_copy_into_archive)).performClick()
        assertTrue(CopyChoice.chosen(app))
        rule.runOnUiThread { model().addFiles(app, listOf(document)) }
        rule.waitForText(string(R.string.video_copied_originals, NAME))
        assertEquals(listOf(".videos/$NAME"), saved(team, match))
        assertEquals("a video", DocumentsOfTest.file.readText())
        // the copy told what the original is
        var identity: Pair<ULong?, String?>? = null
        core { c -> identity = c.videoReview(team, match, MatchSide.A, null).files().map { it.size to it.sha256 }.single() }
        assertEquals(7UL to "3dbe53a2de431feaea25139a6ea5eb705629d3fb419181298046d78d55acb055", identity)
    }

    /** Without room nothing starts, and nothing is added. */
    @Test
    fun noRoomNoCopy() {
        val (team, match) = aMatch()
        CopyChoice.choose(app, true)
        (app as TestApplication).free = 0
        val model = screen(team, match)
        rule.runOnUiThread { model().addFiles(app, listOf(document)) }
        rule.waitFor { model().told.any { it is Told.NoSpace } }
        assertEquals(emptyList<String>(), saved(team, match))
    }

    /** The room goes between the check and a copy: the refusal of the core is
     * told in the words of the app, with the sizes as the phone writes them,
     * not in the English of the core. */
    @Test
    fun aRefusalForRoomToldInTheWordsOfTheApp() {
        aMatch()
        (app as TestApplication).free = 0
        val size = { bytes: Long -> Formatter.formatShortFileSize(app, bytes) }
        val result = runBlocking { copyIntoArchive(app, Wanted(document.toString(), NAME), { false }, {}) }
        assertEquals(Copied.Failed(string(R.string.video_copy_no_space, size(7), size(0))), result)
    }

    /** A copy stopped leaves nothing behind. */
    @Test
    fun aCopyCancelledLeavesNothing() {
        aMatch()
        val result = runBlocking { copyIntoArchive(app, Wanted(document.toString(), NAME), { true }, {}) }
        assertEquals(Copied.Cancelled, result)
        assertEquals(emptyList<File>(), app.filesDir.walk().filter { it.isFile && NAME in it.name }.toList())
    }

    /** A file linked already is copied from the files: the match points to
     * the copy; told when another match uses it too. */
    @Test
    fun theFilesOfTheMatchCopiedAndTheOtherMatchesSaid() {
        val (team, other) = aMatch()
        core { c -> c.videoReview(team, other, MatchSide.A, null).addFiles(listOf(NewVideoFile(document.toString(), NAME)), 7200) }
        val match = startFirstSet(team, "Siena")
        val model = screen(team, match)
        rule.runOnUiThread { model().addFiles(app, listOf(document)) }
        rule.waitFor { model().told.any { it is Told.UsedBy } }
        rule.runOnUiThread { model().dismissTold() }
        readable()
        // read again: the phone reads it now
        rule.runOnUiThread { model().removeFile(0) }
        rule.waitFor { model().files.isEmpty() }
        rule.runOnUiThread { model().addFiles(app, listOf(document)) }
        rule.waitFor { model().copyable.isNotEmpty() }
        rule.runOnUiThread { model().dismissTold() }
        rule.onNode(hasText(string(R.string.video_files)) and hasClickAction()).performSemanticsAction(SemanticsActions.OnClick)
        rule.onNodeWithText(string(R.string.video_copy_files)).performScrollTo().performClick()
        rule.waitFor { model().told.any { it is Told.Originals } }
        assertEquals(listOf(".videos/$NAME"), saved(team, match))
        assertEquals(listOf(document.toString()), saved(team, other))
    }

    private fun readable() = org.robolectric.shadows.ShadowMediaMetadataRetriever.addMetadata(
        org.robolectric.shadows.util.DataSource.toDataSource(app, document),
        android.media.MediaMetadataRetriever.METADATA_KEY_DURATION,
        "600000",
    )
}
