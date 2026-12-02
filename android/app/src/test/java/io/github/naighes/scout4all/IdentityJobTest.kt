package io.github.naighes.scout4all

import android.net.Uri
import io.github.naighes.scout4all.core.MatchSide
import io.github.naighes.scout4all.core.NewVideoFile
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

private const val AUTHORITY = "videos.test"
private const val A_VIDEO = "3dbe53a2de431feaea25139a6ea5eb705629d3fb419181298046d78d55acb055"

/** The identity of the videos read in the background (000, step 8). */
@RunWith(RobolectricTestRunner::class)
class IdentityJobTest {
    private val document = Uri.parse("content://$AUTHORITY/1").toString()

    @Before
    fun aDocument() {
        DocumentsOfTest.file = File(app.cacheDir, "original.mp4").apply { writeText("a video") }
        DocumentsOfTest.onOpen = {}
        Robolectric.setupContentProvider(DocumentsOfTest::class.java, AUTHORITY)
        (app as TestApplication).identifying = true
    }

    private fun aMatch(vararg files: NewVideoFile): Pair<String, String> {
        val team = saveNationalTeam()
        val match = startFirstSet(team)
        core { c -> c.videoReview(team, match, MatchSide.A, null).addFiles(files.toList(), 7200) }
        return team to match
    }

    private fun identities(team: String, match: String): List<Pair<ULong?, String?>> {
        var found = emptyList<Pair<ULong?, String?>>()
        core { c -> found = c.videoReview(team, match, MatchSide.A, null).files().map { it.size to it.sha256 } }
        return found
    }

    /** Runs the job to its end (it is on a thread of its own). */
    private fun untilIdle() {
        app.identifyVideos()
        Thread.sleep(50)
        // 20 seconds at most, counted in waits: no reading of the time
        repeat(1000) { if (!app.identities.idle()) Thread.sleep(20) }
        assertTrue(app.identities.idle())
    }

    /** A document is read by the app, a file of the archive by the core:
     * both get their size and digest. */
    @Test
    fun theDocumentsAndTheFilesAreIdentified() {
        val inside = File(app.filesDir, "inside.mp4").apply { writeText("a video") }
        val (team, match) = aMatch(NewVideoFile(document, "d.mp4"), NewVideoFile(inside.path, "inside.mp4"))
        // read on a thread of its own at the lowest priority, not one of the
        // shared pool lowered
        var reader: Pair<String, Int>? = null
        DocumentsOfTest.onOpen = { reader = Thread.currentThread().let { it.name.substringBefore(" @") to it.priority } }
        untilIdle()
        assertEquals(listOf<Pair<ULong?, String?>>(7UL to A_VIDEO, 7UL to A_VIDEO), identities(team, match))
        assertEquals("identity" to Thread.MIN_PRIORITY, reader)
        app.stopIdentifying()
    }

    /** A document that changed while it was read is left as it was. */
    @Test
    fun aDocumentChangedWhileReadIsNotSaved() {
        val (team, match) = aMatch(NewVideoFile(document, "d.mp4"))
        DocumentsOfTest.onOpen = { DocumentsOfTest.file.writeText("another, longer video") }
        untilIdle()
        assertEquals(listOf<Pair<ULong?, String?>>(null to null), identities(team, match).map { null to it.second })
        app.stopIdentifying()
    }

    /** A document of another size than the one saved is another file: not
     * read, nor again and again; the job goes on to the next one and ends. */
    @Test
    fun aDocumentOfAnotherSizeIsNotRead() {
        val inside = File(app.filesDir, "inside.mp4").apply { writeText("a video") }
        val (team, match) = aMatch(
            NewVideoFile(document, "d.mp4", size = 99UL),
            NewVideoFile(inside.path, "inside.mp4"),
        )
        var opened = 0
        DocumentsOfTest.onOpen = { opened++ }
        untilIdle()
        assertEquals(0, opened)
        assertEquals(listOf<Pair<ULong?, String?>>(99UL to null, 7UL to A_VIDEO), identities(team, match))
        app.stopIdentifying()
    }

    /** A provider that throws what it shouldn't (it happens) doesn't bring
     * the app down: the document is left out, told in the journal, and the
     * job goes on to the next. */
    @Test
    fun anUnexpectedFailureOfAProviderIsLeftOut() {
        val other = Uri.parse("content://$AUTHORITY/2").toString()
        val (team, match) = aMatch(NewVideoFile(document, "d.mp4"), NewVideoFile(other, "e.mp4"))
        var opened = 0
        DocumentsOfTest.onOpen = { if (opened++ == 0) throw IllegalArgumentException("not a document of mine") }
        untilIdle()
        assertEquals(listOf<String?>(null, A_VIDEO), identities(team, match).map { it.second })
        assertTrue(app.journal.lines().any { "not a document of mine" in it })
        app.stopIdentifying()
    }

    /** While a copy runs nothing is read, even when a video plays and stops
     * meanwhile; once it ends, the job goes on. */
    @Test
    fun nothingIsReadWhileACopyRuns() {
        val (team, match) = aMatch(NewVideoFile(document, "d.mp4"))
        var opened = 0
        DocumentsOfTest.onOpen = { opened++ }
        val started = CompletableDeferred<Unit>()
        val copied = CompletableDeferred<Unit>()
        val copy = CoroutineScope(Dispatchers.IO).launch {
            app.identities.copying {
                started.complete(Unit)
                copied.await()
            }
        }
        runBlocking { started.await() }
        app.identities.playing(true)
        app.identities.playing(false)
        app.identifyVideos()
        Thread.sleep(300)
        assertEquals(0, opened)
        assertEquals(listOf<String?>(null), identities(team, match).map { it.second })

        copied.complete(Unit)
        runBlocking { copy.join() }
        untilIdle()
        assertEquals(listOf<Pair<ULong?, String?>>(7UL to A_VIDEO), identities(team, match))
        app.stopIdentifying()
    }

    /** The video screen makes the job wait while its video plays, and lets
     * it go when it stops. */
    @Test
    fun theJobWaitsWhileAVideoPlays() {
        val (team, match) = aMatch(NewVideoFile(document, "d.mp4"))
        val model = VideoModel(app, VideoRequest.Match(team, match))
        assertTrue(!app.identities.waits())
        model.playingChanged(true)
        assertTrue(app.identities.waits())
        model.playingChanged(false)
        assertTrue(!app.identities.waits())
        model.player.release()
    }

    /** Stopped (the app left the screen): nothing is read, nothing saved. */
    @Test
    fun nothingIsReadOnceStopped() {
        val (team, match) = aMatch(NewVideoFile(document, "d.mp4"))
        var opened = 0
        DocumentsOfTest.onOpen = { opened++ }
        app.stopIdentifying()
        app.videosChanged()
        Thread.sleep(300)
        assertEquals(0, opened)
        assertEquals(listOf<String?>(null), identities(team, match).map { it.second })
    }
}
