package io.github.naighes.scout4all

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ListItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import io.github.naighes.scout4all.core.CountryChoice
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.SecondsRange
import io.github.naighes.scout4all.core.VideoSeconds
import io.github.naighes.scout4all.core.version
import io.github.naighes.scout4all.core.videoLeadRange
import io.github.naighes.scout4all.core.videoStepRange
import kotlinx.coroutines.launch

/** The settings: the language of the app (the system chooses it), the
 * country of a new team, the statistics sent, the seconds of the video, the
 * terms of use, the information on the app. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(
    onBack: () -> Unit,
    onTerms: () -> Unit,
    onAbout: () -> Unit,
    onTutorial: () -> Unit = {},
    onArchives: () -> Unit = {},
) {
    val context = LocalContext.current
    val locale = LocalConfiguration.current.locales[0]
    val opened = noAppDialog()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.settings), Modifier.title()) },
                navigationIcon = { BackButton(onBack) },
            )
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState())) {
            // a language for the app only since Android 13: before, the one
            // of the system
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                Row(
                    stringResource(R.string.language),
                    locale.getDisplayLanguage(locale).replaceFirstChar { it.titlecase(locale) },
                ) {
                    opened(
                        context.open(
                            Intent(
                                Settings.ACTION_APP_LOCALE_SETTINGS,
                                Uri.fromParts("package", context.packageName, null),
                            ),
                        ),
                    )
                }
            }
            DefaultCountry()
            StatisticsSwitch()
            VideoSecondsRows()
            ArchivesRow(onArchives)
            Row(stringResource(R.string.tutorial), stringResource(R.string.tutorial_detail), onTutorial)
            Row(stringResource(R.string.terms_of_use), null, onTerms)
            Row(stringResource(R.string.about), null, onAbout)
        }
    }
}

/** The way to the archives, with the one the app works on. */
@Composable
private fun ArchivesRow(onClick: () -> Unit) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    // null while reading, and when they can't be read
    var open by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) {
        open = try {
            app.core { core -> core.localArchives().firstOrNull { it.open }?.name }
        } catch (_: MobileException) {
            null
        }
    }
    Row(stringResource(R.string.local_archives), open, onClick)
}

/** The country a new team starts with: guessed at the first start, chosen
 * from the list. */
@Composable
private fun DefaultCountry() {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    // null while reading, then the country, if any
    var country by remember { mutableStateOf<Result<CountryChoice?>?>(null) }
    LaunchedEffect(Unit) { country = Result.success(app.core { it.defaultCountry() }) }
    var choosing by rememberSaveable { mutableStateOf(false) }
    val notSaved = notSavedDialog()
    val chosen = country?.getOrNull()
    val title = stringResource(R.string.default_country)
    if (choosing) {
        CountryDialog(
            title = title,
            current = chosen?.value,
            onPick = { picked ->
                choosing = false
                scope.launch {
                    try {
                        app.core { it.setDefaultCountry(picked.value) }
                        country = Result.success(picked)
                    } catch (e: MobileException) {
                        notSaved(e)
                    }
                }
            },
            onDismiss = { choosing = false },
        )
    }
    country ?: return
    Row(
        title,
        chosen?.let { "${flag(it.value)}  ${it.name}" } ?: stringResource(R.string.default_country_none),
    ) { choosing = true }
}

/** How far the buttons of the video jump and how long before an event the
 * video goes to it, out of clip mode: one second more or less, in their
 * bounds, saved at once. */
@Composable
private fun VideoSecondsRows() {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val scope = rememberCoroutineScope()
    // null while reading
    var seconds by remember { mutableStateOf<VideoSeconds?>(null) }
    LaunchedEffect(Unit) { seconds = app.core { it.videoSeconds() } }
    val notSaved = notSavedDialog()
    val current = seconds ?: return
    val save = { chosen: VideoSeconds ->
        scope.launch {
            try {
                seconds = app.core { it.setVideoSeconds(chosen) }
            } catch (e: MobileException) {
                notSaved(e)
            }
        }
        Unit
    }
    SecondsRow(stringResource(R.string.video_step), stringResource(R.string.video_step_detail), current.stepS, videoStepRange()) {
        save(current.copy(stepS = it))
    }
    SecondsRow(stringResource(R.string.video_lead), stringResource(R.string.video_lead_detail), current.leadS, videoLeadRange()) {
        save(current.copy(leadS = it))
    }
}

