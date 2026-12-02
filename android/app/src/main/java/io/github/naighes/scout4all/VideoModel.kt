package io.github.naighes.scout4all

import android.content.Context
import android.media.MediaMetadataRetriever
import android.net.Uri
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import androidx.media3.exoplayer.ExoPlayer
import io.github.naighes.scout4all.core.ClipMargins
import io.github.naighes.scout4all.core.ClipSpan
import io.github.naighes.scout4all.core.StripClick
import io.github.naighes.scout4all.core.VideoSeconds
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.ClipPick
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.NewVideoFile
import io.github.naighes.scout4all.core.RemovableVideo
import io.github.naighes.scout4all.core.SavedClips
import io.github.naighes.scout4all.core.restoreClips
import io.github.naighes.scout4all.core.saveClips
import io.github.naighes.scout4all.core.TeamClipMatch
import io.github.naighes.scout4all.core.VideoAlignment
import io.github.naighes.scout4all.core.VideoEventRow
import io.github.naighes.scout4all.core.VideoFileRow
import io.github.naighes.scout4all.core.VideoLogos
import io.github.naighes.scout4all.core.VideoReview
import io.github.naighes.scout4all.core.VideoStanding
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** What the video screen opens: the whole match, or the actions picked in
 * the statistics, of a match or of the matches of a team one after the
 * other (the ones with a video). */
sealed interface VideoRequest {
    val teamId: String

    data class Match(override val teamId: String, val matchId: String) : VideoRequest

    data class Clips(
        override val teamId: String,
        val pick: ClipPick,
        /** what they are: the fundamental, the filters */
        val title: String,
        /** at least one, each with a video */
        val matches: List<TeamClipMatch>,
        /** the ones without a video: left out of the video made, said */
        val leftOut: List<TeamClipMatch> = emptyList(),
    ) : VideoRequest
}

/** The actions to watch, from the statistics to the video screen: a pick
 * isn't a route, it goes saved with the screen under this key, so it's
 * there again after the system closed the app in the background. */
const val CLIPS_KEY = "clips"

/** The actions to watch as the screen saves them. */
fun VideoRequest.Clips.saved(): String = saveClips(SavedClips(teamId, pick, title, matches, leftOut))

/** The actions to watch as the screen saved them; none when they can't be
 * read. */
fun savedClips(saved: String?): VideoRequest.Clips? =
    saved?.let(::restoreClips)?.let { VideoRequest.Clips(it.teamId, it.pick, it.title, it.matches, it.leftOut) }

/** How far a touch shifts the sync. */
const val SHIFT_MS = 500L

val SPEEDS = listOf(0.5f, 1f, 1.5f, 2f)

/** The video of a match and its events (see `VideoReview` in the core):
 * the player across its files, the event seen as it goes, the clips of the
 * actions picked. Kept while the phone turns. */
class VideoModel(private val app: Scout4AllApplication, private val request: VideoRequest) : ViewModel() {
    val player: ExoPlayer = ExoPlayer.Builder(app).build()

    var review by mutableStateOf<VideoReview?>(null)
        private set
    var loading by mutableStateOf(true)
        private set
    /** why the video can't be shown, if it can't */
    var error by mutableStateOf<String?>(null)
        private set
    /** a file of the video not found (moved, deleted, its permission gone) */
    var missing by mutableStateOf<String?>(null)
        private set
    var events by mutableStateOf<List<VideoEventRow>>(emptyList())
        private set
    var files by mutableStateOf<List<VideoFileRow>>(emptyList())
        private set
    /** the files added are copied into the archive, as last chosen */
    var copyAdded by mutableStateOf(CopyChoice.chosen(app))
        private set
    /** the files (as saved) outside the archive that can be read */
    var copyable by mutableStateOf<Set<String>>(emptySet())
        private set
    /** the files (as saved) that can't be read, to look for in a folder */
    var lost by mutableStateOf<Set<String>>(emptySet())
        private set
    /** the file in the archive being taken off the video, and where it is
     * in it */
    var removing by mutableStateOf<Pair<Int, RemovableVideo>?>(null)
        private set
    /** the copies being made, if any: meanwhile nothing else is done */
    var copying by mutableStateOf<CopyProgress?>(null)
        private set
    /** what the copies and the files chosen have to say */
    var told by mutableStateOf<List<Told>>(emptyList())
        private set
    @Volatile
    private var stopCopy = false
    var alignment by mutableStateOf<VideoAlignment>(VideoAlignment.Missing)
        private set
    var selected by mutableIntStateOf(0)
        private set
    /** each change asks the list to show the event chosen */
    var scrolls by mutableIntStateOf(0)
        private set
    var position by mutableLongStateOf(0L)
        private set
    var total by mutableLongStateOf(0L)
        private set
    var playing by mutableStateOf(false)
        private set
    var speed by mutableStateOf(1f)
        private set
    /** going to an event plays it and stops a little after */
    var clip by mutableStateOf(request is VideoRequest.Clips)
        private set
    /** with the actions picked, at the end of a clip the next one starts */
    var sequence by mutableStateOf(true)
        private set
    /** the video before the first event shown, to tie the events again */
    var whole by mutableStateOf(false)
        private set
    var margins by mutableStateOf(ClipMargins(5u, 5u, true))
        private set
    /** how far the buttons go back and forward, how long before an event
     * the video goes to it out of clip mode (the serve seen coming): from
     * the settings */
    var seconds by mutableStateOf(VideoSeconds(5u, 2u))
        private set
    /** with the actions of a team, the match shown */
    var at by mutableIntStateOf(0)
        private set
    var standing by mutableStateOf<VideoStanding?>(null)
        private set
    /** the logos of the teams of the match shown, for how it stands */
    var logos by mutableStateOf<VideoLogos?>(null)
        private set
    /** the photos of who touched in the events, by player id: only who has
     * one */
    var photos by mutableStateOf<Map<String, ByteArray>>(emptyMap())
        private set

