package io.github.naighes.scout4all

import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.SystemClock
import android.view.InputDevice
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToIndexAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.Lifecycle
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import io.github.naighes.scout4all.core.TeamListing
import kotlinx.coroutines.runBlocking
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** The captures of the phone for the site, beyond the ones of the Play
 * listing (`scripts/generate_phone_screenshots.py --site`): each test on the
 * data the script pushed for it, the screens reached by what they read.
 *
 * - [training]: the example matches with their training plan, the month of
 *   the calendar.
 * - [scouting]: the example match in progress, a rally scouted while the
 *   screen is recorded (`/data/local/tmp/site-scouting.mp4`), each touch
 *   shown by a disc the test draws over the app (not every phone draws the
 *   finger in a recording, MIUI never).
 * - [video]: the match with its video (argument `opponent`), playing.
 *
 * Each one saved as `files/site-shots/<name>.png` without the bars of the
 * system, at most twice as tall as wide; the bars in `bars.txt` (top and
 * bottom, in pixels), to cut them out of the recording. */
@RunWith(AndroidJUnit4::class)
class SiteShots {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val out = File(instrumentation.targetContext.filesDir, "site-shots")

    @Test
    fun training() = taking {
        openTeam()
        touch(hasContentDescription(text(R.string.tr_programming)) and hasClickAction())
        touch(hasText(text(R.string.tr_calendar_month)) and hasClickAction())
        shot("site_training")
    }

    @Test
    fun video() = taking {
        val opponent = checkNotNull(InstrumentationRegistry.getArguments().getString("opponent")) {
            "no opponent given"
        }
        openTeam()
        touch(hasText(text(R.string.matches)) and hasClickAction())
        touch(hasText(opponent, substring = true) and hasClickAction())
        touch(hasText(text(R.string.video)) and hasClickAction())
        // the video read and placed on the first event, then a few seconds
        // of the rally: the score over the video, the event lit in the list
        val play = hasContentDescription(text(R.string.video_play)) and hasClickAction()
        touch(play)
        Thread.sleep(VIDEO_PLAYED)
        touch(hasContentDescription(text(R.string.video_pause)) and hasClickAction())
        shot("site_video")
    }

    @Test
    fun scouting() = taking {
        val resume = hasText(text(R.string.resume)) and hasClickAction()
        scrollHome(resume)
        touch(resume)
        waitFor(hasText(text(R.string.stats_swipe)) and hasClickAction())
        saveBars()
        Thread.sleep(SETTLE)
        record {
            Thread.sleep(LEAD)
            // our reception, perfect; the attack of the opposite on a super,
            // where it went, the block, a kill
            tap(hasText("16") and hasClickAction())
            tap(hasText("#") and hasClickAction())
            tap(hasText("18") and hasClickAction())
            tap(zone("5C"))
            tap(hasText("S") and hasClickAction())
            tap(hasText("2") and hasClickAction())
            tap(hasText("#") and hasClickAction(), after = KILL)
        }
    }

    /** `take` with the folder of the captures ready, the screen saved if it
     * fails, to see why. */
    private fun taking(take: () -> Unit) {
        out.mkdirs()
        try {
            take()
        } catch (e: Throwable) {
            capture("failed")
            throw e
        }
    }

    private fun text(id: Int, vararg args: Any): String = rule.activity.getString(id, *args)

    /** The only team of the data (the others of the copy are deleted): its
     * row, not the sessions of the calendar that name it with their time. */
    private fun openTeam() {
        val app = instrumentation.targetContext.applicationContext as Scout4AllApplication
        val teams = runBlocking { app.core { it.teams() } }.filterIsInstance<TeamListing.Team>()
        check(teams.size == 1) { "${teams.size} teams in the data, one expected" }
        val team = hasText(teams[0].name) and hasClickAction() and !hasText(":", substring = true)
        scrollHome(team)
        touch(team)
    }

    /** A cell of the court, by its label (the zone and the cell, "5C"). */
    private fun zone(label: String) = SemanticsMatcher("cell $label") { node ->
        node.config.getOrElse(SemanticsProperties.ContentDescription) { emptyList() }
            .any { it.endsWith(" $label") }
    } and hasClickAction()

    private fun waitFor(matcher: SemanticsMatcher) {
        rule.waitUntil(TIMEOUT) { rule.onAllNodes(matcher).fetchSemanticsNodes().size == 1 }
    }

    /** The only node of `matcher`, clicked by its action, not by a touch on
     * the screen: what is drawn over it (the + of the home, on a button
     * scrolled to the bottom) can't take the click. */
    private fun touch(matcher: SemanticsMatcher) {
        val touchable = matcher and isEnabled()
        waitFor(touchable)
        rule.onNode(touchable).performSemanticsAction(SemanticsActions.OnClick)
        rule.waitForIdle()
    }

    /** A touch at the pace of a person, for the recording: a real one on the
     * screen at the middle of the node, with a disc over it for a moment. */
    private fun tap(matcher: SemanticsMatcher, after: Long = PACE) {
        val touchable = matcher and isEnabled()
        waitFor(touchable)
        val node = rule.onNode(touchable).fetchSemanticsNode()
        val x = node.positionOnScreen.x + node.size.width / 2
        val y = node.positionOnScreen.y + node.size.height / 2
        showTouch(x, y)
        touchScreen(x, y)
        rule.waitForIdle()
        Thread.sleep(after)
    }

