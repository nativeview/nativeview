plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"

val nvShareFlutterLocalDev =
    findProperty("nativeviewLocalDev")?.toString()?.toBoolean() == true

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

android {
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

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        buildConfig = false
    }

    sourceSets {
        getByName("main") {
            if (nvShareFlutterLocalDev) {
                java.srcDirs(
                    "src/main/kotlin",
                    "../../android/src/main/java",
                    "../../android/src/main/kotlin",
                    "../../../../core/host-java/src/main/java",
                )
            } else {
                java.srcDirs("src/main/kotlin")
            }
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
