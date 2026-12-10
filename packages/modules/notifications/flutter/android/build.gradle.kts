import com.android.build.api.dsl.LibraryExtension
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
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

configure<LibraryExtension> {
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

    if (nvNotificationsFlutterLocalDev) {
        // The compiled-in host's receivers (actions, alarms, boot) and POST_NOTIFICATIONS.
        sourceSets.getByName("main").manifest.srcFile("../../android/src/main/AndroidManifest.xml")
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

if (nvNotificationsFlutterLocalDev) {
    // Compile the capability's Android sources and host-java straight from the repo checkout.
    androidComponents.onVariants { variant ->
        listOf(
            "../../android/src/main/java",
            "../../android/src/main/kotlin",
            "../../../../core/host-java/src/main/java",
        ).forEach { variant.sources.java?.addStaticSourceDirectory(it) }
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
