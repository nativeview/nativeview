// Unified multi-project Gradle settings for running all Android & Compose unit tests
// in a single JVM invocation instead of cold-starting Gradle per subproject.
//
// Usage:
//   ./scripts/test-android.sh
//   ./gradlew -c gradle/test-settings.gradle.kts testDebugUnitTest --parallel --no-daemon
//
// Google's mirror stands before Maven Central: Gradle asks the next repository after a 404 or a 429, but
// a repository that times out or answers 5xx ends the resolution, and the mirror would never be asked.

pluginManagement {
    plugins {
        id("com.android.application") version "8.8.2"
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
        maven { url = uri("https://storage.googleapis.com/download.flutter.io") }
    }
}

val repoRoot = settingsDir.parentFile

rootProject.name = "nativeview-android-tests"
rootProject.projectDir = repoRoot
rootProject.buildFileName = "gradle/test-build.gradle.kts"

gradle.beforeProject {
    extensions.extraProperties["nativeviewStandaloneGradleTest"] = "true"
    // Flutter plugin leaves follow the `flutter create` plugin template and never apply KGP themselves:
    // the host app provides Kotlin (AGP 9 built-in Kotlin, or Flutter's plugin loader applying
    // `kotlin-android` when `android.builtInKotlin=false`). Mirror the loader on this AGP 8 harness.
    if (projectDir.invariantSeparatorsPath.endsWith("/flutter/android")) {
        pluginManager.withPlugin("com.android.library") {
            pluginManager.apply("org.jetbrains.kotlin.android")
        }
    }
}

