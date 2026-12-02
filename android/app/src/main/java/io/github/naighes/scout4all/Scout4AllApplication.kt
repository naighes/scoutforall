package io.github.naighes.scout4all

import android.app.Application
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.os.ParcelFileDescriptor
import android.system.ErrnoException
import android.system.Os
import android.telephony.TelephonyManager
import io.github.naighes.scout4all.core.Clock
import io.github.naighes.scout4all.core.InternalException
import io.github.naighes.scout4all.core.MobileException
import io.github.naighes.scout4all.core.ProjectLinks
import io.github.naighes.scout4all.core.Scout4All
import io.github.naighes.scout4all.core.projectLinks
import io.github.naighes.scout4all.core.startLog as startCoreLog
import java.io.File
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext

/** Holds the core, one for the whole app. */
open class Scout4AllApplication : Application() {
    /** The video of a match is on screen: a phone turns there, and the
     * activity made again as it turns mustn't put it upright. */
    var turning = false

    /** What time it is, for the app and the core alike. */
    open val clock: Clock get() = SystemClock

    /** The addresses the core was built with, each empty without one. */
    open val links: ProjectLinks by lazy { projectLinks() }

    // the language chosen for the app, from the activity
    @Volatile private var language: String = Locale.getDefault().language

    // the same layout as ~/.scout4all, in the sandbox of the app: the
    // database, and the folders of a version before it, moved into it now
    // (a copy of them beside, in scout4all-backup-<day>.zip)
    private val lazyCore = lazy {
        val dataDir = File(filesDir, "scout4all").apply { mkdirs() }
        startLog(dataDir.path)
        openCore(dataDir.path, language, AskingClock { clock }).also {
            mutableStartupNotice.value = it.startupNotice()
            addExampleTeam(it)
        }
    }

    private val mutableStartupNotice = MutableStateFlow<String?>(null)
    /** What the start has to tell: the data of a version before not all
     * moved into the database, or why not; until read. */
    val startupNotice: StateFlow<String?> = mutableStartupNotice

    /** The notice of the start read: not shown again. */
    fun forgetStartupNotice() {
        mutableStartupNotice.value = null
    }

    /** The bytes left where the archives are. */
    open fun freeSpace(): Long = filesDir.usableSpace

    /** The bytes left on the disk of an open file, as in a folder chosen by
     * the user; none when it isn't on one (a pipe, a virtual file). */
    open fun freeSpaceOf(file: ParcelFileDescriptor): Long? = try {
        Os.fstatvfs(file.fileDescriptor).takeIf { it.f_blocks > 0 }?.let { it.f_bavail * it.f_frsize }
    } catch (_: ErrnoException) {
        null
    }

    /** The core on the data of `dataDir`, with the server the app was built
     * with. */
    protected open fun openCore(dataDir: String, language: String, clock: Clock): Scout4All =
        Scout4All.withClock(dataDir, language, clock)

    /** The log of the core, one for the process, at the time of the app's clock. */
    protected open fun startLog(dataDir: String) = startCoreLog(dataDir, AskingClock { clock })

    /** A new installation starts with the example team, before the teams
     * are listed; without it the app works all the same. Then, once, the
     * country of a new team, from the phone: after the example team, which
     * tells a new installation by its missing config.json. */
    protected open fun addExampleTeam(core: Scout4All) {
        try {
            core.addExampleTeamIfNew()
            core.guessDefaultCountry(countryHints())
        } catch (_: MobileException) {
        }
    }

    /** Where the phone is, best first: the country of the SIM, of the
     * network, of the locale. No permission needed; empty when unknown. */
    internal fun countryHints(): List<String> {
        val telephony = getSystemService(Context.TELEPHONY_SERVICE) as? TelephonyManager
        return listOf(
            telephony?.simCountryIso.orEmpty(),
            telephony?.networkCountryIso.orEmpty(),
            Locale.getDefault().toLanguageTag(),
        )
    }
    private val core: Scout4All by lazyCore

    /** The DataVolley file being imported, if any: gone with the process. */
    @Volatile var dvw: DvwOpened? = null

    /** What was done last, for a report. */
    val journal = Journal()

    val crashes by lazy { Crashes(filesDir) }

    private val mutableCrashed = MutableStateFlow<String?>(null)
    /** The report of a crash of the last time, until sent or not. */
    val crashed: StateFlow<String?> = mutableCrashed

