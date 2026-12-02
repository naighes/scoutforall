package io.github.naighes.scout4all

import android.content.Intent
import android.app.Activity
import android.content.pm.ActivityInfo
import android.net.Uri
import android.os.Bundle
import android.os.SystemClock
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.window.DialogProperties
import androidx.core.animation.doOnEnd
import androidx.core.content.IntentCompat
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.core.splashscreen.SplashScreenViewProvider
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import androidx.navigation.NavBackStackEntry
import androidx.navigation.NavController
import androidx.navigation.NavType
import androidx.navigation.compose.NavHost
import androidx.navigation.compose.composable
import androidx.navigation.compose.rememberNavController
import androidx.navigation.navArgument
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.NextSetKind
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

class MainActivity : ComponentActivity() {
    // made with the application of the activity: the factory of
    // `viewModels()` keeps the first one of the process
    private val teams: TeamsViewModel by viewModels { viewModelFactory { initializer { TeamsViewModel(application) } } }
    private val terms: TermsViewModel by viewModels { viewModelFactory { initializer { TermsViewModel(application) } } }
    private val tutorial: TutorialViewModel by viewModels {
        viewModelFactory { initializer { TutorialViewModel(application as Scout4AllApplication) } }
    }

    // an archive another app opened with this one, until it's shown
    private val opened = MutableStateFlow<Uri?>(null)

    override fun onStart() {
        super.onStart()
        (application as Scout4AllApplication).identifyVideos()
    }

    override fun onStop() {
        (application as Scout4AllApplication).stopIdentifying()
        super.onStop()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        val splash = installSplashScreen()
        super.onCreate(savedInstanceState)
        // a phone stays upright: the court of the scouting needs the height;
        // a tablet turns, and a phone on the video of a match
        if (!(application as Scout4AllApplication).turning) upright()
        // again when the user chooses another language for the app
        (application as Scout4AllApplication).followLanguage(resources.configuration.locales[0].language)
        // the logo stays until the teams and the terms are there: no empty
        // screen after it
        splash.setKeepOnScreenCondition {
            teams.state.value == TeamsState.Loading || terms.seen.value == null
        }
        splash.setOnExitAnimationListener(::exitSplash)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(android.graphics.Color.TRANSPARENT),
        )
        // not again when the activity is recreated, e.g. rotated
        if (savedInstanceState == null) opened.value = intent.archive()
        setContent {
            Scout4AllTheme {
                CompositionLocalProvider(LocalTutorial provides tutorial.tutorial) {
                    Box {
                        Navigation(teams, terms, tutorial, opened, onOpened = { opened.value = null })
                        TutorialOverlay(tutorial.tutorial)
                    }
                }
                PanicDialog(application as Scout4AllApplication)
                CrashDialog(application as Scout4AllApplication)
                StartupNoticeDialog(application as Scout4AllApplication)
            }
        }
    }

    // one activity: an archive opened while the app runs comes here
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        intent.archive()?.let { opened.value = it }
    }

    /** The name of the app under the ball, then the app, once the turn of
     * the ball is over. */
    private fun exitSplash(provider: SplashScreenViewProvider) {
        val remaining = provider.iconAnimationStartMillis + provider.iconAnimationDurationMillis -
            SystemClock.uptimeMillis()
        splashExit(provider.view, provider.iconView).apply {
            startDelay = remaining.coerceIn(0, 700)
            doOnEnd { provider.remove() }
            start()
        }
    }
}

/** The smallest width of a tablet, in dp. */
private const val TABLET_WIDTH = 600

/** A phone upright, a tablet as it's held. */
fun Activity.upright() {
    if (resources.configuration.smallestScreenWidthDp < TABLET_WIDTH) {
        requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
    }
}

/** The archive of "Open with" (a file manager, WhatsApp) or of the share
 * sheet (Quick Share). */
private fun Intent.archive(): Uri? = when (action) {
    Intent.ACTION_VIEW -> data
    Intent.ACTION_SEND -> IntentCompat.getParcelableExtra(this, Intent.EXTRA_STREAM, Uri::class.java)
    else -> null
}

