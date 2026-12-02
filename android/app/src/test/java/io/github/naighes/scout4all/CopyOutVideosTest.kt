package io.github.naighes.scout4all

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.text.format.Formatter
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.lifecycle.viewmodel.compose.viewModel
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.NewVideoFile
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

private const val AUTHORITY = "writable.test"
private const val VIDEO = "gara.mp4"

/** A folder that takes new documents, renames and deletes them: the files of
 * a directory of the test, the id of each its name. */
class WritableFolderTest : ContentProvider() {
    override fun onCreate() = true

    private fun file(uri: Uri) = File(folder, DocumentsContract.getDocumentId(uri))

    override fun query(uri: Uri, projection: Array<String>?, s: String?, a: Array<String>?, o: String?): Cursor {
        val children = uri.lastPathSegment == "children"
        val columns = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val files = if (children) folder.listFiles().orEmpty().toList() else listOf(file(uri))
        return MatrixCursor(columns).apply {
            files.filter { it.exists() }.forEach { f ->
                val row = mapOf<String, Any>(
                    Document.COLUMN_DOCUMENT_ID to f.name,
                    Document.COLUMN_DISPLAY_NAME to f.name,
                    Document.COLUMN_MIME_TYPE to "video/mp4",
                    Document.COLUMN_FLAGS to if (renames) Document.FLAG_SUPPORTS_RENAME else 0,
                    OpenableColumns.SIZE to f.length(),
                )
                addRow(columns.map { row[it] })
            }
        }
    }

    override fun call(method: String, arg: String?, extras: Bundle?): Bundle {
        @Suppress("DEPRECATION")
        val uri = extras?.getParcelable<Uri>("uri")!!
        val name = extras.getString(Document.COLUMN_DISPLAY_NAME).orEmpty()
        fun told(file: String) =
            Bundle().apply { putParcelable("uri", DocumentsContract.buildDocumentUriUsingTree(uri, file)) }
        return when (method) {
            "android:createDocument" -> told(name).also { File(folder, name).createNewFile() }
            "android:renameDocument" -> told(name).also { check(file(uri).renameTo(File(folder, name))) }
            else -> Bundle().also { file(uri).delete() }
        }
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        onOpen()
        return ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.parseMode(mode))
    }

    override fun getType(uri: Uri) = "video/mp4"
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, s: String?, a: Array<String>?) = 0
    override fun update(uri: Uri, v: ContentValues?, s: String?, a: Array<String>?) = 0

    companion object {
        lateinit var folder: File

        /** what a test does as a document is opened */
        var onOpen: () -> Unit = {}

        /** whether the provider lets its documents be renamed */
        var renames = true
    }
}

/** The videos in the open archive copied out into a folder, as to move to
 * another phone (000, whole archive). */
@RunWith(RobolectricTestRunner::class)
class CopyOutVideosTest {
    @get:Rule val rule = createComposeRule()

    private val tree = DocumentsContract.buildTreeDocumentUri(AUTHORITY, "root")
    private var model: CopyOutModel? = null

    @Before
    fun aFolder() {
        WritableFolderTest.folder = File(app.cacheDir, "out").apply {
            deleteRecursively()
            mkdirs()
        }
        WritableFolderTest.onOpen = {}
        WritableFolderTest.renames = true
        Robolectric.setupContentProvider(WritableFolderTest::class.java, AUTHORITY)
    }

    private fun show() {
        rule.setContent {
            Scout4AllTheme {
                LocalArchivesScreen(onBack = {})
                model = viewModel<CopyOutModel>()
            }
        }
        rule.waitForText(string(R.string.local_archive_in_use))
    }

    /** The action is in the menu of the open archive, the only one with it. */
    private fun touch(id: Int) {
        rule.onNode(hasContentDescription(string(R.string.more_actions), substring = true)).performClick()
        rule.onNodeWithText(string(id)).performClick()
    }

    private fun said(text: String) = rule.waitFor {
        rule.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty()
    }

