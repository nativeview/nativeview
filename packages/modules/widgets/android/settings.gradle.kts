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

rootProject.name = "nve-widgets-android"

if (gradle.parent == null) {
    includeBuild("../../../core/host-java")
    includeBuild("../../../backends/android")
    includeBuild("../../adaptive-paint/android") {
        name = "nve-adaptive-paint-android"
    }
    includeBuild("../../media-fit/android") {
        name = "nve-media-fit-android"
    }
    includeBuild("../../image/android") {
        name = "nve-image-android"
    }
    includeBuild("../../linking/android") {
        name = "nve-linking-android"
    }
    includeBuild("../../svg/android") {
        name = "nve-svg-android"
    }
    includeBuild("../../gauge/android") {
        name = "nve-gauge-android"
    }
    includeBuild("../../progress/android") {
        name = "nve-progress-android"
    }
    includeBuild("../../date-text/android") {
        name = "nve-date-text-android"
    }
    includeBuild("../../toggle/android") {
        name = "nve-toggle-android"
    }
}
