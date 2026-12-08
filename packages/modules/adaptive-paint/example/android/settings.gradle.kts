pluginManagement {
    plugins {
        id("com.android.application") version "8.8.2"
        id("com.android.library") version "8.8.2"
        id("org.jetbrains.kotlin.android") version "2.1.10"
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

rootProject.name = "nativeview-adaptive-paint-example-android"

if (gradle.parent == null) {
    includeBuild("../../../../core/host-java")
    includeBuild("../../android") {
        name = "nativeview-adaptive-paint-android"
    }
}
