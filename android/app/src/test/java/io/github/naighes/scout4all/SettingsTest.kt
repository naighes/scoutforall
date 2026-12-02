package io.github.naighes.scout4all

import android.content.Context
import android.telephony.TelephonyManager
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.performScrollToNode
import io.github.naighes.scout4all.core.VideoSeconds
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.onNodeWithText

@RunWith(RobolectricTestRunner::class)
class SettingsTest {
    @get:Rule val rule = createComposeRule()

    @Test
    fun theStatisticsAreSentUntilTurnedOff() {
        val opened = mutableListOf<String>()
        rule.setContent {
            Scout4AllTheme {
                SettingsScreen(onBack = {}, onTerms = { opened += "terms" }, onAbout = { opened += "about" })
            }
        }
        rule.waitForText(string(R.string.send_statistics))
        assertEquals(true, core { it.analyticsEnabled() })
        rule.onNode(hasText(string(R.string.send_statistics)) and hasClickAction()).performClick()
        rule.waitFor { !core { it.analyticsEnabled() } }
        rule.onNode(hasText(string(R.string.send_statistics)) and hasClickAction()).performClick()
        rule.waitFor { core { it.analyticsEnabled() } }
        rule.onNode(hasText(string(R.string.terms_of_use)) and hasClickAction()).performClick()
        rule.onNode(hasText(string(R.string.about)) and hasClickAction()).performClick()
        assertEquals(listOf("terms", "about"), opened)
    }

    @Test
    fun theLicensesOfOthersOpenFromTheAboutAndCloseWithTheArrow() {
        val opened = mutableListOf<String>()
        rule.setContent { Scout4AllTheme { AboutScreen(onBack = {}, onLicenses = { opened += "licenses" }) } }
        rule.onNode(hasText(string(R.string.third_party_licenses)) and hasClickAction()).performClick()
        assertEquals(listOf("licenses"), opened)
    }
}

/** Built with nothing: no choice about the statistics without a server for
 * them, neither in the settings nor under the terms; no row about the app
 * that points nowhere. */
@RunWith(RobolectricTestRunner::class)
@Config(application = BareApplication::class)
class BareBuildTest {
    @get:Rule val rule = createComposeRule()

    @Test
    fun theAboutOffersNoLinkAndNoReport() {
        rule.setContent { Scout4AllTheme { AboutScreen(onBack = {}, onLicenses = {}) } }
        rule.waitForText(string(R.string.third_party_licenses))
        listOf(R.string.license, R.string.data_privacy, R.string.source_code, R.string.report_problem).forEach {
            rule.onNodeWithText(string(it)).assertDoesNotExist()
        }
    }

    @Test
    fun theSettingsAndTheTermsOfferNoStatistics() {
        var terms by mutableStateOf(false)
        rule.setContent {
            Scout4AllTheme {
                when (terms) {
                    false -> SettingsScreen(onBack = {}, onTerms = {}, onAbout = {})
                    true -> TermsScreen(onAccept = {}, onBack = {})
                }
            }
        }
        rule.waitForText(string(R.string.terms_of_use))
        rule.onNodeWithText(string(R.string.send_statistics)).assertDoesNotExist()
        terms = true
        rule.waitForText(string(R.string.accept_terms))
        rule.onNodeWithText(string(R.string.send_statistics)).assertDoesNotExist()
        // nothing about sending them in the terms themselves (the core tests
        // what they say: how many depends on the contacts of the build)
        val paragraphs = core { it.terms() }.paragraphs
        paragraphs.forEach { rule.onNodeWithText(it).assertExists() }
    }

    @Test
    fun theExportOfAnArchiveNamesNoChoiceAboutTheStatistics() {
        rule.setContent { Scout4AllTheme { LocalArchivesScreen(onBack = {}) } }
        rule.waitForText(string(R.string.local_archive_in_use))
        rule.onNode(hasContentDescription(string(R.string.more_actions), substring = true)).performClick()
        rule.onNode(hasText(string(R.string.export_local_archive)) and hasClickAction()).performClick()
        rule.waitForText(string(R.string.export_holds))
        rule.onNodeWithText(string(R.string.export_left_out_without_statistics)).assertExists()
        rule.onNodeWithText(string(R.string.export_left_out)).assertDoesNotExist()
    }
}

/** The licenses of the parts of others: each with its text, closed with the
 * arrow back; the terms read from the settings close the same way. */
@RunWith(RobolectricTestRunner::class)
class LicensesTest {
    @get:Rule val rule = createComposeRule()