    /** the event chosen follows the video: off once chosen by hand, on
     * again when the video is moved or played */
    private var follow = true
    /** the time of the event gone to (the video a little before it): that
     * one stays chosen until the video reaches an event after it */
    private var goneTo: Long? = null
    /** where the clip playing stops */
    private var clipEnd: Long? = null
    private var firstMs: Long? = null
    private var durations: List<Long> = emptyList()

    val clips: VideoRequest.Clips? get() = request as? VideoRequest.Clips
    val matchId: String get() = when (request) {
        is VideoRequest.Match -> request.matchId
        is VideoRequest.Clips -> request.matches.getOrNull(at)?.matchId.orEmpty()
    }
    /** with the actions of a team, the match shown: its team A (the video
     * is its), the side of the actions */
    private val shown: TeamClipMatch? get() = clips?.matches?.getOrNull(at)

    init {
        player.addListener(object : Player.Listener {
            override fun onIsPlayingChanged(isPlaying: Boolean) = playingChanged(isPlaying)
        })
        viewModelScope.launch {
            margins = app.core { it.clipMargins() }
            seconds = app.core { it.videoSeconds() }
            open(0)
        }
        viewModelScope.launch {
            while (isActive) {
                tick()
                delay(100)
            }
        }
    }

    /** The player started or stopped: the disk is for the video while it
     * plays, the job of the identities waits. */
    internal fun playingChanged(isPlaying: Boolean) {
        playing = isPlaying
        app.identities.playing(isPlaying)
    }

    override fun onCleared() {
        app.identities.playing(false)
        player.release()
    }

    /** The match `index` of the actions of a team, or the match: its review
     * and its files. */
    private suspend fun open(index: Int) {
        loading = true
        error = null
        at = index
        val pick = clips?.pick
        review = try {
            app.core { it.videoReview(shown?.teamId ?: request.teamId, matchId, shown?.side ?: MatchSide.A, pick) }
        } catch (e: MobileException) {
            error = e.reason
            null
        }
        logos = try {
            review?.let { r -> app.core { r.logos() } }
        } catch (e: MobileException) {
            null
        }
        loadFiles()
        photos = app.personPhotos(events.mapNotNull { it.event.event.player?.id })
        loading = false
        if (clips != null) events.indices.firstOrNull { target(it) != null }?.let { goToEvent(it) }
    }