    /** Down and up at (`x`, `y`) on the screen, through the input of the
     * system as a finger would. */
    private fun touchScreen(x: Float, y: Float) {
        val down = SystemClock.uptimeMillis()
        listOf(MotionEvent.ACTION_DOWN to down, MotionEvent.ACTION_UP to down + PRESS).forEach { (action, at) ->
            val event = MotionEvent.obtain(down, at, action, x, y, 0)
            event.source = InputDevice.SOURCE_TOUCHSCREEN
            if (action == MotionEvent.ACTION_UP) Thread.sleep(PRESS)
            check(instrumentation.uiAutomation.injectInputEvent(event, true)) { "touch at $x, $y not delivered" }
            event.recycle()
        }
    }

    /** A disc where the finger touches, over the app for a moment: it lets
     * every touch through. */
    private fun showTouch(x: Float, y: Float) {
        rule.runOnUiThread {
            val root = rule.activity.window.decorView as ViewGroup
            val origin = IntArray(2).also { root.getLocationOnScreen(it) }
            val disc = View(rule.activity).apply {
                background = GradientDrawable().apply {
                    shape = GradientDrawable.OVAL
                    setColor(Color.argb(97, 255, 255, 255))
                    setStroke(DISC_EDGE, Color.argb(204, 255, 255, 255))
                }
                isClickable = false
                isFocusable = false
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
                translationX = x - origin[0] - DISC / 2f
                translationY = y - origin[1] - DISC / 2f
            }
            root.addView(disc, FrameLayout.LayoutParams(DISC, DISC))
            disc.postDelayed({ root.removeView(disc) }, DISC_SHOWN)
        }
    }

    private fun scrollHome(matcher: SemanticsMatcher) {
        val list = hasScrollToIndexAction()
        waitFor(list)
        rule.onNode(list).performScrollToNode(matcher)
        rule.waitForIdle()
    }

    /** The screen recorded while `steps` run: stopped before the test ends,
     * so it never records the launcher after the app. */
    private fun record(steps: () -> Unit) {
        val automation = instrumentation.uiAutomation
        automation.executeShellCommand("rm -f $RECORDING").close()
        val recorder = automation.executeShellCommand("screenrecord --bit-rate 12000000 $RECORDING")
        val stopTicking = tick()
        try {
            steps()
        } finally {
            automation.executeShellCommand("pkill -INT screenrecord").close()
            // the file closed by the recorder
            Thread.sleep(FINISH)
            stopTicking()
            recorder.close()
        }
    }

    /** A pixel in a corner, all but transparent, changed at every frame: the
     * recorder makes a frame only when the screen changes, and drops the
     * last one it got when stopped, which would be the answer to the last
     * touch. With a frame always coming, it drops one alike. */
    private fun tick(): () -> Unit {
        var pixel: View? = null
        var on = false
        lateinit var next: Runnable
        rule.runOnUiThread {
            val root = rule.activity.window.decorView as ViewGroup
            val view = View(rule.activity).apply {
                isClickable = false
                importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
            }
            root.addView(view, FrameLayout.LayoutParams(1, 1))
            next = Runnable {
                on = !on
                view.setBackgroundColor(Color.argb(if (on) 2 else 1, 0, 0, 0))
                view.postDelayed(next, FRAME)
            }
            view.post(next)
            pixel = view
        }
        return {
            rule.runOnUiThread {
                pixel?.let { view ->
                    view.removeCallbacks(next)
                    (view.parent as? ViewGroup)?.removeView(view)
                }
            }
        }
    }

    /** The bars of the system, to cut them out of the recording. */
    private fun saveBars() {
        var bars = WindowInsetsCompat.CONSUMED.getInsets(WindowInsetsCompat.Type.systemBars())
        rule.runOnUiThread {
            ViewCompat.getRootWindowInsets(rule.activity.window.decorView)
                ?.let { bars = it.getInsets(WindowInsetsCompat.Type.systemBars()) }
        }
        File(out, "bars.txt").writeText("${bars.top} ${bars.bottom}\n")
    }

    private fun shot(name: String) {
        rule.waitForIdle()
        Thread.sleep(SETTLE)
        rule.waitForIdle()
        check(capture(name)) { "$name: the app is not on the screen" }
    }

    /** As in [PlayScreenshots]: the app in front, without the bars, at most
     * twice as tall as wide. */
    private fun capture(name: String): Boolean {
        var resumed = false
        rule.runOnUiThread { resumed = rule.activity.lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) }
        if (!resumed) return false
        val screen = instrumentation.uiAutomation.takeScreenshot() ?: return false
        var bars = WindowInsetsCompat.CONSUMED.getInsets(WindowInsetsCompat.Type.systemBars())
        rule.runOnUiThread {
            ViewCompat.getRootWindowInsets(rule.activity.window.decorView)
                ?.let { bars = it.getInsets(WindowInsetsCompat.Type.systemBars()) }
        }
        val width = screen.width
        val between = screen.height - bars.top - bars.bottom
        val extra = (between - 2 * width).coerceAtLeast(0)
        val cropped = Bitmap.createBitmap(screen, 0, bars.top + extra / 2, width, between - extra)
        File(out, "$name.png").outputStream().use { cropped.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return true
    }

    private companion object {
        const val TIMEOUT = 15_000L
        const val SETTLE = 1_500L
        const val VIDEO_PLAYED = 3_500L
        const val LEAD = 1_200L
        const val PACE = 900L
        // the point and the next serve on the screen
        const val KILL = 2_500L
        const val FRAME = 33L
        const val FINISH = 1_500L
        const val RECORDING = "/data/local/tmp/site-scouting.mp4"
        // a finger: how long it presses, the disc drawn (pixels) and how long
        const val PRESS = 60L
        const val DISC = 120
        const val DISC_EDGE = 4
        const val DISC_SHOWN = 400L
    }
}
