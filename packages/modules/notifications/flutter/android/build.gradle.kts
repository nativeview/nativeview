plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"

val nvNotificationsFlutterLocalDev =
    findProperty("nativeviewLocalDev")?.toString()?.toBoolean() == true

val nvNotificationsStandaloneGradleTest =
    findProperty("nativeviewStandaloneGradleTest")?.toString()?.toBoolean() == true

val nvNotificationsFlutterVersion: String = providers.gradleProperty("nativeviewVersion").orNull
    ?.takeIf { it.isNotBlank() }
    ?: run {
        val pubspec = file("../pubspec.yaml")
        val match = if (pubspec.isFile) {
            Regex("""(?m)^version:\s*([^\s#]+)""").find(pubspec.readText())
        } else {
            null
        }
        match?.groupValues?.get(1)?.trim('"', '\'')
            ?: throw GradleException("Failed to resolve nativeview_notifications_flutter version from ../pubspec.yaml")
    }

version = nvNotificationsFlutterVersion

val nvNotificationsFlutterEmbeddingVersion =
    providers.gradleProperty("flutterEmbeddingVersion")
        .getOrElse("1.0.0-5f77625673248ee5846fbcaf5d3e1a3878386fd7")

android {
    namespace = "io.github.nativeview.notifications.flutter"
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
            if (nvNotificationsFlutterLocalDev) {
                java.srcDirs(
                    "src/main/kotlin",
                    "../../android/src/main/java",
                    "../../android/src/main/kotlin",
                    "../../../../core/host-java/src/main/java",
                )
                // The compiled-in host's receivers (actions, alarms, boot) and POST_NOTIFICATIONS.
                manifest.srcFile("../../android/src/main/AndroidManifest.xml")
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

dependencies {
    if (!nvNotificationsFlutterLocalDev) {
        implementation("io.github.nativeview:nativeview-notifications-android:$nvNotificationsFlutterVersion")
        implementation("io.github.nativeview:nativeview-host-java:$nvNotificationsFlutterVersion")
    }

    if (nvNotificationsStandaloneGradleTest) {
        compileOnly("io.flutter:flutter_embedding_debug:$nvNotificationsFlutterEmbeddingVersion")
        testImplementation("io.flutter:flutter_embedding_debug:$nvNotificationsFlutterEmbeddingVersion")
    }

    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.11.4")
    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.11.4")
    testImplementation("org.robolectric:robolectric:4.14.1")
}
