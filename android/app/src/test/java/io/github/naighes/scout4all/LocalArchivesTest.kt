package io.github.naighes.scout4all

import android.text.format.Formatter
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextReplacement
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class LocalArchivesTest {
    @get:Rule val rule = createComposeRule()

    private fun show() = rule.setContent { Scout4AllTheme { LocalArchivesScreen(onBack = {}) } }

    private fun names() = core { core -> core.localArchives().map { it.name } }

    private fun idOf(name: String) = core { core -> core.localArchives().first { it.name == name }.id!! }

    private fun main() = names().first()

    private fun touch(text: String) = rule.onNode(hasText(text) and hasClickAction()).performClick()

    private fun new() = rule.onNodeWithContentDescription(string(R.string.new_local_archive)).performClick()

    private fun write(text: String) = rule.onNode(hasSetTextAction()).performTextReplacement(text)

    /** The entry of the menu of the archive `name`, which is opened. */
    private fun entry(action: Int, name: String): SemanticsNodeInteraction {
        rule.onNodeWithContentDescription("${string(R.string.more_actions)}: $name").performClick()
        return rule.onNodeWithText(string(action))
    }

    /** What the config of the app remembers. */
    private fun remembered() = File(app.filesDir, "scout4all/config.json").takeIf { it.exists() }?.readText().orEmpty()

    @Test
    fun anArchiveCreatedAndRenamed() {
        show()
        rule.waitForText(string(R.string.local_archive_in_use))
        // the default one keeps its name and stays

        new()
        write("Beach")
        touch(string(R.string.save))
        rule.waitForText("Beach")
        assertEquals(listOf(main(), "Beach"), names())
        // not opened by itself
        assertEquals(0, (app as TestApplication).startedAgain)

        entry(R.string.rename_local_archive, "Beach").performClick()
        write("Under 16")
        rule.onNode(hasSetTextAction()).performImeAction()
        rule.waitForText("Under 16")
        assertEquals(listOf(main(), "Under 16"), names())
    }

    /** Each archive has its own menu: the open one its videos and its
     * export, no renaming nor deletion for the default one; the others
     * their name and deletion, and nothing of the videos. */
    @Test
    fun theMenuOfEachArchiveHasItsOwnActions() {
        core { it.createLocalArchive("Beach") }
        show()
        rule.waitForText("Beach")
        val actions = listOf(
            R.string.export_local_archive, R.string.collect_videos, R.string.copy_videos_out, R.string.relink_archive,
        )

        entry(R.string.export_local_archive, main()).assertExists()
        actions.forEach { rule.onNodeWithText(string(it)).assertExists() }
        rule.onNodeWithText(string(R.string.rename_local_archive)).assertDoesNotExist()
        rule.onNodeWithText(string(R.string.delete_local_archive)).assertDoesNotExist()
    }

    @Test
    fun theMenuOfAnotherArchiveHasNoVideos() {
        core { it.createLocalArchive("Beach") }
        show()
        rule.waitForText("Beach")

        entry(R.string.rename_local_archive, "Beach").assertExists()
        rule.onNodeWithText(string(R.string.delete_local_archive)).assertExists()
        listOf(R.string.export_local_archive, R.string.collect_videos, R.string.copy_videos_out, R.string.relink_archive)
            .forEach { rule.onNodeWithText(string(it)).assertDoesNotExist() }
    }

    @Test
    fun aNameRefusedIsToldUnderIt() {
        core { it.createLocalArchive("Beach") }
        show()
        rule.waitForText("Beach")

        new()
        write(" beach ")
        touch(string(R.string.save))
        // the dialog stays, with why
        // the tests run in English
        rule.waitForText("Another archive has this name")
        rule.onNode(hasSetTextAction()).assertExists()
        assertEquals(listOf(main(), "Beach"), names())
    }

    @Test
    fun anArchiveOpenedStartsTheAppAgain() {
        core { it.createLocalArchive("Beach") }
        val id = idOf("Beach")
        show()
        rule.waitForText("Beach")

        touch("Beach")

        rule.waitFor { (app as TestApplication).startedAgain == 1 }
        assertTrue(remembered(), remembered().contains(id))
    }

    @Test
    fun theOpenOneTouchedIsOnlyRemembered() {
        core { it.createLocalArchive("Beach") }
        core { it.chooseArchive(idOf("Beach")) }
        val name = main()
        show()
        rule.waitForText(name)

        touch(name)

        rule.waitFor { !remembered().contains("last_archive") }
        assertEquals(0, (app as TestApplication).startedAgain)
    }

    @Test
    fun anArchiveDeletedOnlyWithItsNameWritten() {
        core { it.createLocalArchive("Beach") }
        val folder = File(app.filesDir, "scout4all/.archives/${idOf("Beach")}")
        show()
        rule.waitForText("Beach")
        val confirm = hasText(string(R.string.delete_local_archive)) and hasClickAction()

        entry(R.string.delete_local_archive, "Beach").performClick()
        // asked once its videos are counted
        rule.waitForText(string(R.string.delete_local_archive_name, "Beach"))
        listOf("", "Beac").forEach { written ->
            write(written)
            rule.onNode(confirm).assertIsNotEnabled()
            rule.onNode(hasSetTextAction()).performImeAction()
        }
        assertTrue(folder.exists())

        write(" beach ")
        rule.onNode(confirm).assertIsEnabled().performClick()
        rule.waitFor { names().size == 1 }
        assertFalse(folder.exists())
        rule.onNodeWithText("Beach").assertDoesNotExist()
    }

    @Test
    fun theDeletionTellsHowManyVideosGoAndWhatTheyWeigh() {
        core { it.createLocalArchive("Beach") }
        core { it.createLocalArchive("Indoor") }
        val videos = File(app.filesDir, "scout4all/.archives/${idOf("Beach")}/.videos")
        videos.mkdirs()
        File(videos, "a.mp4").writeBytes(ByteArray(1500))
        File(videos, "b.mp4").writeBytes(ByteArray(500))
        show()
        rule.waitForText("Beach")

        entry(R.string.delete_local_archive, "Beach").performClick()
        val size = Formatter.formatShortFileSize(app, 2000)
        val gone = app.resources.getQuantityString(R.plurals.delete_local_archive_videos, 2, 2, size)
        rule.waitForText(gone, substring = true)
        touch(string(R.string.cancel))

        entry(R.string.delete_local_archive, "Indoor").performClick()
        rule.waitForText(string(R.string.delete_local_archive_no_videos), substring = true)
    }

    @Test
    fun theSettingsLeadToTheArchives() {
        var asked = 0
        rule.setContent {
            Scout4AllTheme { SettingsScreen(onBack = {}, onTerms = {}, onAbout = {}, onArchives = { asked++ }) }
        }
        rule.waitForText(main())

        touch(string(R.string.local_archives))

        assertEquals(1, asked)
    }
}
