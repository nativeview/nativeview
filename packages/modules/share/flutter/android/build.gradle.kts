import com.android.build.api.dsl.LibraryExtension
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
}

group = "io.github.nativeview"

val nvShareFlutterLocalDev =
    providers.gradleProperty("nativeviewLocalDev").orNull?.toBoolean() == true

val nvShareStandaloneGradleTest =
    findProperty("nativeviewStandaloneGradleTest")?.toString()?.toBoolean() == true

val nvShareFlutterVersion: String = providers.gradleProperty("nativeviewVersion").orNull
    ?.takeIf { it.isNotBlank() }
    ?: run {
        val pubspec = file("../pubspec.yaml")
        val match = if (pubspec.isFile) {
            Regex("""(?m)^version:\s*([^\s#]+)""").find(pubspec.readText())
        } else {
            null
        }
        match?.groupValues?.get(1)?.trim('"', '\'')
            ?: throw GradleException("Failed to resolve nativeview_share_flutter version from ../pubspec.yaml")
    }

version = nvShareFlutterVersion

val nvShareFlutterEmbeddingVersion =
    providers.gradleProperty("flutterEmbeddingVersion")
        .getOrElse("1.0.0-5f77625673248ee5846fbcaf5d3e1a3878386fd7")

configure<LibraryExtension> {
    namespace = "io.github.nativeview.share.flutter"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    if (nvShareFlutterLocalDev) {
        // Compile the capability's Android sources and host-java straight from the repo checkout.
        // Source-set directories (not `variant.sources`) reach every compiler: AGP 9 built-in Kotlin
        // with or without product flavors, and KGP on AGP 8, which never reads `sources.kotlin`.
        sourceSets.getByName("main") {
            kotlin.directories += "../../android/src/main/kotlin"
            java.directories += listOf(
                "../../android/src/main/java",
                "../../../../core/host-java/src/main/java",
            )
            // The compiled-in host's ACTION_SEND / ACTION_SEND_MULTIPLE `<queries>`.
            manifest.srcFile("../../android/src/main/AndroidManifest.xml")
        }
    }

    testOptions {
        unitTests {
            isReturnDefaultValues = true
            isIncludeAndroidResources = true
            all { test ->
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

dependencies {
    if (!nvShareFlutterLocalDev) {
        implementation("io.github.nativeview:nativeview-share-android:$nvShareFlutterVersion")
        implementation("io.github.nativeview:nativeview-host-java:$nvShareFlutterVersion")
    }

    if (nvShareStandaloneGradleTest) {
        compileOnly("io.flutter:flutter_embedding_debug:$nvShareFlutterEmbeddingVersion")
        testImplementation("io.flutter:flutter_embedding_debug:$nvShareFlutterEmbeddingVersion")
    }

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.14.1")
}