/** The screens: the terms of use until seen (then the tutorial), then teams →
 * team → its form, a player or a match → its form, the start of a set, its
 * scouting, its events or the statistics, and the forms of a new team,
 * player or match (which goes on with its first set); teams → settings →
 * archives, terms, about. A match and a set started in the tutorial are its
 * examples. */
@Composable
private fun Navigation(
    teams: TeamsViewModel,
    terms: TermsViewModel,
    tutorials: TutorialViewModel,
    opened: StateFlow<Uri?>,
    onOpened: () -> Unit,
) {
    // under the splash until read
    val seen = terms.seen.collectAsState().value ?: return
    val nav = rememberNavController()
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    // the screens in the journal, by their ids
    DisposableEffect(nav) {
        val listener = NavController.OnDestinationChangedListener { _, destination, arguments ->
            val ids = arguments?.keySet().orEmpty().sorted()
                .mapNotNull { key -> arguments?.getString(key)?.let { "$key=$it" } }
            app.journal.add(listOfNotNull("screen", destination.route, ids.joinToString(" ").ifEmpty { null }).joinToString(" "))
        }
        nav.addOnDestinationChangedListener(listener)
        onDispose { nav.removeOnDestinationChangedListener(listener) }
    }
    // the tutorial, if still to show, once the terms are accepted
    LaunchedEffect(seen) { if (seen) tutorials.startIfPending() }
    val tutorial = LocalTutorial.current?.active == true
    // over any screen, once the terms are accepted
    val import = rememberImport(
        teamId = null,
        onTeam = { nav.navigate("team/$it") },
        onMatch = nav::openMatch,
        onDvw = { nav.navigate("dvw") },
    )
    val archive = opened.collectAsState().value
    LaunchedEffect(archive, seen) {
        if (seen && archive != null) {
            onOpened()
            import(archive)
        }
    }
    NavHost(nav, startDestination = if (seen) "teams" else "terms") {
        composable("terms") {
            TermsScreen(
                onAccept = {
                    terms.accept()
                    nav.navigate("teams") { popUpTo("terms") { inclusive = true } }
                },
                onBack = {},
            )
        }
        composable("teams") {
            TeamsScreen(
                teams,
                onTeam = { id -> nav.navigate("team/$id") },
                onNewTeam = { nav.navigate("new-team") },
                onSettings = { nav.navigate("settings") },
                onMatch = nav::openMatch,
                onResume = { team, match, next ->
                    // over the match: back goes to it
                    nav.openMatch(team, match)
                    val scouting = if (next is NextSetKind.Resume) "scouting" else "start-set"
                    nav.navigate("team/$team/match/${Uri.encode(match)}/$scouting")
                },
                onDvw = { nav.navigate("dvw") },
                onCompetitions = { nav.navigate("competitions") },
                onVenues = { nav.navigate("venues") },
                onSession = { team, session -> nav.navigate("team/$team/training/$session") },
            )
        }
        composable("competitions") { entry ->
            CompetitionsScreen(onBack = { nav.back(entry) }, onCompetition = { nav.navigate("competitions/$it") })
        }
        composable("venues") { entry ->
            VenuesScreen(onBack = { nav.back(entry) }, onVenue = { nav.navigate("venues/$it") }, onNew = { nav.navigate("venues/new") })
        }
        composable("venues/new") { entry ->
            VenueFormScreen(null, onBack = { nav.back(entry) }, onSaved = { nav.back(entry) })
        }
        composable("venues/{id}") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            VenueScreen(id, onBack = { nav.back(entry) }, onEdit = { nav.navigate("venues/$id/edit") })
        }
        composable("venues/{id}/edit") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            VenueFormScreen(id, onBack = { nav.back(entry) }, onSaved = { nav.back(entry) })
        }
        composable("competitions/{id}") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            CompetitionFormScreen(id, onBack = { nav.back(entry) }, onSaved = { nav.back(entry) })
        }
        composable("dvw") { entry ->
            DvwImportScreen(
                app.dvw,
                onBack = {
                    app.dvw = null
                    nav.back(entry)
                },
                onTeam = { id ->
                    app.dvw = null
                    nav.navigate("team/$id") { popUpTo("dvw") { inclusive = true } }
                },
            )
        }
        composable("settings") { entry ->
            SettingsScreen(
                onBack = { nav.back(entry) },
                onTerms = { nav.navigate("settings/terms") },
                onAbout = { nav.navigate("settings/about") },
                onTutorial = { tutorials.startAgain { nav.popBackStack("teams", inclusive = false) } },
                onArchives = { nav.navigate("settings/archives") },
            )
        }
        composable("settings/archives") { entry ->
            LocalArchivesScreen(onBack = { nav.back(entry) })
        }
        composable("settings/terms") { entry ->
            TermsScreen(onAccept = null, onBack = { nav.back(entry) })
        }
        composable("settings/about") { entry ->
            AboutScreen(onBack = { nav.back(entry) }, onLicenses = { nav.navigate("settings/licenses") })
        }
        composable("settings/licenses") { entry ->
            LicensesScreen(onBack = { nav.back(entry) })
        }
        composable("new-team") { entry ->
            TeamFormScreen(null, onBack = { nav.back(entry) }, onSaved = { nav.back(entry) })
        }
        composable("team/{id}") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            TeamScreen(
                id,
                onBack = { nav.back(entry) },
                onEdit = { nav.navigate("team/$id/edit") },
                onNewPlayer = { nav.navigate("team/$id/new-player") },
                onPlayer = { player -> nav.navigate("team/$id/player/$player") },
                onNewMatch = { nav.navigate("team/$id/new-match") },
                onMatch = { m -> nav.navigate("team/$id/match/${Uri.encode(m)}") },
                onDvw = { nav.navigate("dvw") },
                onAnalysis = { nav.navigate("team/$id/analysis") },
                onDeleted = { nav.back(entry) },
                onNewSeason = { nav.navigate("team/$id/new-season") },
                onTraining = { nav.navigate("team/$id/training") },
                onSession = { nav.navigate("team/$id/training/$it") },
            )
        }
        trainingRoutes(nav)
        composable("team/{id}/new-season") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            // saved, the new team in place of the form; back from it, the
            // old one
            NewSeasonScreen(id, onBack = { nav.back(entry) }, onSaved = { created ->
                nav.navigate("team/$created") { popUpTo("team/{id}/new-season") { inclusive = true } }
            })
        }
        composable("team/{id}/analysis") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            AnalysisScreen(id, onBack = { nav.back(entry) }, onWatch = { nav.watch(it) })
        }
        composable("team/{id}/edit") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            TeamFormScreen(id, onBack = { nav.back(entry) }, onSaved = { nav.back(entry) })
        }
        composable("team/{id}/new-player") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            PlayerFormScreen(id, null, onBack = { nav.back(entry) }, onDone = { nav.back(entry) })
        }
        composable("team/{id}/player/{player}") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val player = entry.arguments?.getString("player").orEmpty()
            PlayerProfileScreen(
                id, player,
                onBack = { nav.back(entry) },
                onEdit = { nav.navigate("team/$id/player/$player/edit") },
                onTeam = { team -> nav.navigate("team/$team/player/$player") },
                onDeleted = { nav.back(entry) },
                onDetail = { locked ->
                    val choice = locked.choice
                    nav.navigate(
                        "team/$id/player/$player/analysis?kind=${choice.kind.name}&count=${choice.count}" +
                            "&from=${choice.from}&to=${choice.to}&competition=${locked.competition.orEmpty()}",
                    )
                },
            )
        }
        composable("team/{id}/player/{player}/analysis?kind={kind}&count={count}&from={from}&to={to}&competition={competition}") { entry ->
            val argument = { name: String -> entry.arguments?.getString(name).orEmpty() }
            val choice = PeriodChoice(
                PeriodKind.entries.firstOrNull { it.name == argument("kind") } ?: PeriodKind.Season,
                argument("count").toIntOrNull() ?: 1,
                argument("from"),
                argument("to"),
            )
            AnalysisScreen(
                argument("id"),
                onBack = { nav.back(entry) },
                onWatch = { nav.watch(it) },
                locked = LockedAnalysis(argument("player"), choice, argument("competition").ifEmpty { null }),
            )
        }
        composable("team/{id}/player/{player}/edit") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val player = entry.arguments?.getString("player").orEmpty()
            PlayerFormScreen(id, player, onBack = { nav.back(entry) }, onDone = { nav.back(entry) })
        }
        composable("team/{id}/new-match") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            MatchFormScreen(id, null, example = tutorial, onBack = { nav.back(entry) }, onLater = { a, m ->
                // no call-ups yet: the page of the match, no set
                nav.navigate("team/$a/match/${Uri.encode(m)}") { popUpTo("team/{id}/new-match") { inclusive = true } }
            }, onSaved = { a, m ->
                // as the TUI, a new match goes on with its first set; back
                // from it, the page of the match, of its team A (maybe
                // another team)
                val match = "team/$a/match/${Uri.encode(m)}"
                nav.navigate(match) { popUpTo("team/{id}/new-match") { inclusive = true } }
                nav.navigate("$match/start-set")
            })
        }
        composable("team/{id}/match/{match}") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            val match = "team/$id/match/${Uri.encode(m)}"
            MatchScreen(
                id,
                m,
                onBack = { nav.back(entry) },
                onEdit = { nav.navigate("$match/edit") },
                onStartSet = { nav.navigate("$match/start-set") },
                onResumeSet = { nav.navigate("$match/scouting") },
                onSet = { set -> nav.navigate("$match/set/$set") },
                onStats = { nav.navigate("$match/stats?set=0") },
                onVideo = { nav.navigate("$match/video") },
                onDeleted = { nav.back(entry) },
                // the same match, from A: in place of this one
                onStatsOfB = { a -> nav.navigate("team/$a/match/${Uri.encode(m)}/stats?set=0&side=b") },
                onOpenAs = { a ->
                    nav.navigate("team/$a/match/${Uri.encode(m)}") {
                        popUpTo("team/{id}/match/{match}") { inclusive = true }
                    }
                },
            )
        }
        composable("team/{id}/match/{match}/set/{set}") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            val set = entry.arguments?.getString("set")?.toIntOrNull() ?: 1
            SetScreen(
                id,
                m,
                set,
                onBack = { nav.back(entry) },
                onStats = { nav.navigate("team/$id/match/${Uri.encode(m)}/stats?set=$set") },
            )
        }
        // side b: the statistics of team B, opened from its page
        composable(
            "team/{id}/match/{match}/stats?set={set}&side={side}",
            arguments = listOf(navArgument("side") { type = NavType.StringType; defaultValue = "a" }),
        ) { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            val set = entry.arguments?.getString("set")?.toIntOrNull()?.takeIf { it > 0 }
            val side = if (entry.arguments?.getString("side") == "b") MatchSide.B else MatchSide.A
            MatchStatsScreen(id, m, set, side, onBack = { nav.back(entry) }, onWatch = { nav.watch(it) })
        }
        composable("team/{id}/match/{match}/video") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            VideoScreen(VideoRequest.Match(id, m), onBack = { nav.back(entry) })
        }
        composable("team/{id}/clips") { entry ->
            // saved with the screen, there after the system closed the app;
            // unreadable (another version): back to the statistics
            when (val request = remember(entry) { savedClips(entry.savedStateHandle[CLIPS_KEY]) }) {
                null -> LaunchedEffect(Unit) { nav.back(entry) }
                else -> VideoScreen(request, onBack = { nav.back(entry) })
            }
        }
        composable("team/{id}/match/{match}/edit") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            MatchFormScreen(id, m, onBack = { nav.back(entry) }, onSaved = { _, _ -> nav.back(entry) })
        }
        composable("team/{id}/match/{match}/start-set") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            // as the TUI, a set started goes on with its scouting; back from
            // it, the page of the match
            SetStartScreen(id, m, example = tutorial, onBack = { nav.back(entry) }, onCallups = {
                nav.navigate("team/$id/match/${Uri.encode(m)}/callups") {
                    popUpTo("team/{id}/match/{match}/start-set") { inclusive = true }
                }
            }, onStarted = {
                nav.navigate("team/$id/match/${Uri.encode(m)}/scouting") {
                    popUpTo("team/{id}/match/{match}/start-set") { inclusive = true }
                }
            })
        }
        // the call-ups asked before the first set, then on to it; left for
        // later, back where the set was asked for
        composable("team/{id}/match/{match}/callups") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            MatchFormScreen(
                id, m, callups = true, onBack = { nav.back(entry) },
                onLater = { _, _ -> nav.back(entry) },
                onSaved = { _, _ ->
                    nav.navigate("team/$id/match/${Uri.encode(m)}/start-set") {
                        popUpTo("team/{id}/match/{match}/callups") { inclusive = true }
                    }
                },
            )
        }
        composable("team/{id}/match/{match}/scouting") { entry ->
            val id = entry.arguments?.getString("id").orEmpty()
            val m = entry.arguments?.getString("match").orEmpty()
            ScoutingScreen(id, m, onBack = { nav.back(entry) })
        }
    }
}

