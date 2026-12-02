package io.github.naighes.scout4all

import android.net.Uri
import android.provider.DocumentsContract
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

private const val AUTHORITY = "folders.test"
private const val READABLE = "videos.test"
private const val FOUND = "20261025 175500.mp4"
private const val GONE = "20261025 190000.mp4"

/** The missing videos of the open archive found again in a folder (000,
 * whole archive, step 14). */
@RunWith(RobolectricTestRunner::class)
class RelinkArchiveTest {
    @get:Rule val rule = createComposeRule()

    private val tree = DocumentsContract.buildTreeDocumentUri(AUTHORITY, "root")
    private val found = DocumentsContract.buildDocumentUriUsingTree(tree, "found").toString()
    private var model: ArchiveRelinkModel? = null

    @Before
    fun aFolder() {
        DocumentsOfTest.file = File(app.cacheDir, "there.mp4").apply { writeText("a video") }
        DocumentsOfTest.onOpen = {}
        Robolectric.setupContentProvider(FolderOfTest::class.java, AUTHORITY)
        Robolectric.setupContentProvider(DocumentsOfTest::class.java, READABLE)
    }

    private fun show() {
        rule.setContent {
            Scout4AllTheme {
                LocalArchivesScreen(onBack = {})
                model = viewModel<ArchiveRelinkModel>()
            }
        }
        rule.waitForText(string(R.string.local_archive_in_use))
    }

    private fun touch(id: Int) {
        if (id == R.string.relink_archive) {
            rule.onNode(hasContentDescription(string(R.string.more_actions), substring = true)).performClick()
        }
        rule.onNodeWithText(string(id)).performClick()
    }

    /** the name, then the match it is of */
    private fun stillMissing(name: String) =
        app.getString(R.string.video_relink_left, "@@").substringBefore("@@") + "$name — "

    private fun said(text: String) = rule.waitFor {
        rule.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty()
    }

    private fun aMatch(vararg files: Pair<String, String>): Pair<String, String> {
        val team = saveNationalTeam()
        val match = startFirstSet(team)
        core { c ->
            c.videoReview(team, match, MatchSide.A, null).addFiles(files.map { NewVideoFile(it.first, it.second) }, 7200)
        }
        return team to match
    }

    private fun saved(team: String, match: String): List<String> {
        var paths = emptyList<String>()
        core { c -> paths = c.videoReview(team, match, MatchSide.A, null).files().map { it.path } }
        return paths
    }

    private fun chosen() = rule.runOnUiThread { model!!.lookIn(app, tree) }

    /** The missing ones said with their matches, then what would be found:
     * nothing changes until confirmed, and only then the folder is kept. A
     * document still readable isn't missing. */
    @Test
    fun theVideosFoundOnceConfirmed() {
        val there = "content://$READABLE/1"
        val before = listOf("content://gone.test/0", "content://gone.test/1", there)
        val (team, match) = aMatch(before[0] to FOUND, before[1] to GONE, there to "there.mp4")
        show()

        touch(R.string.relink_archive)
        said("$FOUND — ")
        rule.onNode(hasText("there.mp4", substring = true)).assertDoesNotExist()
        rule.onNodeWithText(string(R.string.relink_choose_folder)).assertExists()

        chosen()
        rule.waitForText(string(R.string.relink_yes))
        said(stillMissing(GONE))
        assertEquals(before, saved(team, match))
        assertEquals(emptyList<Uri>(), app.contentResolver.persistedUriPermissions.map { it.uri })

        touch(R.string.relink_yes)
        said(app.resources.getQuantityString(R.plurals.video_relinked, 1, 1))
        said(stillMissing(GONE))
        assertEquals(listOf(found, before[1], there), saved(team, match))
        assertEquals(listOf(tree), app.contentResolver.persistedUriPermissions.map { it.uri })
    }

    /** Left before confirming: nothing changed. */
    @Test
    fun nothingChangedWhenLeft() {
        val (team, match) = aMatch("content://gone.test/0" to FOUND)
        show()
        touch(R.string.relink_archive)
        rule.waitForText(string(R.string.relink_choose_folder))
        chosen()
        rule.waitForText(string(R.string.relink_yes))

        touch(R.string.cancel)

        rule.onNodeWithText(string(R.string.relink_yes)).assertDoesNotExist()
        assertEquals(listOf("content://gone.test/0"), saved(team, match))
        assertEquals(emptyList<Uri>(), app.contentResolver.persistedUriPermissions.map { it.uri })
    }

    /** Nothing of the folder is theirs: nothing to confirm. */
    @Test
    fun nothingFoundNothingToConfirm() {
        aMatch("content://gone.test/0" to GONE)
        show()
        touch(R.string.relink_archive)
        rule.waitForText(string(R.string.relink_choose_folder))

        chosen()

        said(stillMissing(GONE))
        rule.onNodeWithText(string(R.string.relink_yes)).assertDoesNotExist()
        rule.onNodeWithText(string(R.string.close)).assertExists()
    }

    @Test
    fun nothingMissingIsSaid() {
        show()

        touch(R.string.relink_archive)

        said(string(R.string.relink_nothing))
        touch(R.string.close)
        rule.onNodeWithText(string(R.string.relink_nothing)).assertDoesNotExist()
    }
}
