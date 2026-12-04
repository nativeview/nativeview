pluginManagement {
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

rootProject.name = "nve-standard-android"

if (gradle.parent == null) {
    includeBuild("../../core/host-java") { name = "nve-host-java" }
    includeBuild("../../backends/android") { name = "nve-backend-android" }
    includeBuild("../../backends/compose") { name = "nve-backend-compose" }
    includeBuild("../../modules/app-scene/android") { name = "nve-app-scene-android" }
    includeBuild("../../modules/canvas/android") { name = "nve-canvas-android" }
    includeBuild("../../modules/canvas/compose") { name = "nve-canvas-compose" }
    includeBuild("../../modules/charts/android") { name = "nve-charts-android" }
    includeBuild("../../modules/charts/compose") { name = "nve-charts-compose" }
    includeBuild("../../modules/clipboard/android") { name = "nve-clipboard-android" }
    includeBuild("../../modules/date-text/android") { name = "nve-date-text-android" }
    includeBuild("../../modules/date-text/compose") { name = "nve-date-text-compose" }
    includeBuild("../../modules/filesystem/android") { name = "nve-filesystem-android" }
    includeBuild("../../modules/gauge/android") { name = "nve-gauge-android" }
    includeBuild("../../modules/gauge/compose") { name = "nve-gauge-compose" }
    includeBuild("../../modules/haptics/android") { name = "nve-haptics-android" }
    includeBuild("../../modules/image/android") { name = "nve-image-android" }
    includeBuild("../../modules/image/compose") { name = "nve-image-compose" }
    includeBuild("../../modules/linking/android") { name = "nve-linking-android" }
    includeBuild("../../modules/media-fit/android") { name = "nve-media-fit-android" }
    includeBuild("../../modules/progress/android") { name = "nve-progress-android" }
    includeBuild("../../modules/progress/compose") { name = "nve-progress-compose" }
    includeBuild("../../modules/secure-store/android") { name = "nve-secure-store-android" }
    includeBuild("../../modules/svg/android") { name = "nve-svg-android" }
    includeBuild("../../modules/svg/compose") { name = "nve-svg-compose" }
    includeBuild("../../modules/system-env/android") { name = "nve-system-env-android" }
    includeBuild("../../modules/text-input/android") { name = "nve-text-input-android" }
    includeBuild("../../modules/text-input/compose") { name = "nve-text-input-compose" }
    includeBuild("../../modules/toggle/android") { name = "nve-toggle-android" }
    includeBuild("../../modules/toggle/compose") { name = "nve-toggle-compose" }
}
