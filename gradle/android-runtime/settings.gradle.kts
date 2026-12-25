pluginManagement {
    plugins {
        id("com.android.library") version "8.8.2"
    }
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2") } // Google's mirror of Maven Central
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2") } // Google's mirror of Maven Central
        mavenCentral()
    }
}

rootProject.name = "nativeview-android-runtime"
