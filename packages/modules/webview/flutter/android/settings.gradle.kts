pluginManagement {
    plugins {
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
        maven { url = uri("https://storage.googleapis.com/download.flutter.io") }
    }
}

rootProject.name = "nativeview-webview-flutter-android"

gradle.beforeProject {
    extensions.extraProperties["nativeviewStandaloneGradleTest"] = "true"
}

if (gradle.parent == null && providers.gradleProperty("nativeviewLocalDev").orNull?.toBoolean() != true) {
    includeBuild("../../../../core/host-java") { name = "nativeview-host-java-build" }
    includeBuild("../../../../backends/android") { name = "nativeview-backend-android-build" }
    includeBuild("../../android") { name = "nativeview-webview-android-build" }
}