    override fun onCreate() {
        super.onCreate()
        mutableCrashed.value = crashes.last()
        catchCrashes()
        // what wasn't sent last time (no network, the app closed)
        sendUploads()
    }

    /** A crash written for the next start: the whole process. */
    protected open fun catchCrashes() = crashes.catchAll(journal, ::device)

    /** The report of the last crash, sent or not: not offered again. */
    fun forgetCrash() {
        crashes.forget()
        mutableCrashed.value = null
    }

    /** The core follows the language of the app: the activity starts again
     * when the user changes it, the process may stay. Setting it doesn't
     * block, it can be called on the main thread. */
    fun followLanguage(language: String) {
        this.language = language
        if (lazyCore.isInitialized()) lazyCore.value.setLanguage(language)
    }

    /** Where the core is called: it blocks. */
    protected open val coreDispatcher: CoroutineDispatcher get() = Dispatchers.IO

    /** Calls the core off the main thread: it blocks. */
    suspend fun <T> core(call: (Scout4All) -> T): T = onCore { call(core) }

    /** Calls the core on `dispatcher`, whatever `coreDispatcher` is: for a
     * call that reads a file for long (the job of the identity, on its own
     * thread), which mustn't hold the thread the tests run the core on. */
    internal suspend fun <T> coreOn(dispatcher: CoroutineDispatcher, call: (Scout4All) -> T): T = withContext(dispatcher) {
        try {
            call(core)
        } catch (e: InternalException) {
            mutablePanic.value = e.message.orEmpty()
            throw CorePanic(e)
        }
    }

    /** Whether the files of the videos are read in the background: not in
     * the tests that don't look at it. */
    protected open val identifiesVideos: Boolean get() = true

    /** The job that saves the identity of the files of the videos. */
    internal val identities by lazy { IdentityJob(this) }

    /** The app is on screen: the job looks for the files to read. */
    fun identifyVideos() {
        if (identifiesVideos) identities.start()
    }

    /** Something that adds files to the videos happened: the job looks again. */
    fun videosChanged() {
        if (identifiesVideos) identities.kick()
    }

    /** The app left the screen: the job stops reading. */
    fun stopIdentifying() {
        if (identifiesVideos) identities.stop()
    }

    private val mutablePanic = MutableStateFlow<String?>(null)
    /** What a panic of the core said: its state may be broken, the app
     * starts again. */
    val panic: StateFlow<String?> = mutablePanic

    /** Calls what the core made (a scouting) where the core is called. A
     * panic of the core (UniFFI turns it into an exception) stops the
     * caller, as cancelled, and shows. */
    suspend fun <T> onCore(call: () -> T): T = withContext(coreDispatcher) {
        try {
            call()
        } catch (e: InternalException) {
            mutablePanic.value = e.message.orEmpty()
            throw CorePanic(e)
        }
    }

    /** A new process, from the teams: the core reads again what's saved. */
    open fun startAgain() {
        startActivity(Intent.makeRestartActivityTask(ComponentName(this, MainActivity::class.java)))
        Runtime.getRuntime().exit(0)
    }
}

/** A panic of the core: what called it stops, the app says so. */
class CorePanic(cause: InternalException) : CancellationException(cause.message) {
    init {
        initCause(cause)
    }
}

/** What the core says went wrong, for the user: a sentence, with the
 * capital letter the messages of the core leave to the app. */
val MobileException.reason: String
    get() = when (this) {
        is MobileException.Failed -> reason
        is MobileException.InvalidArchiveName -> reason
        is MobileException.InvalidTeam -> reason
        is MobileException.InvalidPlayer -> reason
        is MobileException.InvalidMatch -> reason
        is MobileException.InvalidCompetition -> reason
        is MobileException.Scouting -> reason
        is MobileException.Namesake -> reason
        is MobileException.InvalidTraining -> reason
        is MobileException.Overlap -> reason
        is MobileException.ChildrenOutside -> reason
        is MobileException.NoFace -> reason
        is MobileException.ManyFaces -> reason
        // told by the copy of a video in the words of its own (`copyIntoArchive`)
        is MobileException.CopyNoSpace, is MobileException.CopyCancelled, is MobileException.CopyDiffers -> message.orEmpty()
    }.replaceFirstChar { it.titlecase(Locale.getDefault()) }