// All Android & Compose library projects plus internal `io.github.nativeview:*` dependencies
// required for local project/testFixtures substitution.
val testProjects = linkedMapOf(
    // Core & Runtime
    "nativeview-host-java" to "packages/core/host-java",
    "nativeview-android-runtime" to "gradle/android-runtime",
    // Backends
    "nativeview-backend-android" to "packages/backends/android",
    "nativeview-backend-compose" to "packages/backends/compose",
    // Framework
    "nativeview-companion-android" to "packages/framework/companion/android",
    "nativeview-i18n-android" to "packages/framework/i18n/android",
    "nativeview-math-android" to "packages/framework/math/android",
    "nativeview-mdx-android" to "packages/framework/mdx/android",
    "nativeview-query-android" to "packages/framework/query/android",
    "nativeview-router-android" to "packages/framework/router/android",
    "nativeview-sync-android" to "packages/framework/sync/android",
    "nativeview-vault-android" to "packages/framework/vault/android",
    // Modules
    "nativeview-adaptive-paint-android" to "packages/modules/adaptive-paint/android",
    "nativeview-adaptive-paint-example-android" to "packages/modules/adaptive-paint/example/android",
    "nativeview-ai-android" to "packages/modules/ai/android",
    "nativeview-app-lifecycle-android" to "packages/modules/app-lifecycle/android",
    "nativeview-app-scene-android" to "packages/modules/app-scene/android",
    "nativeview-app-scene-example-android" to "packages/modules/app-scene/example/android",
    "nativeview-assets-android" to "packages/modules/assets/android",
    "nativeview-audio-android" to "packages/modules/audio/android",
    "nativeview-biometrics-android" to "packages/modules/biometrics/android",
    "nativeview-button-android" to "packages/modules/button/android",
    "nativeview-button-compose" to "packages/modules/button/compose",
    "nativeview-camera-android" to "packages/modules/camera/android",
    "nativeview-camera-example-android" to "packages/modules/camera/example/android",
    "nativeview-canvas-android" to "packages/modules/canvas/android",
    "nativeview-canvas-compose" to "packages/modules/canvas/compose",
    "nativeview-canvas-example-android" to "packages/modules/canvas/example/android",
    "nativeview-charts-android" to "packages/modules/charts/android",
    "nativeview-charts-compose" to "packages/modules/charts/compose",
    "nativeview-charts-example-android" to "packages/modules/charts/example/android",
    "nativeview-checkbox-android" to "packages/modules/checkbox/android",
    "nativeview-checkbox-compose" to "packages/modules/checkbox/compose",
    "nativeview-clipboard-android" to "packages/modules/clipboard/android",
    "nativeview-clipboard-example-android" to "packages/modules/clipboard/example/android",
    "nativeview-clipboard-flutter-android" to "packages/modules/clipboard/flutter/android",
    "nativeview-color-picker-android" to "packages/modules/color-picker/android",
    "nativeview-color-picker-compose" to "packages/modules/color-picker/compose",
    "nativeview-context-menu-android" to "packages/modules/context-menu/android",
    "nativeview-context-menu-compose" to "packages/modules/context-menu/compose",
    "nativeview-date-picker-android" to "packages/modules/date-picker/android",
    "nativeview-date-picker-compose" to "packages/modules/date-picker/compose",
    "nativeview-date-text-android" to "packages/modules/date-text/android",
    "nativeview-date-text-compose" to "packages/modules/date-text/compose",
    "nativeview-date-text-example-android" to "packages/modules/date-text/example/android",
    "nativeview-desktop-menu-android" to "packages/modules/desktop-menu/android",
    "nativeview-document-extract-android" to "packages/modules/document-extract/android",
    "nativeview-drag-out-android" to "packages/modules/drag-out/android",
    "nativeview-filesystem-android" to "packages/modules/filesystem/android",
    "nativeview-filesystem-example-android" to "packages/modules/filesystem/example/android",
    "nativeview-fonts-android" to "packages/modules/fonts/android",
    "nativeview-gauge-android" to "packages/modules/gauge/android",
    "nativeview-gauge-compose" to "packages/modules/gauge/compose",
    "nativeview-gauge-example-android" to "packages/modules/gauge/example/android",
    "nativeview-gestures-android" to "packages/modules/gestures/android",
    "nativeview-glass-android" to "packages/modules/glass/android",
    "nativeview-glass-compose" to "packages/modules/glass/compose",
    "nativeview-gpu-canvas-android" to "packages/modules/gpu-canvas/android",
    "nativeview-gpu-canvas-compose" to "packages/modules/gpu-canvas/compose",
    "nativeview-graph-layout-android" to "packages/modules/graph-layout/android",
    "nativeview-haptics-android" to "packages/modules/haptics/android",
    "nativeview-haptics-compose" to "packages/modules/haptics/compose",
    "nativeview-haptics-example-android" to "packages/modules/haptics/example/android",
    "nativeview-http-android" to "packages/modules/http/android",
    "nativeview-icons-android" to "packages/modules/icons/android",
    "nativeview-image-android" to "packages/modules/image/android",
    "nativeview-image-compose" to "packages/modules/image/compose",
    "nativeview-image-example-android" to "packages/modules/image/example/android",
    "nativeview-linking-android" to "packages/modules/linking/android",
    "nativeview-linking-example-android" to "packages/modules/linking/example/android",
    "nativeview-location-android" to "packages/modules/location/android",
    "nativeview-lottie-android" to "packages/modules/lottie/android",
    "nativeview-lottie-compose" to "packages/modules/lottie/compose",
    "nativeview-media-fit-android" to "packages/modules/media-fit/android",
    "nativeview-media-fit-example-android" to "packages/modules/media-fit/example/android",
    "nativeview-media-picker-android" to "packages/modules/media-picker/android",
    "nativeview-motion-android" to "packages/modules/motion/android",
    "nativeview-native-component-android" to "packages/modules/native-component/android",
    "nativeview-native-component-compose" to "packages/modules/native-component/compose",
    "nativeview-native-component-example-android" to "packages/modules/native-component/example/android",
    "nativeview-network-android" to "packages/modules/network/android",
    "nativeview-notifications-android" to "packages/modules/notifications/android",
    "nativeview-notifications-android-fcm" to "packages/modules/notifications/android-fcm",
    "nativeview-notifications-android-live" to "packages/modules/notifications/android-live",
    "nativeview-notifications-example-android" to "packages/modules/notifications/example/android",
    "nativeview-notifications-flutter-android" to "packages/modules/notifications/flutter/android",
    "nativeview-particles-android" to "packages/modules/particles/android",
    "nativeview-particles-compose" to "packages/modules/particles/compose",
    "nativeview-permissions-android" to "packages/modules/permissions/android",
    "nativeview-print-android" to "packages/modules/print/android",
    "nativeview-progress-android" to "packages/modules/progress/android",
    "nativeview-progress-compose" to "packages/modules/progress/compose",
    "nativeview-secure-store-android" to "packages/modules/secure-store/android",
    "nativeview-secure-store-example-android" to "packages/modules/secure-store/example/android",
    "nativeview-segmented-control-android" to "packages/modules/segmented-control/android",
    "nativeview-segmented-control-compose" to "packages/modules/segmented-control/compose",
    "nativeview-select-android" to "packages/modules/select/android",
    "nativeview-select-compose" to "packages/modules/select/compose",
    "nativeview-sensors-android" to "packages/modules/sensors/android",
    "nativeview-shader-android" to "packages/modules/shader/android",
    "nativeview-shader-compose" to "packages/modules/shader/compose",
    "nativeview-shader-example-android" to "packages/modules/shader/example/android",
    "nativeview-share-android" to "packages/modules/share/android",
    "nativeview-share-flutter-android" to "packages/modules/share/flutter/android",
    "nativeview-shortcuts-android" to "packages/modules/shortcuts/android",
    "nativeview-slider-android" to "packages/modules/slider/android",
    "nativeview-slider-compose" to "packages/modules/slider/compose",
    "nativeview-splash-android" to "packages/modules/splash/android",
    "nativeview-stepper-android" to "packages/modules/stepper/android",
    "nativeview-stepper-compose" to "packages/modules/stepper/compose",
    "nativeview-storage-android" to "packages/modules/storage/android",
    "nativeview-storage-example-android" to "packages/modules/storage/example/android",
    "nativeview-svg-android" to "packages/modules/svg/android",
    "nativeview-svg-compose" to "packages/modules/svg/compose",
    "nativeview-svg-example-android" to "packages/modules/svg/example/android",
    "nativeview-system-env-android" to "packages/modules/system-env/android",
    "nativeview-system-env-showcase-android" to "packages/modules/system-env/example/android",
    "nativeview-text-input-android" to "packages/modules/text-input/android",
    "nativeview-text-input-compose" to "packages/modules/text-input/compose",
    "nativeview-text-input-example-android" to "packages/modules/text-input/example/android",
    "nativeview-time-picker-android" to "packages/modules/time-picker/android",
    "nativeview-time-picker-compose" to "packages/modules/time-picker/compose",
    "nativeview-toggle-android" to "packages/modules/toggle/android",
    "nativeview-toggle-compose" to "packages/modules/toggle/compose",
    "nativeview-tv-android" to "packages/modules/tv/android",
    "nativeview-tv-example-android" to "packages/modules/tv/example/android",
    "nativeview-updater-android" to "packages/modules/updater/android",
    "nativeview-video-android" to "packages/modules/video/android",
    "nativeview-video-compose" to "packages/modules/video/compose",
    "nativeview-video-example-android" to "packages/modules/video/example/android",
    "nativeview-video-flutter-android" to "packages/modules/video/flutter/android",
    "nativeview-web-auth-android" to "packages/modules/web-auth/android",
    "nativeview-web-auth-flutter-android" to "packages/modules/web-auth/flutter/android",
    "nativeview-websocket-android" to "packages/modules/websocket/android",
    "nativeview-webview-android" to "packages/modules/webview/android",
    "nativeview-webview-example-android" to "packages/modules/webview/example/android",
    "nativeview-webview-flutter-android" to "packages/modules/webview/flutter/android",
    "nativeview-widgets-android" to "packages/modules/widgets/android",
    // Showcase kit shared by the module example apps
    "nativeview-showcase-android" to "packages/tools/showcase-kit/android",
    // Standard Pack
    "nativeview-standard-android" to "packages/packs/standard-android",
)

for ((artifactId, relPath) in testProjects) {
    include(":$artifactId")
    project(":$artifactId").projectDir = repoRoot.resolve(relPath)
}