    /** The files of the video read (how long each is) and played one after
     * the other; the events placed in them. */
    private suspend fun loadFiles() {
        val r = review ?: return
        player.stop()
        player.clearMediaItems()
        missing = null
        copyable = emptySet()
        lost = emptySet()
        durations = emptyList()
        val rows = r.files()
        if (rows.isNotEmpty() && !r.newer()) {
            val read = withContext(Dispatchers.IO) { rows.map { durationOf(app, it.source) } }
            // the names of the documents added before they were kept, asked
            // while they can still be read
            val names = withContext(Dispatchers.IO) {
                rows.filter { !it.named && it.source.startsWith("content://") }
                    .mapNotNull { row -> documentName(app, Uri.parse(row.source))?.let { NewVideoFile(row.path, it) } }
            }
            if (names.isNotEmpty()) app.onCore { r.nameFiles(names) }
            copyable = rows.zip(read).filter { (row, duration) -> !row.inArchive && duration != null }
                .map { it.first.path }.toSet()
            lost = rows.zip(read).filter { it.second == null }.map { it.first.path }.toSet()
            when (val first = rows.zip(read).firstOrNull { it.second == null }) {
                null -> {
                    durations = read.filterNotNull()
                    app.onCore { r.setDurations(durations.map { it.toULong() }) }
                    player.setMediaItems(rows.map { MediaItem.fromUri(uriOf(it.source)) })
                    player.prepare()
                }
                else -> missing = first.first.name
            }
        }
        refresh()
        seek(start())
    }

    /** What the review shows, read again after a change. */
    private fun refresh() {
        val r = review ?: return
        events = r.events()
        files = r.files()
        alignment = r.alignment()
        firstMs = r.firstMs()
        total = durations.sum()
        selected = selected.coerceIn(0, (events.size - 1).coerceAtLeast(0))
    }

    /** Where the video is, across its files. */
    private fun videoPosition(): Long =
        durations.take(player.currentMediaItemIndex).sum() + player.currentPosition.coerceAtLeast(0)

    private fun tick() {
        val r = review ?: return
        if (durations.isEmpty()) return
        position = videoPosition()
        standing = r.standing(position.toULong())
        reached(position)
    }

    /** The video at `ms`: the event seen chosen; the clip over, the next one
     * played (in sequence) or the video stopped. With the actions picked,
     * the one whose clip is playing stays chosen (the next may start before
     * it ends). */
    private fun reached(ms: Long) {
        val end = clipEnd
        val playingClip = clips != null && end != null
        when {
            end != null && ms >= end -> {
                clipEnd = null
                val next = nextClip()
                when {
                    next != null -> goToEvent(next)
                    nextMatch() != null -> otherMatch(true)
                    else -> player.pause()
                }
            }
            !playingClip -> followVideo(ms)
        }
    }

    /** The event seen is the last whose time the video reached: at its
     * time, not before (going to it, the video starts a little before). */
    private fun followVideo(ms: Long) {
        val r = review ?: return
        val seen = r.current(ms.toULong(), 0L)?.toInt() ?: return
        val offset = { i: Int -> events.getOrNull(i)?.offsetMs }
        val gone = goneTo
        if (gone != null) {
            if ((offset(seen) ?: return) <= gone) return
            goneTo = null
        }
        val sameTime = offset(seen) == offset(selected)
        if (follow && !sameTime && seen != selected) {
            selected = seen
            scrolls++
        }
    }

    private fun nextClip(): Int? = when {
        clips != null && sequence -> review?.nextClip(selected.toUInt(), lead())?.toInt()
        else -> null
    }

    private fun nextMatch(): Int? = clips?.takeIf { sequence }?.let { c -> (at + 1).takeIf { it < c.matches.size } }

    /** How long before an event the video goes to it: in clip mode, the
     * margin chosen before the action; out of it, the lead of the
     * settings. */
    fun lead(): Long = (if (clip || clips != null) margins.beforeS else seconds.leadS).toLong() * 1000

    fun target(i: Int): Long? = review?.target(i.toUInt(), lead())?.toLong()

    /** Where the video starts: a little before the first event of the match
     * once lined up (the warm-up left out), unless the whole video is
     * asked for, to tie the events again, or the first event falls past
     * the end of the video (a video of another day): then its start. */
    private fun start(): Long = when {
        !whole && firstMs != null && firstMs!! <= total -> (firstMs!! - lead()).coerceAtLeast(0)
        else -> 0
    }

    fun seek(ms: Long) {
        val r = review ?: return
        if (durations.isEmpty()) return
        val to = ms.coerceIn(start(), total)
        follow = true
        goneTo = null
        // moved by hand: no clip to stop at
        clipEnd = null
        val at = r.locate(to.toULong())
        player.seekTo(at.file.toInt(), at.fromMs.toLong())
        position = to
    }

    fun step(forward: Boolean) = seek(position + (if (forward) 1 else -1) * seconds.stepS.toLong() * 1000)

    fun playPause() {
        follow = true
        if (player.isPlaying) player.pause() else player.play()
    }

    fun nextSpeed() {
        speed = SPEEDS.firstOrNull { it > speed + 0.01f } ?: SPEEDS.first()
        player.setPlaybackSpeed(speed)
    }

