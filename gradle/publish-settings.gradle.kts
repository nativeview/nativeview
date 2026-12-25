// Unified multi-project Maven Central publishing settings for all 97 publishable
// `io.github.nativeview:*` artifacts (Core/Backends, Framework, Modules, Standard Pack).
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

// All 97 publishable Maven Central artifacts (excludes `*/example/*`, `*/flutter/*`,
// `*/templates/*`, and internal `packages/tools/showcase-kit/android`).
val publishArtifacts = linkedMapOf(
    // Core, Runtime & Backends (4)
    "nativeview-host-java" to "packages/core/host-java",
    "nativeview-android-runtime" to "gradle/android-runtime",
    "nativeview-backend-android" to "packages/backends/android",
    "nativeview-backend-compose" to "packages/backends/compose",
    // Framework Libraries (8)
    "nativeview-companion-android" to "packages/framework/companion/android",
    "nativeview-i18n-android" to "packages/framework/i18n/android",
    "nativeview-math-android" to "packages/framework/math/android",
    "nativeview-mdx-android" to "packages/framework/mdx/android",
    "nativeview-query-android" to "packages/framework/query/android",
    "nativeview-router-android" to "packages/framework/router/android",
    "nativeview-sync-android" to "packages/framework/sync/android",
    "nativeview-vault-android" to "packages/framework/vault/android",
    // Android & Compose Modules (84)
    "nativeview-adaptive-paint-android" to "packages/modules/adaptive-paint/android",
    "nativeview-ai-android" to "packages/modules/ai/android",
    "nativeview-app-scene-android" to "packages/modules/app-scene/android",
    "nativeview-assets-android" to "packages/modules/assets/android",
    "nativeview-button-android" to "packages/modules/button/android",
    "nativeview-button-compose" to "packages/modules/button/compose",
    "nativeview-camera-android" to "packages/modules/camera/android",
    "nativeview-canvas-android" to "packages/modules/canvas/android",
    "nativeview-canvas-compose" to "packages/modules/canvas/compose",
    "nativeview-charts-android" to "packages/modules/charts/android",
    "nativeview-charts-compose" to "packages/modules/charts/compose",
    "nativeview-checkbox-android" to "packages/modules/checkbox/android",
    "nativeview-checkbox-compose" to "packages/modules/checkbox/compose",
    "nativeview-clipboard-android" to "packages/modules/clipboard/android",
    "nativeview-color-picker-android" to "packages/modules/color-picker/android",
    "nativeview-color-picker-compose" to "packages/modules/color-picker/compose",
    "nativeview-context-menu-android" to "packages/modules/context-menu/android",
    "nativeview-context-menu-compose" to "packages/modules/context-menu/compose",
    "nativeview-date-picker-android" to "packages/modules/date-picker/android",
    "nativeview-date-picker-compose" to "packages/modules/date-picker/compose",
    "nativeview-date-text-android" to "packages/modules/date-text/android",
    "nativeview-date-text-compose" to "packages/modules/date-text/compose",
    "nativeview-desktop-menu-android" to "packages/modules/desktop-menu/android",
    "nativeview-document-extract-android" to "packages/modules/document-extract/android",
    "nativeview-filesystem-android" to "packages/modules/filesystem/android",
    "nativeview-gauge-android" to "packages/modules/gauge/android",
    "nativeview-gauge-compose" to "packages/modules/gauge/compose",
    "nativeview-gestures-android" to "packages/modules/gestures/android",
    "nativeview-glass-android" to "packages/modules/glass/android",
    "nativeview-glass-compose" to "packages/modules/glass/compose",
    "nativeview-gpu-canvas-android" to "packages/modules/gpu-canvas/android",
    "nativeview-gpu-canvas-compose" to "packages/modules/gpu-canvas/compose",
    "nativeview-graph-layout-android" to "packages/modules/graph-layout/android",
    "nativeview-haptics-android" to "packages/modules/haptics/android",
    "nativeview-haptics-compose" to "packages/modules/haptics/compose",
    "nativeview-http-android" to "packages/modules/http/android",
    "nativeview-icons-android" to "packages/modules/icons/android",
    "nativeview-image-android" to "packages/modules/image/android",
    "nativeview-image-compose" to "packages/modules/image/compose",
    "nativeview-linking-android" to "packages/modules/linking/android",
    "nativeview-lottie-android" to "packages/modules/lottie/android",
    "nativeview-lottie-compose" to "packages/modules/lottie/compose",
    "nativeview-media-fit-android" to "packages/modules/media-fit/android",
    "nativeview-media-picker-android" to "packages/modules/media-picker/android",
    "nativeview-motion-android" to "packages/modules/motion/android",
    "nativeview-native-component-android" to "packages/modules/native-component/android",
    "nativeview-native-component-compose" to "packages/modules/native-component/compose",
    "nativeview-notifications-android" to "packages/modules/notifications/android",
    "nativeview-notifications-android-fcm" to "packages/modules/notifications/android-fcm",
    "nativeview-notifications-android-live" to "packages/modules/notifications/android-live",
    "nativeview-particles-android" to "packages/modules/particles/android",
    "nativeview-particles-compose" to "packages/modules/particles/compose",
    "nativeview-progress-android" to "packages/modules/progress/android",
    "nativeview-progress-compose" to "packages/modules/progress/compose",
    "nativeview-secure-store-android" to "packages/modules/secure-store/android",
    "nativeview-segmented-control-android" to "packages/modules/segmented-control/android",
    "nativeview-segmented-control-compose" to "packages/modules/segmented-control/compose",
    "nativeview-select-android" to "packages/modules/select/android",
    "nativeview-select-compose" to "packages/modules/select/compose",
    "nativeview-shader-android" to "packages/modules/shader/android",
    "nativeview-shader-compose" to "packages/modules/shader/compose",
    "nativeview-share-android" to "packages/modules/share/android",
    "nativeview-shortcuts-android" to "packages/modules/shortcuts/android",
    "nativeview-slider-android" to "packages/modules/slider/android",
    "nativeview-slider-compose" to "packages/modules/slider/compose",
    "nativeview-splash-android" to "packages/modules/splash/android",
    "nativeview-stepper-android" to "packages/modules/stepper/android",
    "nativeview-stepper-compose" to "packages/modules/stepper/compose",
    "nativeview-storage-android" to "packages/modules/storage/android",
    "nativeview-svg-android" to "packages/modules/svg/android",
    "nativeview-svg-compose" to "packages/modules/svg/compose",
    "nativeview-system-env-android" to "packages/modules/system-env/android",
    "nativeview-text-input-android" to "packages/modules/text-input/android",
    "nativeview-text-input-compose" to "packages/modules/text-input/compose",
    "nativeview-time-picker-android" to "packages/modules/time-picker/android",
    "nativeview-time-picker-compose" to "packages/modules/time-picker/compose",
    "nativeview-toggle-android" to "packages/modules/toggle/android",
    "nativeview-toggle-compose" to "packages/modules/toggle/compose",
    "nativeview-tv-android" to "packages/modules/tv/android",
    "nativeview-video-android" to "packages/modules/video/android",
    "nativeview-video-compose" to "packages/modules/video/compose",
    "nativeview-web-auth-android" to "packages/modules/web-auth/android",
    "nativeview-webview-android" to "packages/modules/webview/android",
    "nativeview-widgets-android" to "packages/modules/widgets/android",
    // Standard Pack (1)
    "nativeview-standard-android" to "packages/packs/standard-android",
)

for ((artifactId, relPath) in publishArtifacts) {
    include(":$artifactId")
    project(":$artifactId").projectDir = repoRoot.resolve(relPath)
}
