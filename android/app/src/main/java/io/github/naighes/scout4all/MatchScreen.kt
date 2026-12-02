package io.github.naighes.scout4all

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import io.github.naighes.scout4all.core.MatchDetails
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.NextSetKind
import io.github.naighes.scout4all.core.ScoutedBy
import io.github.naighes.scout4all.core.SetScore

private sealed interface MatchState {
    data object Loading : MatchState
    /** `team`: the name of the team the match is seen by */
    data class Loaded(val match: MatchDetails, val team: String) : MatchState
    data class Failed(val message: String) : MatchState
}

/** A match, with its sets and the next one to start or resume. Read each
 * time it shows, as the match may have been edited or a set started. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MatchScreen(
    teamId: String,
    matchId: String,
    onBack: () -> Unit,
    onEdit: () -> Unit,
    onStartSet: () -> Unit,
    onResumeSet: () -> Unit,
    onSet: (set: Int) -> Unit,
    onStats: () -> Unit,
    onVideo: () -> Unit = {},
    onDeleted: () -> Unit = {},
    // the statistics of B, a match on both sides: from the match of A
    onStatsOfB: (teamIdOfA: String) -> Unit = {},
    onOpenAs: (teamId: String) -> Unit = {},
) {
    val app = LocalContext.current.applicationContext as Scout4AllApplication
    val state by produceState<MatchState>(MatchState.Loading, teamId, matchId) {
        value = try {
            app.core { MatchState.Loaded(it.matchDetails(teamId, matchId), it.team(teamId).name) }
        } catch (e: MobileException) {
            MatchState.Failed(e.reason)
        }
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text((state as? MatchState.Loaded)?.match?.opponent ?: "", Modifier.title()) },
                navigationIcon = { BackButton(onBack) },
                actions = {
                    // seen by B, scouted by A: nothing to change from here
                    if ((state as? MatchState.Loaded)?.match?.scoutedBy == null && state is MatchState.Loaded) {
                        val exporter = rememberExporter { it.exportMatch(teamId, matchId) }
                        var asking by rememberSaveable { mutableStateOf(false) }
                        val m = (state as? MatchState.Loaded)?.match
                        val name = m?.let { "${it.opponent} · ${matchDate(it.date)}" }.orEmpty()
                        Deletion(
                            stringResource(R.string.delete_match_text, name),
                            asking,
                            { asking = it },
                            delete = { it.deleteMatch(teamId, matchId) },
                            videos = { it.videosOfRemovedMatch(matchId) },
                            onDeleted = onDeleted,
                        )
                        MoreMenu { close ->
                            ExportEntries(exporter, close)
                            MenuEntry(stringResource(R.string.edit_match), Icons.Filled.Edit, close, onEdit)
                            MenuEntry(stringResource(R.string.delete_match), Icons.Filled.Delete, close) { asking = true }
                        }
                    }
                },
            )
        },
    ) { padding ->
        val modifier = Modifier.fillMaxSize().padding(padding)
        when (val s = state) {
            MatchState.Loading -> Centered(modifier) { CircularProgressIndicator() }
            is MatchState.Failed -> LoadFailed(s.message, modifier)
            is MatchState.Loaded -> when (val a = s.match.scoutedBy) {
                null -> MatchContent(s.match, onStartSet, onResumeSet, onSet, onStats, onVideo, modifier)
                else -> SeenByB(s.match, a, s.team, onStatsOfB, onOpenAs, modifier)
            }
        }
    }
}

@Composable
private fun MatchContent(
    m: MatchDetails,
    onStartSet: () -> Unit,
    onResumeSet: () -> Unit,
    onSet: (set: Int) -> Unit,
    onStats: () -> Unit,
    onVideo: () -> Unit,
    modifier: Modifier,
) = Column(modifier) {
    MatchHeader(m)
    val inProgress = (m.next as? NextSetKind.Resume)?.setNumber
    // the statistics of the match under its score, a button of their own;
    // the ones of a set touching it
    if (m.sets.isNotEmpty()) {
        StatsButton(onStats)
    }
    // the video of the match, to watch it with its events (never while
    // scouting)
    OutlinedButton(
        onClick = onVideo,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).heightIn(min = 48.dp),
    ) {
        Icon(painterResource(R.drawable.ic_video), contentDescription = null, Modifier.size(20.dp))
        Spacer(Modifier.width(8.dp))
        Text(stringResource(R.string.video), Modifier.weight(1f, fill = false))
    }
    val sets = Modifier.weight(1f).fillMaxWidth()
    when {
        m.sets.isEmpty() && m.notes.isEmpty() -> Centered(sets) { Text(stringResource(R.string.no_sets)) }
        else -> LazyColumn(sets) {
            if (m.sets.isEmpty()) {
                item { Text(stringResource(R.string.no_sets), Modifier.padding(16.dp)) }
            }
            items(m.sets, key = { it.number.toInt() }) {
                SetRow(it, it.number == inProgress) { onSet(it.number.toInt()) }
            }
            // after the sets, whole: the list scrolls when they are long
            if (m.notes.isNotEmpty()) {
                item(key = "notes") { MatchNotes(m.notes) }
            }
        }
    }
    // big and at the bottom, where the thumb is
    val button = Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 56.dp)
    when (val next = m.next) {
        is NextSetKind.Start -> Button(onClick = onStartSet, modifier = button) {
            Text(stringResource(R.string.start_set_n, next.setNumber.toInt()))
        }
        is NextSetKind.Resume -> Button(onClick = onResumeSet, modifier = button) {
            Text(stringResource(R.string.resume_set_n, next.setNumber.toInt()))
        }
        NextSetKind.Over -> {}
    }
}

/** A match of the team as B, scouted by A: its date, court, result and
 * sets as B sees them, the notes; the scouting is in the match of A,
 * opened from here, the statistics too unless scouted on both sides. */
