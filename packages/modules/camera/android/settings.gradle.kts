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

rootProject.name = "nativeview-module-camera-android"

if (gradle.parent == null) {
    includeBuild("../../../core/host-java")
    includeBuild("../../media-fit/android") { name = "nativeview-media-fit-android" }
}
