package io.github.naighes.scout4all

import android.net.Uri
import androidx.compose.ui.test.hasContentDescription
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

private const val NAME = "20261025 175500.mp4"
private const val AUTHORITY = "videos.test"

/** The videos of the open archive collected into it (000, step 14). */
@RunWith(RobolectricTestRunner::class)
class CollectVideosTest {
    @get:Rule val rule = createComposeRule()

    private val document = Uri.parse("content://$AUTHORITY/1").toString()

    @Before
    fun aDocument() {
        DocumentsOfTest.file = File(app.cacheDir, "original.mp4").apply { writeText("a video") }
        DocumentsOfTest.onOpen = {}
        Robolectric.setupContentProvider(DocumentsOfTest::class.java, AUTHORITY)
    }

    private fun show() {
        rule.setContent { Scout4AllTheme { LocalArchivesScreen(onBack = {}) } }
        rule.waitForText(string(R.string.local_archive_in_use))
    }

    /** The action is in the menu of the open archive, the only one with it. */
    private fun touch(id: Int) {
        rule.onNode(hasContentDescription(string(R.string.more_actions), substring = true)).performClick()
        rule.onNodeWithText(string(id)).performClick()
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

    private fun identities(team: String, match: String): List<Pair<ULong?, String?>> {
        var found = emptyList<Pair<ULong?, String?>>()
        core { c -> found = c.videoReview(team, match, MatchSide.A, null).files().map { it.size to it.sha256 } }
        return found
    }

    private fun said(text: String) = rule.waitFor {
        rule.onAllNodes(androidx.compose.ui.test.hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty()
    }

    /** Said first, then copied: the match points to the copy; the original
     * left and said, the one not found left as it is. */
    @Test
    fun theVideosCollectedOnceConfirmed() {
        val gone = File(app.cacheDir, "gone.mp4").path
        val (team, match) = aMatch(document to NAME, gone to "gone.mp4")
        show()

        touch(R.string.collect_videos)
        said("gone.mp4 — ")
        said(app.resources.getQuantityString(R.plurals.video_files_count, 1, 1))
        // nothing before confirming
        assertEquals(listOf(document, gone), saved(team, match))

        touch(R.string.collect_yes)
        said(string(R.string.video_copied_originals, NAME))
        said("gone.mp4 — ")
        assertEquals(listOf(".videos/$NAME", gone), saved(team, match))
        assertEquals("a video", DocumentsOfTest.file.readText())
        // the copy told what the original is; the one not found, nothing
        assertEquals(listOf<Pair<ULong?, String?>>(7UL to "3dbe53a2de431feaea25139a6ea5eb705629d3fb419181298046d78d55acb055", null to null), identities(team, match))
    }

    /** Without room nothing can start. */
    @Test
    fun noRoomNothingToConfirm() {
        val (team, match) = aMatch(document to NAME)
        (app as TestApplication).free = 0
        show()

        touch(R.string.collect_videos)
        rule.waitForText(string(R.string.close))
        rule.onNodeWithText(string(R.string.collect_yes)).assertDoesNotExist()
        assertEquals(listOf(document), saved(team, match))
    }

    /** Stopped while copying: the match keeps its file, and it is said. */
    @Test
    fun aCollectingStopped() {
        val (team, match) = aMatch(document to NAME)
        var model: CollectModel? = null
        rule.setContent {
            Scout4AllTheme {
                LocalArchivesScreen(onBack = {})
                model = viewModel<CollectModel>()
            }
        }
        rule.waitForText(string(R.string.local_archive_in_use))
        DocumentsOfTest.onOpen = { model!!.cancel() }

        touch(R.string.collect_videos)
        rule.waitForText(string(R.string.collect_yes))
        touch(R.string.collect_yes)

        said(string(R.string.collect_cancelled))
        assertEquals(listOf(document), saved(team, match))
    }

    @Test
    fun nothingToCollectIsSaid() {
        show()

        touch(R.string.collect_videos)

        said(string(R.string.collect_nothing))
        touch(R.string.close)
        rule.onNodeWithText(string(R.string.collect_nothing)).assertDoesNotExist()
    }
}