/** Over everything once the core panicked: its state may be broken, the
 * app starts again; before, the user may report it. */
@Composable
private fun PanicDialog(app: Scout4AllApplication) {
    val opened = noAppDialog()
    val panic = app.panic.collectAsState().value ?: return
    val context = LocalContext.current
    val title = stringResource(R.string.panic_report_title)
    val body = stringResource(R.string.panic_report_body, panic, journaled(app))
    AlertDialog(
        onDismissRequest = {},
        properties = DialogProperties(dismissOnBackPress = false, dismissOnClickOutside = false),
        title = { Text(stringResource(R.string.panic_title)) },
        text = { Text(stringResource(R.string.panic_text)) },
        dismissButton = {
            if (app.links.reports.isNotEmpty()) {
                TextButton(onClick = { opened(context.report(title, body)) }) { Text(stringResource(R.string.report)) }
            }
        },
        confirmButton = {
            TextButton(onClick = app::startAgain) { Text(stringResource(R.string.start_again)) }
        },
    )
}

/** The phone and what was done last: what helps to reproduce a problem. */
private fun journaled(app: Scout4AllApplication) =
    (listOf(device(), "Journal:") + app.journal.lines()).joinToString("\n")

/** At the start after a crash: the report, to send or not; either way not
 * offered again. */
