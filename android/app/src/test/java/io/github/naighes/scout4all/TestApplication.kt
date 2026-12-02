package io.github.naighes.scout4all

import android.os.ParcelFileDescriptor
import androidx.core.content.FileProvider
import androidx.work.testing.WorkManagerTestInitHelper
import io.github.naighes.scout4all.core.Clock
import io.github.naighes.scout4all.core.ProjectLinks
import io.github.naighes.scout4all.core.Scout4All
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import org.robolectric.util.ReflectionHelpers
import java.time.Instant
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset

/** The app, with a WorkManager that sends nothing: Robolectric creates the
 * app before the provider that would set it up. The core is called on the
 * main thread: in the tests of Compose a screen goes on where the core
 * answered, not on the main thread as on a phone, and a state written from
 * there may never show. Starting again only counts: the JVM of the tests
 * stays. Without the example team: the tests start from the data they
 * write. Without the log of the core: it is one for the JVM, each test
 * would move it into its own data. */
open class TestApplication : Scout4AllApplication() {
    // never the system's: a test may stop it (the core asks this one too)
    override var clock: Clock = TestClock()

    override val coreDispatcher: CoroutineDispatcher get() = Dispatchers.Main.immediate

    var startedAgain = 0

    /** the bytes a test says are left; those of the disk otherwise */
    var free: Long? = null

    override fun freeSpace(): Long = free ?: super.freeSpace()

    /** the bytes a test says are left in the folder chosen: not told
     * otherwise */
    var freeInFolder: Long? = null

    override fun freeSpaceOf(file: ParcelFileDescriptor): Long? = freeInFolder

    // whatever the core of the tests was built with
    override val links: ProjectLinks
        get() = ProjectLinks("https://example.org/scout", "https://example.org/privacy/", "help@example.org")

    override fun addExampleTeam(core: Scout4All) {}

    /** the job of the identity runs only in the tests that ask for it */
    var identifying = false

    override val identifiesVideos: Boolean get() = identifying

    override fun startLog(dataDir: String) {}

    // a handler of every thread would outlive the test
    override fun catchCrashes() {}

    override fun startAgain() {
        startedAgain++
    }

    override fun onCreate() {
        // FileProvider keeps the folders of the first file shared, in a
        // static: Robolectric keeps it across the tests, each with folders
        // of its own
        ReflectionHelpers.getStaticField<MutableMap<String, *>>(FileProvider::class.java, "sCache").clear()
        WorkManagerTestInitHelper.initializeTestWorkManager(this)
        super.onCreate()
    }
}

/** The app built with nothing: no server, no address. */
class BareApplication : TestApplication() {
    override val links: ProjectLinks get() = ProjectLinks("", "", "")

    override fun openCore(dataDir: String, language: String, clock: Clock): Scout4All =
        Scout4All.withoutServer(dataDir, language, clock)
}

/** Where the clock of the tests starts: noon of a Thursday, the same day as
 * the one of the Rust tests. */
val TEST_START: LocalDateTime = LocalDateTime.of(2026, 11, 26, 12, 0)

/** The clock of the tests: from [start] on the wall of the zone the tests
 * run in, going on as a stopwatch. The day never changes under a test
 * (whatever day it is run), and two moments still come one after another. */
class TestClock(start: LocalDateTime = TEST_START) : Clock {
    private val zone = ZoneId.systemDefault()
    private val from = start.atZone(zone).toInstant()
    private val started = System.nanoTime()

    override fun utcNow(): Instant = from.plusNanos(System.nanoTime() - started)

    override fun now(): LocalDateTime = LocalDateTime.ofInstant(utcNow(), zone)
}

/** Today for a test: the day of the clock of the app, never the system's. */
fun testDay(): LocalDate = app.clock.today()

/** A clock stopped at `now` on the wall, `offset` from UTC. */
class FixedClock(private val now: LocalDateTime, private val offset: ZoneOffset) : Clock {
    override fun now(): LocalDateTime = now

    override fun utcNow(): Instant = now.toInstant(offset)
}
