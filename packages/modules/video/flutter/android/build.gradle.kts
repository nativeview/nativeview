import com.android.build.api.dsl.LibraryExtension
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.tasks.KotlinCompile

plugins {
    id("com.android.library")
}

group = "io.github.nativeview"

val nvVideoFlutterLocalDev =
    providers.gradleProperty("nativeviewLocalDev").orNull?.toBoolean() == true

val nvVideoStandaloneGradleTest =
    findProperty("nativeviewStandaloneGradleTest")?.toString()?.toBoolean() == true

val nvVideoFlutterVersion: String = providers.gradleProperty("nativeviewVersion").orNull
    ?.takeIf { it.isNotBlank() }
    ?: run {
        val pubspec = file("../pubspec.yaml")
        val match = if (pubspec.isFile) {
            Regex("""(?m)^version:\s*([^\s#]+)""").find(pubspec.readText())
        } else {
            null
        }
        match?.groupValues?.get(1)?.trim('"', '\'')
            ?: throw GradleException("Failed to resolve nativeview_video_flutter version from ../pubspec.yaml")
    }

version = nvVideoFlutterVersion

val nvVideoFlutterEmbeddingVersion =
    providers.gradleProperty("flutterEmbeddingVersion")
        .getOrElse("1.0.0-5f77625673248ee5846fbcaf5d3e1a3878386fd7")

configure<LibraryExtension> {
    namespace = "io.github.nativeview.video.flutter"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    if (nvVideoFlutterLocalDev) {
        // Compile the capability's Android sources and host-java straight from the repo checkout.
        // Source-set directories (not `variant.sources`) reach every compiler: AGP 9 built-in Kotlin
        // with or without product flavors, and KGP on AGP 8, which never reads `sources.kotlin`.
        sourceSets.getByName("main") {
            kotlin.directories += listOf(
                "../../android/src/main/kotlin",
                "../../../media-fit/android/src/main/kotlin",
            )
            java.directories += listOf(
                "../../android/src/main/java",
                "../../../media-fit/android/src/main/java",
                "../../../../core/host-java/src/main/java",
            )
        }
    }

    testOptions {
        unitTests {
            isReturnDefaultValues = true
            isIncludeAndroidResources = true
            all { test ->
                test.useJUnitPlatform()
                test.testLogging {
                    events("passed", "skipped", "failed")
                    showStandardStreams = false
                }
            }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

if (nvVideoFlutterLocalDev) {
    // Flutter hosts Video via PlatformView rather than nativeview-backend-android's Component binder.
    tasks.withType<KotlinCompile>().configureEach {
        exclude("**/io/github/nativeview/video/Component.kt")
    }
}

dependencies {
    if (!nvVideoFlutterLocalDev) {
        implementation("io.github.nativeview:nativeview-video-android:$nvVideoFlutterVersion")
        implementation("io.github.nativeview:nativeview-media-fit-android:$nvVideoFlutterVersion")
        implementation("io.github.nativeview:nativeview-host-java:$nvVideoFlutterVersion")
    }

    if (nvVideoStandaloneGradleTest) {
        compileOnly("io.flutter:flutter_embedding_debug:$nvVideoFlutterEmbeddingVersion")
        testImplementation("io.flutter:flutter_embedding_debug:$nvVideoFlutterEmbeddingVersion")
    }

    testImplementation("org.junit.jupiter:junit-jupiter:5.14.5")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.14.5")
    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.14.5")
    testImplementation("org.robolectric:robolectric:4.14.1")
}
