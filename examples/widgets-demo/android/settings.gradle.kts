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

rootProject.name = "nve-widgets-demo-android"

includeBuild("../../../packages/core/host-java")
includeBuild("../../../packages/modules/svg/android") {
    name = "nve-svg-android"
}
includeBuild("../../../packages/modules/gauge/android") {
    name = "nve-gauge-android"
}
includeBuild("../../../packages/modules/progress/android") {
    name = "nve-progress-android"
}
includeBuild("../../../packages/modules/date-text/android") {
    name = "nve-date-text-android"
}
includeBuild("../../../packages/modules/toggle/android") {
    name = "nve-toggle-android"
}
includeBuild("../../../packages/modules/widgets/android") {
    name = "nve-widgets-android"
}