    @Test
    fun eachPartWithItsLicenseClosedWithTheArrow() {
        var closed = false
        rule.setContent { Scout4AllTheme { LicensesScreen(onBack = { closed = true }) } }
        rule.waitForText("SeetaFace Engine")
        val list = rule.onNode(hasScrollToNodeAction())
        list.performScrollToNode(hasText("Redistributions in binary form", substring = true))
        for (part in listOf("U-2-Net (U2NetP)", "Source Sans 3", "Rust crates, Android libraries")) {
            list.performScrollToNode(hasText(part))
        }
        // the libraries, their thousands of lines in paragraphs
        list.performScrollToNode(hasText("- serde ", substring = true))
        list.performScrollToNode(hasText("Permission is hereby granted", substring = true))
        rule.onNodeWithContentDescription(string(R.string.back)).performClick()
        assertEquals(true, closed)
    }

    @Test
    fun theTermsFromTheSettingsCloseWithTheArrow() {
        var closed = false
        rule.setContent { Scout4AllTheme { TermsScreen(onAccept = null, onBack = { closed = true }) } }
        rule.waitForText(core { it.terms() }.paragraphs.first())
        rule.onNodeWithContentDescription(string(R.string.back)).performClick()
        assertEquals(true, closed)
    }
}

/** The seconds of the video: one more or less, saved at once, in their
 * bounds. */
@RunWith(RobolectricTestRunner::class)
class VideoSecondsTest {
    @get:Rule val rule = createComposeRule()

    @Test
    fun oneSecondMoreOrLessInTheirBounds() {
        rule.setContent { Scout4AllTheme { SettingsScreen(onBack = {}, onTerms = {}, onAbout = {}) } }
        val step = string(R.string.video_step)
        val lead = string(R.string.video_lead)
        rule.waitForText(step)
        val more = { name: String -> rule.onNodeWithContentDescription(string(R.string.video_more) + " " + name) }
        val less = { name: String -> rule.onNodeWithContentDescription(string(R.string.video_less) + " " + name) }
        more(step).performClick()
        rule.waitFor { core { it.videoSeconds() } == VideoSeconds(6u, 2u) }
        less(lead).performClick()
        rule.waitFor { core { it.videoSeconds() } == VideoSeconds(6u, 1u) }
        less(lead).performClick()
        rule.waitFor { core { it.videoSeconds() }.leadS == 0u }
        less(lead).assertIsNotEnabled()
        rule.waitForText("6 s")
    }
}

/** The country of a new team: guessed from the phone, chosen in the
 * settings. */
@RunWith(RobolectricTestRunner::class)
class DefaultCountryTest {
    @get:Rule val rule = createComposeRule()

    private fun show() {
        rule.setContent { Scout4AllTheme { SettingsScreen(onBack = {}, onTerms = {}, onAbout = {}) } }
        rule.waitForText(string(R.string.default_country))
    }

    @Test
    fun chosenFromTheList() {
        show()
        rule.waitForText(string(R.string.default_country_none))
        rule.onNode(hasText(string(R.string.default_country)) and hasClickAction()).performClick()
        rule.onNode(hasSetTextAction() and hasText(string(R.string.search_country))).performTextInput("japa")
        rule.waitUntil(WAIT_MS) { rule.onAllNodes(hasText("Japan") and hasClickAction()).fetchSemanticsNodes().size == 1 }
        rule.onNode(hasText("Japan") and hasClickAction()).performClick()
        rule.waitFor { core { it.defaultCountry() }?.value == "JP" }
        rule.waitForText("🇯🇵  Japan")
    }

    @Test
    fun guessedFromTheSimFirst() {
        val telephony = app.getSystemService(Context.TELEPHONY_SERVICE) as TelephonyManager
        shadowOf(telephony).setSimCountryIso("br")
        shadowOf(telephony).setNetworkCountryIso("ar")
        assertEquals("br", app.countryHints().first())
        core { it.guessDefaultCountry(app.countryHints()) }
        assertEquals("BR", core { it.defaultCountry() }?.value)
        // once: the SIM of another country changes nothing
        shadowOf(telephony).setSimCountryIso("it")
        core { it.guessDefaultCountry(app.countryHints()) }
        assertEquals("BR", core { it.defaultCountry() }?.value)
    }

    @Test
    fun withoutSimTheLocale() {
        assertEquals(listOf("", "", "en-US"), app.countryHints())
        core { it.guessDefaultCountry(app.countryHints()) }
        assertEquals("US", core { it.defaultCountry() }?.value)
    }
}

/** The terms at the first start, then the teams; not again. */
@RunWith(RobolectricTestRunner::class)
class FirstStartTest {
    @get:Rule val rule = createAndroidComposeRule<MainActivity>()

    @Test
    fun theTermsThenTheTeams() {
        rule.waitForText(string(R.string.accept_terms))
        assertEquals(false, core { it.termsSeen() })
        rule.onNode(hasText(string(R.string.accept_terms)) and hasClickAction()).performClick()
        rule.waitForText(string(R.string.no_teams))
        assertEquals(true, core { it.termsSeen() })
        // started again: straight to the teams
        rule.activityRule.scenario.recreate()
        rule.waitForText(string(R.string.no_teams))
        assertEquals(0, rule.onAllNodes(hasText(string(R.string.accept_terms))).fetchSemanticsNodes().size)
    }
}
