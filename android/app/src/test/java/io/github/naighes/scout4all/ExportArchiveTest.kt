package io.github.naighes.scout4all

import android.content.Intent
import androidx.activity.compose.LocalActivityResultRegistryOwner
import androidx.activity.result.ActivityResultRegistry
import androidx.activity.result.ActivityResultRegistryOwner
import androidx.activity.result.contract.ActivityResultContract
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isToggleable
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.core.app.ActivityOptionsCompat
import androidx.core.net.toUri
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.NewVideoFile
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf

@RunWith(RobolectricTestRunner::class)
class ExportArchiveTest {
    @get:Rule val rule = createComposeRule()

    /** The file "chosen" where to save. */
    private val target by lazy { File(app.cacheDir, "saved.zip") }
    private var proposed: String? = null

    private val registry = object : ActivityResultRegistryOwner {
        override val activityResultRegistry = object : ActivityResultRegistry() {
            override fun <I, O> onLaunch(code: Int, contract: ActivityResultContract<I, O>, input: I, options: ActivityOptionsCompat?) {
                proposed = input as String
                dispatchResult(code, android.app.Activity.RESULT_OK, Intent().setData(target.toUri()))
            }
        }
    }

    private fun show() {
        rule.setContent {
            CompositionLocalProvider(LocalActivityResultRegistryOwner provides registry) {
                Scout4AllTheme { LocalArchivesScreen(onBack = {}) }
            }
        }
        rule.waitForText(string(R.string.local_archive_in_use))
        rule.onNode(hasContentDescription(string(R.string.more_actions), substring = true)).performClick()
        touch(string(R.string.export_local_archive))
        rule.waitForText(string(R.string.export_holds))
    }

    private fun touch(text: String) = rule.onNode(hasText(text) and hasClickAction()).performClick()

    @Test
    fun whatGoesAndStaysIsSaidAndTheFileSaved() {
        saveTeam("Volley Anzio")
        show()
        rule.onNodeWithText("${string(R.string.teams)}: 1", substring = true).assertExists()
        rule.onNodeWithText(string(R.string.export_left_out)).assertExists()
        rule.onNodeWithText(string(R.string.export_without_contacts)).assertExists()
        // no video in the archive, nothing to warn about
        rule.onNodeWithText("To take", substring = true).assertDoesNotExist()

        rule.onNode(isToggleable()).performScrollTo().performClick()
        rule.waitFor { core { it.archiveContacts() } }
        rule.onNodeWithText(string(R.string.export_without_contacts)).assertDoesNotExist()

        touch(string(R.string.save_to_file))
        rule.waitFor { target.exists() && target.length() > 0 }
        assertEquals("scout4all-Main archive-2026-11-26.zip", proposed)
        // a whole archive, to be imported
        core { it.checkLocalArchive(target.readBytes()) }
    }

    @Test
    fun theFileIsShared() {
        show()

        touch(string(R.string.share))

        var chooser: Intent? = null
        rule.waitFor({ "not shared" }) {
            chooser = shadowOf(app).nextStartedActivity
            chooser != null
        }
        assertEquals(Intent.ACTION_CHOOSER, chooser?.action)
        rule.onNodeWithText(string(R.string.export_holds)).assertDoesNotExist()
    }

    @Test
    fun theCopiesInTheArchiveAreSaidToStayInTheApp() {
        val copy = File(app.filesDir, "scout4all/.videos/a.mp4")
        copy.parentFile?.mkdirs()
        copy.writeText("a video")
        val team = saveNationalTeam()
        val match = startFirstSet(team)
        core { c ->
            c.videoReview(team, match, MatchSide.A, null).addFiles(listOf(NewVideoFile(copy.path, "a.mp4")), 7200)
        }

        show()

        rule.onNodeWithText(app.resources.getQuantityString(R.plurals.export_videos_inside, 1, 1)).assertExists()
    }
}
