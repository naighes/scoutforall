import com.android.build.api.artifact.SingleArtifact
import java.util.Properties
import javax.inject.Inject
import javax.xml.parsers.DocumentBuilderFactory
import org.gradle.process.ExecOperations

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

/** The version of the workspace (`[workspace.package]` of `Cargo.toml`): the
 * app is released with the CLI, the same number and the same tag. */
val workspaceVersion: String = rootProject.layout.projectDirectory.file("../Cargo.toml").asFile.readText()
    .substringAfter("[workspace.package]")
    .let { Regex("""(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"""").find(it) }
    ?.groupValues?.get(1)
    ?: throw GradleException("no version in [workspace.package] of Cargo.toml")

/** Play wants a number that grows with each upload: major, minor and patch
 * in two digits each (0.9.0 is 900, 1.0.0 is 10000). */
val workspaceVersionCode: Int = workspaceVersion.split('.').map { it.toInt() }
    .also { parts -> if (parts.drop(1).any { it > 99 }) throw GradleException("$workspaceVersion: minor and patch must stay below 100") }
    .fold(0) { code, part -> code * 100 + part }

/** A value of the `.env` at the root of the workspace, as `core/build.rs`
 * reads it. */
fun dotEnv(name: String): String? = rootProject.layout.projectDirectory.file("../.env").asFile
    .takeIf { it.exists() }
    ?.readLines()
    ?.map { it.trim() }
    ?.firstOrNull { it.substringBefore('=').trim() == name }
    ?.substringAfter('=', "")?.trim()?.trim('"', '\'')

/** The upload key, never in git: from the environment (the CI) or from
 * local.properties on this machine. Play re-signs the app with the key of
 * the app (Play App Signing): this one only proves who uploaded it. */
val uploadKey: Map<String, String> = run {
    val local = rootProject.layout.projectDirectory.file("local.properties").asFile
        .takeIf { it.exists() }
        ?.let { file -> Properties().apply { file.reader().use { load(it) } } }
    listOf("store.file", "store.password", "key.alias", "key.password")
        .mapNotNull { name ->
            val env = "UPLOAD_" + name.uppercase().replace('.', '_')
            (System.getenv(env) ?: local?.getProperty("upload.$name"))
                ?.trim()?.takeIf { it.isNotEmpty() }?.let { name to it }
        }
        .toMap()
}

android {
    namespace = "io.github.naighes.scout4all"
    compileSdk = 37
    ndkVersion = "30.0.16248370"

    defaultConfig {
        // another one for who publishes their own build, from the environment
        // or the `.env` of the core; the namespace of the code stays
        applicationId = (System.getenv("SCOUT4ALL_APPLICATION_ID") ?: dotEnv("SCOUT4ALL_APPLICATION_ID"))
            ?.trim()?.takeIf { it.isNotEmpty() } ?: "io.github.naighes.scout4all"
        minSdk = 28
        targetSdk = 37
        versionCode = workspaceVersionCode
        versionName = workspaceVersion
        // only the screenshots of Play (androidTest, on a phone)
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // the core is built for these only (see cargoNdk); its symbols go
        // in the bundle, for Play to name the functions of a native crash
        ndk {
            abiFilters += "arm64-v8a"
            debugSymbolLevel = "SYMBOL_TABLE"
        }
    }

    signingConfigs {
        if (uploadKey.size == 4) {
            create("upload") {
                storeFile = file(uploadKey.getValue("store.file"))
                storePassword = uploadKey.getValue("store.password")
                keyAlias = uploadKey.getValue("key.alias")
                keyPassword = uploadKey.getValue("key.password")
            }
        }
    }

    buildTypes {
        release {
            // R8: JNA and the bindings of UniFFI keep their names
            // (proguard-rules.pro), or the release crashes where the debug
            // doesn't
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            // without the upload key, the debug one: the release installs
            // over the debug on a phone, keeping its data, and Play refuses it
            signingConfig = signingConfigs.findByName("upload") ?: signingConfigs.getByName("debug")
        }
    }

    buildFeatures { compose = true }

    // the screens on the JVM, with Robolectric: no emulator
    testOptions { unitTests.isIncludeAndroidResources = true }
    // the DataVolley file of the import tests, shared with the core
    sourceSets["test"].resources.srcDir("../../core/src/tests/fixtures")
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2026.09.00"))
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.compose.material3:material3")
    // no longer in the BOM: Add, Edit, ArrowBack
    implementation("androidx.compose.material:material-icons-core:1.7.8")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.core:core-splashscreen:1.2.0")
    implementation("androidx.navigation:navigation-compose:2.10.2")
    // sends the statistics in the background, when there's a network
    implementation("androidx.work:work-runtime-ktx:2.12.0")
    // the bindings generated by UniFFI call the core through JNA
    implementation("net.java.dev.jna:jna:5.19.1@aar")
    // the video of a match: played (decoded by the phone, its sound too)
    // and its actions made a video to share
    implementation("androidx.media3:media3-exoplayer:1.11.1")
    implementation("androidx.media3:media3-ui:1.11.1")
    implementation("androidx.media3:media3-transformer:1.11.1")
    implementation("androidx.media3:media3-effect:1.11.1")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.17")
    testImplementation("androidx.test:core-ktx:1.7.0")
    // the one of ui-test is too old for the SDK 37 of Robolectric
    testImplementation("androidx.test.espresso:espresso-core:3.7.0")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    // the activity of createComposeRule
    debugImplementation("androidx.compose.ui:ui-test-manifest")
    // JNA with the native part of this machine: the tests call the real core
    testImplementation("net.java.dev.jna:jna:5.19.1")
    testImplementation("androidx.work:work-testing:2.12.0")
    // the screenshots of Play, taken on a phone by
    // scripts/generate_phone_screenshots.py: the real app, the real core
    androidTestImplementation(platform("androidx.compose:compose-bom:2026.09.00"))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
}

// The core is the Rust crate `mobile` of the workspace, two folders up: cargo
// builds it for Android (cargo-ndk) and for this machine, where UniFFI reads
// the API to generate the Kotlin bindings (the Android build is stripped).
// Cargo knows what changed: the tasks always run it.

/** A cargo command in the workspace, with `~/.cargo/bin` on the path: the
 * IDE doesn't get the one of the shell. */
abstract class CargoTask : DefaultTask() {
    @get:Inject abstract val exec: ExecOperations
    @get:Internal abstract val workspace: DirectoryProperty
    // only to build for Android: the tests run without the NDK
    @get:Internal @get:Optional abstract val ndk: DirectoryProperty
    @get:OutputDirectory abstract val outputDir: DirectoryProperty

    init {
        outputs.upToDateWhen { false }
    }

    protected fun cargo(vararg args: String, env: Map<String, String> = emptyMap()) {
        val bin = File(System.getProperty("user.home"), ".cargo/bin")
        exec.exec {
            workingDir = workspace.get().asFile
            environment("PATH", "${bin.path}${File.pathSeparator}${System.getenv("PATH")}")
            ndk.orNull?.let { environment("ANDROID_NDK_HOME", it.asFile.path) }
            environment(env)
            commandLine(listOf(File(bin, "cargo").takeIf { it.exists() }?.path ?: "cargo") + args)
        }
    }
}

/** The core for Android (the `mobile` profile: a panic unwinds), in the
 * layout of `jniLibs`, with the URL of the
 * upload API built in (the core reads it with `option_env!`, as the CLI):
 * without it the app sends no statistics. */
abstract class CargoNdk : CargoTask() {
    @get:Internal abstract val uploadUrl: Property<String>

    @TaskAction
    fun build() {
        val out = outputDir.get().asFile
        val env = uploadUrl.orNull?.let { mapOf("ANALYTICS_UPLOAD_URL" to it) }.orEmpty()
        if (env.isEmpty()) logger.warn("no ANALYTICS_UPLOAD_URL: this build sends no statistics")
        cargo("ndk", "-t", "arm64-v8a", "--platform", "28", "-o", out.path,
            "build", "-p", "scout4all-mobile", "--profile", "mobile", env = env)
    }
}

/** The Kotlin bindings of the core. */
abstract class UniffiBindgen : CargoTask() {
    @TaskAction
    fun generate() {
        val os = System.getProperty("os.name").lowercase()
        val library = when {
            os.contains("mac") -> "libscout4all_mobile.dylib"
            os.contains("windows") -> "scout4all_mobile.dll"
            else -> "libscout4all_mobile.so"
        }
        val out = outputDir.get().asFile
        out.deleteRecursively()
        cargo("build", "-p", "scout4all-mobile", "--features", "bindgen")
        cargo("run", "-p", "scout4all-mobile", "--features", "bindgen", "--bin", "uniffi-bindgen",
            "--", "generate", "--library", "target/debug/$library",
            "--language", "kotlin", "--out-dir", out.path, "--no-format")
    }
}

val workspaceDir = rootProject.layout.projectDirectory.dir("..")

val cargoNdk = tasks.register<CargoNdk>("cargoNdk") {
    workspace.set(workspaceDir)
    ndk.set(androidComponents.sdkComponents.ndkDirectory)
    outputDir.set(layout.buildDirectory.dir("generated/rust/jniLibs"))
    // as the CI of the CLI: from the environment, or from local.properties
    // (not in git) on this machine
    uploadUrl.set(
        providers.environmentVariable("ANALYTICS_UPLOAD_URL").orElse(
            providers.fileContents(rootProject.layout.projectDirectory.file("local.properties")).asText.map { text ->
                Properties().apply { load(text.reader()) }.getProperty("analytics.upload.url").orEmpty()
            },
        ).map { it.trim() }.filter { it.isNotEmpty() },
    )
}

val uniffiBindgen = tasks.register<UniffiBindgen>("uniffiBindgen") {
    workspace.set(workspaceDir)
    outputDir.set(layout.buildDirectory.dir("generated/uniffi/kotlin"))
}

/** The permissions of the merged manifest, the ones of the libraries too,
 * are the ones of `permissions.txt`: a new one is a choice (the terms,
 * DATA-PRIVACY, the data safety of Play), not a side effect. */
abstract class VerifyPermissions : DefaultTask() {
    @get:Input abstract val applicationId: Property<String>
    @get:InputFile abstract val manifest: RegularFileProperty
    @get:InputFile abstract val allowed: RegularFileProperty
    @get:OutputFile abstract val checked: RegularFileProperty

    @TaskAction
    fun verify() {
        val document = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(manifest.get().asFile)
        val declared = listOf("uses-permission", "uses-permission-sdk-23")
            .flatMap { tag ->
                val nodes = document.getElementsByTagName(tag)
                (0 until nodes.length).map { (nodes.item(it) as org.w3c.dom.Element).getAttribute("android:name") }
            }
            .toSortedSet()
        val listed = allowed.get().asFile.readLines()
            .map { it.substringBefore('#').trim() }
            .map { it.replace("\${applicationId}", applicationId.get()) }
            .filter { it.isNotEmpty() }
            .toSortedSet()
        val added = declared - listed
        val removed = listed - declared
        if (added.isNotEmpty() || removed.isNotEmpty()) {
            throw GradleException(
                "the permissions of the app changed: new $added, gone $removed. " +
                    "Update app/permissions.txt, and the terms, DATA-PRIVACY and the data safety of Play when needed",
            )
        }
        checked.get().asFile.writeText(declared.joinToString("\n"))
    }
}

if (uploadKey.isNotEmpty() && uploadKey.size < 4) {
    throw GradleException("the upload key needs store.file, store.password, key.alias and key.password: got ${uploadKey.keys}")
}

// The tests call the core built for this machine, by uniffiBindgen.
tasks.withType<Test>().configureEach {
    dependsOn(uniffiBindgen)
    systemProperty("jna.library.path", workspaceDir.dir("target/debug").asFile.path)
    // the core has a server that takes the statistics, at an address where
    // nothing listens, whatever the environment it was built in: the
    // `server_addons::NOWHERE` of the core
    environment("ANALYTICS_UPLOAD_URL", "http://127.0.0.1:9/sign")
    // `-Pshots=<folder>`: the layout tests save the screens there
    systemProperty("shots", providers.gradleProperty("shots").getOrElse(""))
    // Robolectric reaches into the file descriptors of the JDK
    jvmArgs("--add-exports=java.base/jdk.internal.access=ALL-UNNAMED", "--enable-native-access=ALL-UNNAMED")
    // a failure tells its message in the log: the CI keeps no report
    testLogging {
        events("failed")
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
    }
}

// One JVM per SDK of robolectric.properties. Robolectric runs each SDK in
// its own classloader, but the native core and the vtables of its foreign
// callbacks (the Clock) are one per process: with two SDKs in one JVM the
// calls of a sandbox land in the objects of the other, and tests fail at
// random. testDebugUnitTest only runs these tasks, passing its --tests on.
val robolectricSdks = file("src/test/resources/robolectric.properties").readLines()
    .firstOrNull { it.startsWith("sdk=") }
    ?.substringAfter('=')?.split(',')?.map { it.trim() }?.filter { it.isNotEmpty() }
    .orEmpty()
if (robolectricSdks.isEmpty()) {
    throw GradleException("no sdk= in src/test/resources/robolectric.properties")
}
afterEvaluate {
    val all = tasks.named<Test>("testDebugUnitTest")
    val perSdk = robolectricSdks.map { sdk ->
        tasks.register<Test>("testDebugUnitTestSdk$sdk") {
            group = "verification"
            description = "The unit tests of debug on the SDK $sdk of Robolectric, in a JVM of their own."
            val base = all.get()
            testClassesDirs = base.testClassesDirs
            classpath = base.classpath
            javaLauncher.set(base.javaLauncher)
            // what AGP gives its own task (--add-opens java.io, headless):
            // Robolectric needs it to close the file descriptors
            jvmArgs = (jvmArgs.orEmpty() + base.jvmArgs.orEmpty()).distinct()
            jvmArgumentProviders.addAll(base.jvmArgumentProviders)
            systemProperties(base.systemProperties)
            systemProperty("robolectric.enabledSdks", sdk)
            reports.html.outputLocation.set(layout.buildDirectory.dir("reports/tests/testDebugUnitTest/sdk$sdk"))
            reports.junitXml.outputLocation.set(layout.buildDirectory.dir("test-results/testDebugUnitTest/sdk$sdk"))
            binaryResultsDirectory.set(layout.buildDirectory.dir("test-results/testDebugUnitTest/sdk$sdk/binary"))
        }
    }
    // the --tests of testDebugUnitTest, known once the command line is read:
    // set before the up-to-date check, so another filter runs again. The
    // patterns of --tests are only in the internal DefaultTestFilter: a
    // Gradle that changes it breaks the build here, loudly
    gradle.taskGraph.whenReady {
        val asked = all.get().filter as org.gradle.api.internal.tasks.testing.filter.DefaultTestFilter
        // a JVM of an SDK without an argument of the task of AGP fails
        // tests far from the cause (the --add-opens of java.io did)
        val expected = all.get().allJvmArgs
        perSdk.forEach { task ->
            val missing = expected - task.get().allJvmArgs.toSet()
            if (missing.isNotEmpty()) {
                throw GradleException("${task.name} lacks the JVM arguments $missing of testDebugUnitTest")
            }
        }
        perSdk.forEach { task ->
            task.get().filter.apply {
                (asked.includePatterns + asked.commandLineIncludePatterns).forEach { includeTestsMatching(it) }
                asked.excludePatterns.forEach { excludeTestsMatching(it) }
                isFailOnNoMatchingTests = asked.isFailOnNoMatchingTests
            }
        }
    }
    all.configure {
        dependsOn(perSdk)
        onlyIf("the tests run per SDK, in testDebugUnitTestSdk*") { false }
    }
}

androidComponents {
    onVariants { variant ->
        variant.sources.jniLibs?.addGeneratedSourceDirectory(cargoNdk, CargoTask::outputDir)
        variant.sources.kotlin?.addGeneratedSourceDirectory(uniffiBindgen, CargoTask::outputDir)
        val name = variant.name.replaceFirstChar { it.uppercase() }
        val verify = tasks.register<VerifyPermissions>("verify${name}Permissions") {
            manifest.set(variant.artifacts.get(SingleArtifact.MERGED_MANIFEST))
            allowed.set(layout.projectDirectory.file("permissions.txt"))
            applicationId.set(variant.applicationId)
            checked.set(layout.buildDirectory.file("permissions/${variant.name}.txt"))
        }
        // before any apk or bundle, installed or published
        tasks.matching { it.name == "package$name" || it.name == "bundle$name" }
            .configureEach { dependsOn(verify) }
    }
}
