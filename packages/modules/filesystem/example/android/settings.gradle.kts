pluginManagement {
    plugins {
        id("com.android.application") version "8.8.2"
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

rootProject.name = "nativeview-filesystem-example-android"

if (gradle.parent == null) {
    includeBuild("../../../../core/host-java")
    includeBuild("../../android") {
        name = "nativeview-filesystem-android"
    }
}
