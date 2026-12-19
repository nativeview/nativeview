pluginManagement {
    plugins {
        id("com.android.library") version "8.8.2"
        id("org.jetbrains.kotlin.android") version "2.1.10"
        id("org.jetbrains.kotlin.plugin.compose") version "2.1.10"
    }
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "nativeview-standard-android"

if (gradle.parent == null) {
    includeBuild("../../core/host-java") { name = "nativeview-host-java" }
    includeBuild("../../backends/android") { name = "nativeview-backend-android" }
    includeBuild("../../backends/compose") { name = "nativeview-backend-compose" }
    includeBuild("../../modules/app-scene/android") { name = "nativeview-app-scene-android" }
    includeBuild("../../modules/glass/android") { name = "nativeview-glass-android" }
    includeBuild("../../modules/glass/compose") { name = "nativeview-glass-compose" }
    includeBuild("../../modules/particles/android") { name = "nativeview-particles-android" }
    includeBuild("../../modules/particles/compose") { name = "nativeview-particles-compose" }
    includeBuild("../../modules/lottie/android") { name = "nativeview-lottie-android" }
    includeBuild("../../modules/lottie/compose") { name = "nativeview-lottie-compose" }
    includeBuild("../../modules/button/android") { name = "nativeview-button-android" }
    includeBuild("../../modules/button/compose") { name = "nativeview-button-compose" }
    includeBuild("../../modules/canvas/android") { name = "nativeview-canvas-android" }
    includeBuild("../../modules/canvas/compose") { name = "nativeview-canvas-compose" }
    includeBuild("../../modules/charts/android") { name = "nativeview-charts-android" }
    includeBuild("../../modules/charts/compose") { name = "nativeview-charts-compose" }
    includeBuild("../../modules/checkbox/android") { name = "nativeview-checkbox-android" }
    includeBuild("../../modules/checkbox/compose") { name = "nativeview-checkbox-compose" }
    includeBuild("../../modules/clipboard/android") { name = "nativeview-clipboard-android" }
    includeBuild("../../modules/color-picker/android") { name = "nativeview-color-picker-android" }
    includeBuild("../../modules/color-picker/compose") { name = "nativeview-color-picker-compose" }
    includeBuild("../../modules/context-menu/android") { name = "nativeview-context-menu-android" }
    includeBuild("../../modules/context-menu/compose") { name = "nativeview-context-menu-compose" }
    includeBuild("../../modules/date-picker/android") { name = "nativeview-date-picker-android" }
    includeBuild("../../modules/date-picker/compose") { name = "nativeview-date-picker-compose" }
    includeBuild("../../modules/date-text/android") { name = "nativeview-date-text-android" }
    includeBuild("../../modules/date-text/compose") { name = "nativeview-date-text-compose" }
    includeBuild("../../modules/filesystem/android") { name = "nativeview-filesystem-android" }
    includeBuild("../../modules/gauge/android") { name = "nativeview-gauge-android" }
    includeBuild("../../modules/gauge/compose") { name = "nativeview-gauge-compose" }
    includeBuild("../../modules/gpu-canvas/android") { name = "nativeview-gpu-canvas-android" }
    includeBuild("../../modules/gpu-canvas/compose") { name = "nativeview-gpu-canvas-compose" }
    includeBuild("../../modules/haptics/android") { name = "nativeview-haptics-android" }
    includeBuild("../../modules/haptics/compose") { name = "nativeview-haptics-compose" }
    includeBuild("../../modules/image/android") { name = "nativeview-image-android" }
    includeBuild("../../modules/image/compose") { name = "nativeview-image-compose" }
    includeBuild("../../modules/linking/android") { name = "nativeview-linking-android" }
    includeBuild("../../modules/media-fit/android") { name = "nativeview-media-fit-android" }
    includeBuild("../../modules/native-component/android") { name = "nativeview-native-component-android" }
    includeBuild("../../modules/native-component/compose") { name = "nativeview-native-component-compose" }
    includeBuild("../../modules/progress/android") { name = "nativeview-progress-android" }
    includeBuild("../../modules/progress/compose") { name = "nativeview-progress-compose" }
    includeBuild("../../modules/secure-store/android") { name = "nativeview-secure-store-android" }
    includeBuild("../../modules/segmented-control/android") { name = "nativeview-segmented-control-android" }
    includeBuild("../../modules/segmented-control/compose") { name = "nativeview-segmented-control-compose" }
    includeBuild("../../modules/select/android") { name = "nativeview-select-android" }
    includeBuild("../../modules/select/compose") { name = "nativeview-select-compose" }
    includeBuild("../../modules/shader/android") { name = "nativeview-shader-android" }
    includeBuild("../../modules/shader/compose") { name = "nativeview-shader-compose" }
    includeBuild("../../modules/share/android") { name = "nativeview-share-android" }
    includeBuild("../../modules/slider/android") { name = "nativeview-slider-android" }
    includeBuild("../../modules/slider/compose") { name = "nativeview-slider-compose" }
    includeBuild("../../modules/splash/android") { name = "nativeview-splash-android" }
    includeBuild("../../modules/stepper/android") { name = "nativeview-stepper-android" }
    includeBuild("../../modules/stepper/compose") { name = "nativeview-stepper-compose" }
    includeBuild("../../modules/svg/android") { name = "nativeview-svg-android" }
    includeBuild("../../modules/svg/compose") { name = "nativeview-svg-compose" }
    includeBuild("../../modules/system-env/android") { name = "nativeview-system-env-android" }
    includeBuild("../../modules/text-input/android") { name = "nativeview-text-input-android" }
    includeBuild("../../modules/text-input/compose") { name = "nativeview-text-input-compose" }
    includeBuild("../../modules/time-picker/android") { name = "nativeview-time-picker-android" }
    includeBuild("../../modules/time-picker/compose") { name = "nativeview-time-picker-compose" }
    includeBuild("../../modules/toggle/android") { name = "nativeview-toggle-android" }
    includeBuild("../../modules/toggle/compose") { name = "nativeview-toggle-compose" }
    includeBuild("../../modules/video/android") { name = "nativeview-video-android" }
    includeBuild("../../modules/video/compose") { name = "nativeview-video-compose" }
    includeBuild("../../modules/webview/android") { name = "nativeview-webview-android" }
}