    /** The event `i` chosen, the video a little before it; in clip mode
     * played up to a little after it. */
    fun goToEvent(i: Int) {
        selected = i.coerceIn(0, (events.size - 1).coerceAtLeast(0))
        scrolls++
        val to = target(selected) ?: return
        seek(to)
        goneTo = events.getOrNull(selected)?.offsetMs
        val offset = events.getOrNull(selected)?.offsetMs ?: return
        if (clip) {
            clipEnd = offset.coerceAtLeast(0) + margins.afterS.toLong() * 1000
            player.play()
        }
    }

    /** With the actions picked, where their clips are in the video, for the
     * strip under the bar: the ones overlapping as one, the one of the
     * action chosen playing (`clipSpans` in the core, as on the desktop).
     * Read again when the events, the one chosen or the margins change. */
    val spans: List<ClipSpan>
        get() {
            val r = review ?: return emptyList()
            // the events read again after a change of the sync: these read too
            if (clips == null || events.isEmpty()) return emptyList()
            return r.clipSpans(lead(), margins.afterS.toULong() * 1000u, selected.toUInt())
        }

    /** The strip touched: a clip played from its start (the margin before
     * it), or the video at that point. */
    fun strip(click: StripClick) = when (click) {
        is StripClick.Clip -> goToEvent(click.event.toInt())
        is StripClick.At -> seek(click.ms.toLong())
    }

    /** An event chosen by hand, to tie it: the list stops following. */
    fun choose(i: Int) {
        selected = i
        follow = false
    }

    fun toggleClip() {
        clip = !clip
        clipEnd = null
    }

    fun toggleSequence() {
        sequence = !sequence
    }

    fun toggleWhole() {
        whole = !whole
        if (position < start()) seek(start())
    }

    fun toggleOverlay() = saveMargins(margins.copy(overlay = !margins.overlay))

    fun margin(before: Boolean, by: Int) = saveMargins(
        when (before) {
            true -> margins.copy(beforeS = (margins.beforeS.toInt() + by).coerceAtLeast(0).toUInt())
            false -> margins.copy(afterS = (margins.afterS.toInt() + by).coerceAtLeast(0).toUInt())
        },
    )

    private fun saveMargins(m: ClipMargins) {
        margins = m
        viewModelScope.launch {
            margins = try {
                app.core { it.saveClipMargins(m) }
            } catch (e: MobileException) {
                error = e.reason
                margins
            }
        }
    }

    /** With the actions of a team, the match after (or before) this one,
     * its first action played. */
    fun otherMatch(after: Boolean) {
        val c = clips ?: return
        val next = if (after) at + 1 else at - 1
        if (next !in c.matches.indices) return
        viewModelScope.launch { open(next) }
    }

    /** A change of the profile, saved by the core: the events lined up
     * again. */
    private fun change(files: Boolean = false, action: (VideoReview) -> Unit) {
        val r = review ?: return
        viewModelScope.launch {
            try {
                app.onCore { action(r) }
                if (files) loadFiles() else refresh()
            } catch (e: MobileException) {
                error = e.reason
            }
        }
    }

    fun anchorHere() = change { it.anchorHere(selected.toUInt(), position.toULong()) }.also { whole = false }

    /** The time of the event chosen written: false when it isn't one. */
    suspend fun anchorWritten(text: String): Boolean {
        val r = review ?: return false
        val done = try {
            app.onCore { r.anchorWritten(selected.toUInt(), text) }
        } catch (e: MobileException) {
            error = e.reason
            false
        }
        if (done) {
            whole = false
            refresh()
            goToEvent(selected)
        }
        return done
    }

    /** The event chosen alone where the video is, the others where they
     * are. */
    fun correctHere() = change { it.correctHere(selected.toUInt(), position.toULong()) }

    /** The event chosen back where the sync puts it. */
    fun uncorrect() = change { it.uncorrect(selected.toUInt()) }

    /** Whether a time for the event chosen moves it alone (the video tied
     * to another event) rather than all of them. */
    fun timeOnlyThis(): Boolean = events.getOrNull(selected) != null && review?.timeOnlyThis(selected.toUInt()) == true

    fun writtenTime(): String = review?.writtenTime(selected.toUInt(), position.toULong()).orEmpty()

    fun shift(ms: Long) = change { it.shift(ms) }

    fun automatic() = change { it.automatic() }