    private fun aVideoInTheArchive(): File {
        val held = File(app.filesDir, "scout4all/.videos/$VIDEO").apply {
            parentFile!!.mkdirs()
            writeText("a video")
        }
        val team = saveNationalTeam()
        val match = startFirstSet(team)
        core { it.videoReview(team, match, MatchSide.A, null).addFiles(listOf(NewVideoFile(held.path, VIDEO)), 7200) }
        inMatch = team to match
        return held
    }

    private var inMatch: Pair<String, String>? = null

    private fun identity(): Pair<ULong?, String?> {
        val (team, match) = inMatch!!
        var found: Pair<ULong?, String?>? = null
        core { c -> found = c.videoReview(team, match, MatchSide.A, null).files().map { it.size to it.sha256 }.single() }
        return found!!
    }

    private fun copied() = WritableFolderTest.folder.list().orEmpty().sorted()

    private fun run() {
        touch(R.string.copy_videos_out)
        rule.waitForText(string(R.string.relink_choose_folder))
        rule.runOnUiThread { model!!.start(app, tree) }
    }

    private fun done() = said(app.resources.getQuantityString(R.plurals.copy_out_done, 1, 1))

    @Test
    fun theVideoCopiedOnceTheFolderChosenAndKeptTheSecondTime() {
        val held = aVideoInTheArchive()
        show()

        run()
        done()

        assertEquals(listOf(VIDEO), copied())
        assertEquals("a video", File(WritableFolderTest.folder, VIDEO).readText())
        assertEquals("a video", held.readText())
        // read to copy it: what the file in the archive is, kept
        assertEquals(7UL to "3dbe53a2de431feaea25139a6ea5eb705629d3fb419181298046d78d55acb055", identity())
        touch(R.string.close)

        run()
        done()
        assertEquals(listOf(VIDEO), copied())
    }

    /** A different file of the name left as it is, and said; what a copy cut
     * short left taken away. */
    @Test
    fun aDifferentFileOfTheNameLeftAndSaid() {
        aVideoInTheArchive()
        File(WritableFolderTest.folder, VIDEO).writeText("another one")
        File(WritableFolderTest.folder, "x.mp4.s4a.part").writeText("cut")
        show()

        run()
        said("$VIDEO → gara (2).mp4")

        assertEquals(listOf("gara (2).mp4", VIDEO), copied())
        assertEquals("another one", File(WritableFolderTest.folder, VIDEO).readText())
    }

    @Test
    fun nothingLeftByACopyCancelled() {
        aVideoInTheArchive()
        WritableFolderTest.onOpen = { model!!.cancel() }
        show()

        run()
        said(string(R.string.collect_cancelled))

        assertEquals(emptyList<String>(), copied())
    }

    /** Without room nothing is copied, and said: a file there already takes
     * none. */
    @Test
    fun notStartedWithoutRoom() {
        aVideoInTheArchive()
        (app as TestApplication).freeInFolder = 3
        show()

        run()
        val size = { bytes: Long -> Formatter.formatShortFileSize(app, bytes) }
        said(app.getString(R.string.video_copy_no_space, size(7), size(3)))

        assertEquals(emptyList<String>(), copied())
        touch(R.string.close)

        File(WritableFolderTest.folder, VIDEO).writeText("a video")
        run()
        done()
    }

    /** A provider that doesn't rename is told before any file: nothing is
     * written, the probe left no trace. */
    @Test
    fun notStartedInAFolderThatDoesNotRename() {
        aVideoInTheArchive()
        WritableFolderTest.renames = false
        show()

        run()
        said(app.getString(R.string.copy_out_no_rename))

        assertEquals(emptyList<String>(), copied())
    }

    @Test
    fun nothingToCopyIsSaid() {
        show()

        touch(R.string.copy_videos_out)

        said(string(R.string.copy_out_nothing))
        rule.onNodeWithText(string(R.string.relink_choose_folder)).assertDoesNotExist()
        touch(R.string.close)
    }
}