@Composable
private fun SeenByB(
    m: MatchDetails,
    a: ScoutedBy,
    team: String,
    onStats: (String) -> Unit,
    onOpenAs: (String) -> Unit,
    modifier: Modifier,
) =
    Column(modifier) {
        MatchHeader(m)
        Text(
            stringResource(if (m.bothSides) R.string.scouted_both_text else R.string.scouted_by_text, a.teamName, team),
            Modifier.padding(16.dp),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        if (m.bothSides) {
            StatsButton { onStats(a.teamId) }
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth()) {
            items(m.sets, key = { it.number.toInt() }) { SetRow(it, inProgress = false, onClick = null) }
            if (m.notes.isNotEmpty()) {
                item(key = "notes") { MatchNotes(m.notes) }
            }
        }
        Button(
            onClick = { onOpenAs(a.teamId) },
            modifier = Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 56.dp),
        ) { Text(stringResource(R.string.open_as_team, a.teamName)) }
    }

/** The statistics of the match, a button of their own. */
@Composable
private fun StatsButton(onClick: () -> Unit) =
    ScreenButton(R.drawable.ic_stats, stringResource(R.string.match_stats), onClick)

/** A button to another screen (statistics, analysis, training plan): the
 * whole width, outlined in the primary colour, its icon before its name;
 * the same look everywhere. */
@Composable
internal fun ScreenButton(icon: Int, label: String, onClick: () -> Unit) =
    OutlinedButton(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).heightIn(min = 48.dp),
        border = BorderStroke(1.dp, MaterialTheme.colorScheme.primary),
        colors = ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.primary),
    ) {
        Icon(painterResource(icon), contentDescription = null, Modifier.size(20.dp))
        Spacer(Modifier.width(8.dp))
        Text(label, Modifier.weight(1f, fill = false))
    }

/** The date, the court and the sets won, big. */
@Composable
private fun MatchHeader(m: MatchDetails) {
    val place = stringResource(if (m.home) R.string.home else R.string.away)
    Text(
        "${matchDate(m.date)} · $place",
        modifier = Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
        style = MaterialTheme.typography.bodyLarge,
    )
    Text(
        "${m.won}-${m.lost}",
        modifier = Modifier.padding(horizontal = 16.dp).readAs(stringResource(R.string.sets_score, m.won.toInt(), m.lost.toInt())),
        style = MaterialTheme.typography.displayMedium,
        fontWeight = FontWeight.SemiBold,
        color = resultColor(m.finished, m.won.toInt(), m.lost.toInt()),
    )
    m.venueId?.let { id ->
        Text(
            venueLabel(id).orEmpty(),
            modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp),
            style = MaterialTheme.typography.bodyLarge,
        )
        VenueMapButton(id)
    }
}

@Composable
private fun MatchNotes(notes: String) = Column(Modifier.fillMaxWidth().padding(16.dp)) {
    Text(
        stringResource(R.string.notes),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Text(notes, Modifier.padding(top = 4.dp), style = MaterialTheme.typography.bodyMedium)
}

@Composable
private fun SetRow(set: SetScore, inProgress: Boolean, onClick: (() -> Unit)?) = ListItem(
    headlineContent = { Text(stringResource(R.string.set_n, set.number.toInt())) },
    supportingContent = if (inProgress) {
        { Text(stringResource(R.string.in_progress), color = MaterialTheme.colorScheme.primary) }
    } else {
        null
    },
    // the points of the team first, green when it won the set, red when it lost
    trailingContent = {
        Text(
            "${set.us}-${set.them}",
            Modifier.readAs(stringResource(R.string.score_to, set.us.toInt(), set.them.toInt())),
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
            color = resultColor(!inProgress, set.us.toInt(), set.them.toInt()),
        )
    },
    modifier = onClick?.let { Modifier.clickable(onClick = it) } ?: Modifier,
)

@Composable
fun resultColor(over: Boolean, us: Int, them: Int) = when {
    !over -> MaterialTheme.colorScheme.onSurface
    us > them -> Won
    else -> Lost
}
