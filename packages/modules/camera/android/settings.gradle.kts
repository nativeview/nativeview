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

rootProject.name = "nve-module-camera-android"

if (gradle.parent == null) {
    includeBuild("../../../core/host-java")
    includeBuild("../../media-fit/android") { name = "nve-media-fit-android" }
}
