// Unified multi-project Maven Central publishing settings for all 33 Wave 1 `io.github.nativeview:*`
// artifacts (docs/design/release-pipeline.md §8.2).
//
// Usage:
//   ./gradlew -c gradle/publish-settings.gradle.kts publishToMavenLocal --no-daemon
//   ./gradlew -c gradle/publish-settings.gradle.kts publishAndReleaseToMavenCentral --no-daemon

pluginManagement {
    includeBuild(settingsDir.parentFile.resolve("build-logic"))
    plugins {
        id("com.android.library") version "8.8.2"
        id("org.jetbrains.kotlin.android") version "2.1.10"
        id("org.jetbrains.kotlin.plugin.compose") version "2.1.10"
    }
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2") } // Google's mirror of Maven Central
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2") } // Google's mirror of Maven Central
        mavenCentral()
    }
}

val repoRoot = settingsDir.parentFile

rootProject.name = "nativeview-maven-publish"
rootProject.projectDir = repoRoot
rootProject.buildFileName = "gradle/publish-build.gradle.kts"

// Exact 34 Wave 1 Maven Central artifacts (excludes blur, canvas, video, webview, storage,
// web-element, camera/flutter/android, and widgets/example/android).
val wave1Artifacts = linkedMapOf(
    // Core & Runtime (4)
    "nativeview-host-java" to "packages/core/host-java",
    "nativeview-android-runtime" to "gradle/android-runtime",
    "nativeview-backend-android" to "packages/backends/android",
    "nativeview-backend-compose" to "packages/backends/compose",
    // Wave 1 Android & Compose Modules (29)
    "nativeview-adaptive-paint-android" to "packages/modules/adaptive-paint/android",
    "nativeview-app-scene-android" to "packages/modules/app-scene/android",
    "nativeview-camera-android" to "packages/modules/camera/android",
    "nativeview-charts-android" to "packages/modules/charts/android",
    "nativeview-charts-compose" to "packages/modules/charts/compose",
    "nativeview-clipboard-android" to "packages/modules/clipboard/android",
    "nativeview-date-text-android" to "packages/modules/date-text/android",
    "nativeview-date-text-compose" to "packages/modules/date-text/compose",
    "nativeview-filesystem-android" to "packages/modules/filesystem/android",
    "nativeview-gauge-android" to "packages/modules/gauge/android",
    "nativeview-gauge-compose" to "packages/modules/gauge/compose",
    "nativeview-haptics-android" to "packages/modules/haptics/android",
    "nativeview-haptics-compose" to "packages/modules/haptics/compose",
    "nativeview-image-android" to "packages/modules/image/android",
    "nativeview-image-compose" to "packages/modules/image/compose",
    "nativeview-linking-android" to "packages/modules/linking/android",
    "nativeview-media-fit-android" to "packages/modules/media-fit/android",
    "nativeview-notifications-android-live" to "packages/modules/notifications/android-live",
    "nativeview-progress-android" to "packages/modules/progress/android",
    "nativeview-progress-compose" to "packages/modules/progress/compose",
    "nativeview-secure-store-android" to "packages/modules/secure-store/android",
    "nativeview-svg-android" to "packages/modules/svg/android",
    "nativeview-svg-compose" to "packages/modules/svg/compose",
    "nativeview-system-env-android" to "packages/modules/system-env/android",
    "nativeview-text-input-android" to "packages/modules/text-input/android",
    "nativeview-text-input-compose" to "packages/modules/text-input/compose",
    "nativeview-toggle-android" to "packages/modules/toggle/android",
    "nativeview-toggle-compose" to "packages/modules/toggle/compose",
    "nativeview-tv-android" to "packages/modules/tv/android",
    "nativeview-widgets-android" to "packages/modules/widgets/android",
    // Standard Pack (1)
    "nativeview-standard-android" to "packages/packs/standard-android",
)

for ((artifactId, relPath) in wave1Artifacts) {
    include(":$artifactId")
    project(":$artifactId").projectDir = repoRoot.resolve(relPath)
}