/** A number of seconds, one more or less with its buttons, in `range`. */
@Composable
private fun SecondsRow(headline: String, supporting: String, seconds: UInt, range: SecondsRange, onChange: (UInt) -> Unit) = ListItem(
    headlineContent = { Text(headline) },
    supportingContent = { Text(supporting) },
    trailingContent = {
        androidx.compose.foundation.layout.Row(verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClick = { onChange(seconds - 1u) }, enabled = seconds > range.min) {
                Icon(Icons.Filled.KeyboardArrowDown, contentDescription = stringResource(R.string.video_less) + " " + headline)
            }
            Text("$seconds s", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold)
            IconButton(onClick = { onChange(seconds + 1u) }, enabled = seconds < range.max) {
                Icon(Icons.Filled.KeyboardArrowUp, contentDescription = stringResource(R.string.video_more) + " " + headline)
            }
        }
    },
)

/** The version, the license, the licenses of the parts of others, the
 * data, the code, and how to report a
 * problem: an e-mail that opens an issue on Linear, with the version and
 * the device. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AboutScreen(onBack: () -> Unit, onLicenses: () -> Unit = {}) {
    val context = LocalContext.current
    val version = version()
    val links = (context.applicationContext as Scout4AllApplication).links
    val reportTitle = stringResource(R.string.report_title)
    val reportBody = stringResource(R.string.report_body, device())
    val opened = noAppDialog()
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(stringResource(R.string.about), Modifier.title()) },
                navigationIcon = { BackButton(onBack) },
            )
        },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding).verticalScroll(rememberScrollState())) {
            Row(stringResource(R.string.version), version, null)
            if (links.repository.isNotEmpty()) {
                Row(stringResource(R.string.license), stringResource(R.string.license_name)) {
                    opened(context.browse("${links.repository}/blob/master/LICENSE"))
                }
            }
            Row(stringResource(R.string.third_party_licenses), null, onLicenses)
            if (links.privacy.isNotEmpty()) {
                Row(stringResource(R.string.data_privacy), null) {
                    opened(context.browse(links.privacy))
                }
            }
            if (links.repository.isNotEmpty()) {
                Row(stringResource(R.string.source_code), links.repository.removePrefix("https://")) {
                    opened(context.browse(links.repository))
                }
            }
            if (links.reports.isNotEmpty()) {
                HorizontalDivider()
                Row(stringResource(R.string.report_problem), stringResource(R.string.report_problem_detail)) {
                    opened(context.report(reportTitle, reportBody))
                }
            }
        }
    }
}

/** A row of the settings, touched when there's `onClick`. */
@Composable
private fun Row(headline: String, supporting: String?, onClick: (() -> Unit)?) = ListItem(
    modifier = onClick?.let { Modifier.clickable(onClick = it) } ?: Modifier,
    headlineContent = { Text(headline) },
    supportingContent = supporting?.let { { Text(it) } },
)

/** What helps to reproduce a problem, at the end of a report. */
fun device(): String = "scout4all ${version()} · Android ${Build.VERSION.RELEASE} · " +
    "${Build.MANUFACTURER} ${Build.MODEL}"

/** An e-mail ready to send to where the reports go. */
fun Context.report(title: String, body: String) = open(
    Intent(Intent.ACTION_SENDTO, Uri.parse("mailto:")).apply {
        putExtra(Intent.EXTRA_EMAIL, arrayOf((applicationContext as Scout4AllApplication).links.reports))
        putExtra(Intent.EXTRA_SUBJECT, "scout4all ${version()}: $title")
        putExtra(Intent.EXTRA_TEXT, body)
    },
)

private fun Context.browse(url: String) = open(Intent(Intent.ACTION_VIEW, Uri.parse(url)))

/** Another app opens it: false when there's none. */
internal fun Context.open(intent: Intent): Boolean = try {
    startActivity(intent)
    true
} catch (_: ActivityNotFoundException) {
    false
}

/** Tells in a dialog that no app can open it: given what `open` returned. */
@Composable
fun noAppDialog(): (Boolean) -> Unit {
    val tell = failureDialog()
    val none = stringResource(R.string.no_app_to_open)
    return { opened -> if (!opened) tell(none) }
}
