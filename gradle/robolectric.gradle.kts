import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.ListProperty
import org.gradle.api.tasks.Input
import org.gradle.api.tasks.Internal
import org.gradle.process.CommandLineArgumentProvider

// The Android runtimes Robolectric runs tests on, resolved by Gradle like any other dependency.
//
// On its own, every test JVM downloads them from Maven Central into `~/.m2` while the tests run: no
// second repository, no retry, and an emptied `~/.m2` or a refused request (HTTP 429) fails tests that
// never started. Here Gradle resolves each pinned jar once into its cache and tells Robolectric where the
// files are. Robolectric then never opens a connection: a runtime missing below fails its tests with
// "no artifacts found".
//
// Applied from `gradle/test-build.gradle.kts`.

// Robolectric 4.14.1 (`DefaultSdkProvider`): a new Robolectric needs new versions here.
val runtimes = mapOf(
    24 to "7.0.0_r1-robolectric-r1",
    27 to "8.1.0-robolectric-4611349",
    28 to "9-robolectric-4913185-2",
    29 to "10-robolectric-5803371",
    30 to "11-robolectric-6757853",
    32 to "12.1-robolectric-8229987",
    33 to "13-robolectric-9030017",
    34 to "14-robolectric-10818077",
    35 to "15-robolectric-12650502", // Tests without `@Config(sdk = …)`.
).values.map { "org.robolectric:android-all-instrumented:$it-i7" }

val writeRobolectricIndex by tasks.registering {
    description = "Writes the robolectric-deps.properties file that maps every runtime to its jar in Gradle's cache."
    // A configuration keeps one version per module, so each runtime has its own.
    val jars = runtimes.associateWith { notation ->
        project.configurations.detachedConfiguration(project.dependencies.create(notation)).apply { isTransitive = false }
    }
    val index = layout.buildDirectory.file("robolectric/robolectric-deps.properties")
    outputs.file(index)
    outputs.upToDateWhen { false } // Cheap, and Gradle may have moved or evicted a jar.
    doLast {
        index.get().asFile.writeText(
            jars.entries.joinToString("\n", postfix = "\n") { (notation, jar) ->
                "${notation.replace(":", "\\:")}=${jar.singleFile.invariantSeparatorsPath}"
            },
        )
    }
}

/** Passes the index to a test JVM. The pinned versions are the test input, not where this machine keeps them. */
abstract class RobolectricIndex : CommandLineArgumentProvider {
    @get:Internal
    abstract val file: RegularFileProperty

    @get:Input
    abstract val runtimes: ListProperty<String>

    override fun asArguments() = listOf("-Drobolectric-deps.properties=${file.get().asFile.path}")
}

subprojects {
    tasks.withType<Test>().configureEach {
        val usesRobolectric = project.configurations.findByName("testImplementation")
            ?.allDependencies?.any { it.group == "org.robolectric" } == true
        if (!usesRobolectric) return@configureEach
        dependsOn(writeRobolectricIndex)
        val provider = project.objects.newInstance(RobolectricIndex::class.java)
        provider.file.set(rootProject.layout.buildDirectory.file("robolectric/robolectric-deps.properties"))
        provider.runtimes.set(runtimes)
        jvmArgumentProviders += provider
    }
}