@Composable
private fun CrashDialog(app: Scout4AllApplication) {
    // kept once the crash is forgotten
    val opened = noAppDialog()
    val crash = app.crashed.collectAsState().value ?: return
    if (app.links.reports.isEmpty()) return
    val context = LocalContext.current
    val title = stringResource(R.string.crash_report_title)
    val body = stringResource(R.string.crash_report_body, crash)
    AlertDialog(
        onDismissRequest = app::forgetCrash,
        title = { Text(stringResource(R.string.crash_title)) },
        text = { Text(stringResource(R.string.crash_text)) },
        dismissButton = {
            TextButton(onClick = app::forgetCrash) { Text(stringResource(R.string.not_now)) }
        },
        confirmButton = {
            TextButton(onClick = {
                opened(context.report(title, body))
                app.forgetCrash()
            }) { Text(stringResource(R.string.report)) }
        },
    )
}

/** What the start has to tell (the data of a version before not all moved
 * into the database), once. */
@Composable
private fun StartupNoticeDialog(app: Scout4AllApplication) {
    val notice = app.startupNotice.collectAsState().value ?: return
    NoticeDialog(Notice.warning(notice), app::forgetStartupNotice)
}

/** Back from the screen of `entry`, once: a second touch of the arrow
 * before the screen goes would go back from the one under it too, the
 * teams last, and leave an empty screen. */
private fun NavController.back(entry: NavBackStackEntry) {
    if (currentBackStackEntry == entry) popBackStack()
}

/** A match just imported, over its team. */
private fun NavController.openMatch(teamId: String, matchId: String) {
    navigate("team/$teamId")
    navigate("team/$teamId/match/${Uri.encode(matchId)}")
}

/** The actions picked in the statistics, in the video. */
private fun NavController.watch(request: VideoRequest.Clips) {
    navigate("team/${request.teamId}/clips")
    currentBackStackEntry?.savedStateHandle?.set(CLIPS_KEY, request.saved())
}
