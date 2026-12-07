pluginManagement {
    plugins {
        id("com.android.library") version "8.8.2"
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

rootProject.name = "nativeview-canvas-android"

if (gradle.parent == null) {
    includeBuild("../../../core/host-java")
    includeBuild("../../../backends/android")
}