    fun chooseCopyAdded(copy: Boolean) {
        copyAdded = copy
        CopyChoice.choose(app, copy)
    }

    /** The files chosen added: at once, or after their copies into the
     * archive when asked for. */
    fun addFiles(context: Context, uris: List<Uri>) {
        if (uris.isEmpty() || copying != null) return
        val copy = copyAdded
        if (!copy) {
            uris.forEach { uri ->
                // kept readable after the phone restarts
                runCatching {
                    context.contentResolver.takePersistableUriPermission(uri, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
                }
                keepWritable(context, uri)
            }
        }
        viewModelScope.launch {
            val new = withContext(Dispatchers.IO) {
                uris.map { NewVideoFile(it.toString(), displayName(context, it), sizeOf(context, it.toString())?.toULong()) }
            }
            told = emptyList()
            when (copy) {
                false -> add(new, emptyList())
                true -> {
                    val there = files.map { it.path }.toSet()
                    // the ones there already are skipped, not copied
                    val wanted = new.filter { it.path !in there }.map { Wanted(it.path, it.name) }
                    val done = copyAll(wanted) ?: return@launch
                    val copied = done.mapNotNull { (file, result) ->
                        (result as? Copied.Done)?.let { file to NewVideoFile(it.path, file.name, it.size.toULong(), it.digest) }
                    }
                    // two of the same content: one copy, added once
                    add(copied.map { it.second }.distinctBy { it.path }, copied.map { it.first })
                    val originals = copied.map { it.first.name }
                    if (originals.isNotEmpty()) told = told + Told.Originals(originals)
                    notCopied(true, done)
                }
            }
        }
    }

    /** The files of the match outside the archive copied into it: the match
     * points to the copies, the video goes on where it was. */
    fun copyFiles() {
        val r = review ?: return
        if (copying != null) return
        val wanted = files.filter { it.path in copyable }.map { Wanted(it.source, it.name) to it.path }
        viewModelScope.launch {
            told = emptyList()
            val done = copyAll(wanted.map { it.first }) ?: return@launch
            val copies = done.mapNotNull { (file, result) ->
                (result as? Copied.Done)?.let { copy ->
                    Triple(wanted.first { it.first == file }.second, copy, file.name)
                }
            }
            if (copies.isNotEmpty()) {
                try {
                    app.onCore { copies.forEach { (path, copy, _) -> r.useCopy(path, copy.path, copy.size.toULong(), copy.digest) } }
                    val at = position
                    loadFiles()
                    seek(at)
                    told = told + Told.Originals(copies.map { it.third })
                } catch (e: MobileException) {
                    error = e.reason
                }
            }
            notCopied(false, done)
        }
    }

    /** The files copied one after the other, up to a cancel; none when
     * there isn't room for all of them, and then nothing starts. */
    private suspend fun copyAll(wanted: List<Wanted>): List<Pair<Wanted, Copied>>? {
        if (wanted.isEmpty()) return emptyList()
        stopCopy = false
        copying = CopyProgress(0, wanted.size, 0)
        try {
            val sizes = withContext(Dispatchers.IO) { wanted.map { it to sizeOf(app, it.source) } }
            // the ones that may be in the archive already left out
            val needed = sizes.sumOf { (file, size) ->
                size?.takeUnless { app.core { c -> c.videoMayReuse(file.name, it.toULong()) } } ?: 0L
            }
            val free = app.freeSpace()
            if (needed > free) {
                told = listOf(Told.NoSpace(needed, free))
                return null
            }
            val done = mutableListOf<Pair<Wanted, Copied>>()
            app.identities.copying {
                for ((i, file) in wanted.withIndex()) {
                    copying = CopyProgress(i, wanted.size, 0)
                    val result = copyIntoArchive(app, file, { stopCopy }) { copying = CopyProgress(i, wanted.size, it) }
                    if (result == Copied.Cancelled) break
                    done += file to result
                }
            }
            return done
        } finally {
            copying = null
        }
    }

    /** Stopped after what's copied: the one being copied left out. */
    fun cancelCopy() {
        stopCopy = true
    }

    private fun notCopied(added: Boolean, done: List<Pair<Wanted, Copied>>) {
        val failed = done.mapNotNull { (file, result) -> (result as? Copied.Failed)?.let { file.name to it.why } }
        if (failed.isNotEmpty()) told = told + Told.NotCopied(added, failed)
    }

    /** The files added, and said which are used by other matches too: under
     * the path saved or, copied, the one of their `originals`. */
    private suspend fun add(new: List<NewVideoFile>, originals: List<Wanted>) {
        val r = review ?: return
        if (new.isEmpty()) return
        val offset = app.clock.offset().totalSeconds
        val names = new.associate { it.path to it.name } + originals.associate { it.source to it.name }
        val match = matchId
        try {
            val shared = app.core { it.sharedVideos(match, names.keys.toList()) }
            app.onCore { r.addFiles(new, offset) }
            app.videosChanged()
            loadFiles()
            if (shared.isNotEmpty()) {
                told = told + Told.UsedBy(shared.map { names.getValue(it.path) to it.users })
            }
        } catch (e: MobileException) {
            error = e.reason
        }
    }

    /** The files of this match that can't be read looked for by name in the
     * folder chosen, then played from where they are. The folder is kept
     * readable only when something is found in it. */
    fun relinkIn(tree: Uri) {
        val r = review ?: return
        val wanted = lost.toList()
        if (wanted.isEmpty() || copying != null) return
        viewModelScope.launch {
            told = emptyList()
            try {
                val candidates = withContext(Dispatchers.IO) { filesOfFolder(app, tree) }
                val outcome = app.onCore { r.relink(wanted, candidates) }
                if (outcome.found > 0u) {
                    // kept readable after the phone restarts
                    runCatching {
                        app.contentResolver.takePersistableUriPermission(tree, android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }
                    keepWritable(app, tree)
                    app.videosChanged()
                    loadFiles()
                }
                told = listOf(Told.Relinked(outcome.found.toInt(), outcome.left))
            } catch (e: MobileException) {
                error = e.reason
            } catch (e: IOException) {
                error = e.localizedMessage ?: e.toString()
            } catch (e: RuntimeException) {
                // what the provider of the folder throws: gone, not readable
                error = e.localizedMessage ?: e.toString()
            }
        }
    }

    fun dismissTold() {
        told = emptyList()
    }

    fun moveFile(index: Int, earlier: Boolean) = change(files = true) { it.moveFile(index.toUInt(), earlier) }

    /** The file taken off the video: of one in the archive, which would stay
     * there unseen, asked first whether to delete it too. */
    fun removeFile(index: Int) {
        val r = review ?: return
        viewModelScope.launch {
            try {
                when (val file = app.onCore { r.removableFile(index.toUInt()) }) {
                    null -> change(files = true) { it.removeFile(index.toUInt()) }
                    else -> removing = index to file
                }
            } catch (e: MobileException) {
                error = e.reason
            }
        }
    }

    /** The answer to what `removing` asks: the file deleted after it left the
     * video, when asked. */
    fun confirmRemoval(delete: Boolean) {
        val r = review ?: return
        val (index, file) = removing ?: return
        removing = null
        viewModelScope.launch {
            try {
                told = emptyList()
                app.onCore { r.removeFile(index.toUInt()) }
                loadFiles()
                if (delete) {
                    val kept = deleteVideos(app, listOf(file))
                    if (kept.isNotEmpty()) told = listOf(Told.NotDeleted(kept))
                }
            } catch (e: MobileException) {
                error = e.reason
            }
        }
    }

    fun keepFile() {
        removing = null
    }

    /** Work that outlives a dialog: saving the video made. */
    fun viewModelScopeLaunch(block: suspend () -> Unit) {
        viewModelScope.launch { block() }
    }

    fun dismissError() {
        error = null
    }
}

/** Where a file of the video is: a `content://`, or a path of the app. */
internal fun uriOf(source: String): Uri = when {
    source.startsWith("content://") -> Uri.parse(source)
    else -> Uri.fromFile(File(source))
}

/** How long the video is, in milliseconds: none when it can't be read. */
internal fun durationOf(context: Context, path: String): Long? = try {
    MediaMetadataRetriever().run {
        try {
            setDataSource(context, uriOf(path))
            extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull()
        } finally {
            release()
        }
    }
} catch (_: RuntimeException) {
    // not found, not readable, not a video
    null
}

/** The name the user sees of a file chosen: it may tell when it starts. */
internal fun displayName(context: Context, uri: Uri): String = documentName(context, uri) ?: uri.lastPathSegment.orEmpty()

/** The name the system tells of a document: none when it can't be asked. */
internal fun documentName(context: Context, uri: Uri): String? = try {
    context.contentResolver.query(uri, arrayOf(android.provider.OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
        if (c.moveToFirst()) c.getString(0) else null
    }
} catch (_: RuntimeException) {
    // gone, or no longer readable
    null
}
