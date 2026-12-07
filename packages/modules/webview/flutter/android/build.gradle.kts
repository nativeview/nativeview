plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"

val nvWebViewFlutterLocalDev =
    findProperty("nativeviewLocalDev")?.toString()?.toBoolean() == true

val nvWebViewStandaloneGradleTest =
    findProperty("nativeviewStandaloneGradleTest")?.toString()?.toBoolean() == true

val nvWebViewFlutterVersion: String = providers.gradleProperty("nativeviewVersion").orNull
    ?.takeIf { it.isNotBlank() }
    ?: run {
        val pubspec = file("../pubspec.yaml")
        val match = if (pubspec.isFile) {
            Regex("""(?m)^version:\s*([^\s#]+)""").find(pubspec.readText())
        } else {
            null
        }
        match?.groupValues?.get(1)?.trim('"', '\'')
            ?: throw GradleException("Failed to resolve nativeview_webview_flutter version from ../pubspec.yaml")
    }

version = nvWebViewFlutterVersion

val nvWebViewFlutterEmbeddingVersion =
    providers.gradleProperty("flutterEmbeddingVersion")
        .getOrElse("1.0.0-5f77625673248ee5846fbcaf5d3e1a3878386fd7")

android {
    namespace = "io.github.nativeview.webview.flutter"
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
            if (nvWebViewFlutterLocalDev) {
                java.srcDirs(
                    "src/main/kotlin",
                    "../../android/src/main/kotlin",
                    "../../android/src/main/java",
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
                test.useJUnitPlatform()
                test.testLogging {
                    events("passed", "skipped", "failed")
                    showStandardStreams = false
                }
            }
        }
    }
}

if (nvWebViewFlutterLocalDev) {
    // Flutter hosts WebView via PlatformView rather than nativeview-backend-android's Component binder.
    tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().configureEach {
        exclude("**/io/github/nativeview/webview/Component.kt")
    }
}

dependencies {
    if (!nvWebViewFlutterLocalDev) {
        implementation("io.github.nativeview:nativeview-webview-android:$nvWebViewFlutterVersion")
        implementation("io.github.nativeview:nativeview-host-java:$nvWebViewFlutterVersion")
    }

    if (nvWebViewStandaloneGradleTest) {
        compileOnly("io.flutter:flutter_embedding_debug:$nvWebViewFlutterEmbeddingVersion")
        testImplementation("io.flutter:flutter_embedding_debug:$nvWebViewFlutterEmbeddingVersion")
    }

    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.11.4")
    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.11.4")
    testImplementation("org.robolectric:robolectric:4.14.1")
}
