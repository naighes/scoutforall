package io.github.naighes.scout4all

import android.content.Intent
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextReplacement
import androidx.core.app.ActivityOptionsCompat
import androidx.core.net.toUri
import java.io.File
import io.github.naighes.scout4all.core.CheckedArchive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class ImportArchiveTest {
    @get:Rule val rule = createComposeRule()

    /** The file "chosen" to import. */
    private val source by lazy { File(app.cacheDir, "whole.zip") }

    private val registry = object : ActivityResultRegistryOwner {
        override val activityResultRegistry = object : ActivityResultRegistry() {
            override fun <I, O> onLaunch(code: Int, contract: ActivityResultContract<I, O>, input: I, options: ActivityOptionsCompat?) {
                dispatchResult(code, android.app.Activity.RESULT_OK, Intent().setData(source.toUri()))
            }
        }
    }

    /** `content`, with `bytes` as the file chosen by what it opens. */
    private fun show(bytes: ByteArray, content: @Composable () -> Unit) {
        source.writeBytes(bytes)
        rule.setContent {
            CompositionLocalProvider(LocalActivityResultRegistryOwner provides registry) {
                Scout4AllTheme { content() }
            }
        }
    }

    /** The screen, with `bytes` as the file chosen to import. */
    private fun choose(bytes: ByteArray) {
        show(bytes) { LocalArchivesScreen(onBack = {}) }
        rule.onNodeWithContentDescription(string(R.string.import_local_archive)).performClick()
    }

    private fun whole() = core { it.exportLocalArchive() }.bytes

    private fun names() = core { core -> core.localArchives().map { it.name } }

    private fun touch(text: String) = rule.onNode(hasText(text) and hasClickAction()).performClick()

    private fun write(text: String) = rule.onNode(hasSetTextAction()).performTextReplacement(text)

    /** Past the terms, to the name. */
    private fun accept() {
        rule.waitForText(core { it.terms() }.paragraphs.first())
        touch(string(R.string.accept_terms))
        rule.waitFor { rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isNotEmpty() }
    }

    @Test
    fun theTermsThenANameAndTheNewArchiveNotOpened() {
        saveTeam("Volley Anzio")
        val main = names().single()
        choose(whole())
        rule.waitForText(core { it.terms() }.paragraphs.first())
        // the choice of the statistics stays as it is
        rule.onNodeWithText(string(R.string.send_statistics)).assertDoesNotExist()
        accept()
        // nothing proposed
        rule.onNode(hasSetTextAction() and hasText(main, substring = true)).assertDoesNotExist()

        write(main)
        touch(string(R.string.import_archive))
        // the tests run in English
        rule.waitForText("Another archive has this name")
        assertEquals(listOf(main), names())

        write("Season")
        rule.onNodeWithText("Another archive has this name").assertDoesNotExist()
        rule.onNode(hasSetTextAction()).performImeAction()
        rule.waitForText("Season")
        rule.onNode(hasSetTextAction()).assertDoesNotExist()
        assertEquals(listOf(main, "Season"), names())
        assertEquals(0, (app as TestApplication).startedAgain)
    }

    @Test
    fun theImportLeftAtTheTermsOrAtTheNameLeavesNothing() {
        val main = names().single()
        choose(whole())
        rule.waitForText(core { it.terms() }.paragraphs.first())
        touch(string(R.string.cancel))
        rule.waitForText(main)

        rule.onNodeWithContentDescription(string(R.string.import_local_archive)).performClick()
        accept()
        write("Season")
        touch(string(R.string.cancel))
        rule.waitForText(main)
        assertEquals(listOf(main), names())
    }

    @Test
    fun aFileThatCannotBeImportedIsToldAtOnce() {
        choose("not a zip".toByteArray())

        rule.waitForText("The file is not a Scout4All archive, or it is damaged", substring = true)
        rule.onNodeWithText(string(R.string.accept_terms)).assertDoesNotExist()
    }

    @Test
    fun theFileOfATeamSentWhereTeamsAreImported() {
        val team = saveNationalTeam()
        choose(core { it.exportTeam(team) }.bytes)

        rule.waitForText("This is not the file of a whole archive", substring = true)
        rule.onNodeWithText(string(R.string.accept_terms)).assertDoesNotExist()
    }

    @Test
    fun aWholeArchiveSentToThePageOfTheArchives() {
        val teams = string(R.string.import_team)
        show(whole()) { ImportButton(teams, teamId = null, onTeam = {}, onMatch = { _, _ -> }) }
        rule.onNodeWithContentDescription(teams).performClick()

        rule.waitForText("This file holds a whole archive: import it from the “Archives” page")
        rule.onNodeWithText(string(R.string.import_team_title)).assertDoesNotExist()
    }

    /** Whether the handle of a checked archive was let go: then it holds no
     * memory, and the core refuses to use it. */
    private fun closed(checked: CheckedArchive): Boolean = try {
        checked.`import`("Not imported")
        false
    } catch (_: IllegalStateException) {
        true
    }

    /** The model, the file checked and the terms on screen: their handle. */
    private fun checked(model: ImportArchiveModel): CheckedArchive {
        source.writeBytes(whole())
        model.check(app, source.toUri())
        rule.waitFor { model.state is ImportWhole.Terms }
        return (model.state as ImportWhole.Terms).checked
    }

    /** The database of the archive checked, as large as the archive, is let
     * go as soon as it isn't needed: the import left, or done. A name
     * refused keeps it, to write another. */
    @Test
    fun theArchiveCheckedIsLetGoWhenNotNeeded() {
        rule.setContent {}
        val left = ImportArchiveModel()
        val dropped = checked(left)
        left.cancel()
        assertTrue(closed(dropped))

        val done = ImportArchiveModel()
        val kept = checked(done)
        done.accept()
        done.write(names().single())
        done.start(app)
        rule.waitFor { (done.state as? ImportWhole.Naming)?.refused != null }
        done.write("Season")
        done.start(app)
        rule.waitFor { done.state == null }
        assertTrue(done.imported != null)
        assertTrue(closed(kept))
    }
}
