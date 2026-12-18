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

rootProject.name = "nativeview-widgets-demo-android"

includeBuild("../../../../core/host-java")
includeBuild("../../../../backends/android")
includeBuild("../../../adaptive-paint/android") {
    name = "nativeview-adaptive-paint-android"
}
includeBuild("../../../media-fit/android") {
    name = "nativeview-media-fit-android"
}
includeBuild("../../../image/android") {
    name = "nativeview-image-android"
}
includeBuild("../../../linking/android") {
    name = "nativeview-linking-android"
}
includeBuild("../../../notifications/android-live") {
    name = "nativeview-notifications-android-live"
}
includeBuild("../../../svg/android") {
    name = "nativeview-svg-android"
}
includeBuild("../../../gauge/android") {
    name = "nativeview-gauge-android"
}
includeBuild("../../../progress/android") {
    name = "nativeview-progress-android"
}
includeBuild("../../../date-text/android") {
    name = "nativeview-date-text-android"
}
includeBuild("../../../toggle/android") {
    name = "nativeview-toggle-android"
}
includeBuild("../../android") {
    name = "nativeview-widgets-android"
}
