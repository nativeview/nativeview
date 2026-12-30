pluginManagement {
    plugins {
        id("com.android.library") version "8.8.2"
        id("org.jetbrains.kotlin.android") version "2.1.10"
        id("org.jetbrains.kotlin.plugin.compose") version "2.1.10"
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

rootProject.name = "nativeview-text-input-compose"

if (gradle.parent == null) {
    includeBuild("../../../core/host-java")
    includeBuild("../../../backends/android")
    includeBuild("../../../backends/compose")
    includeBuild("../../button/android") { name = "nativeview-button-android" }
    includeBuild("../../button/compose") { name = "nativeview-button-compose" }
    includeBuild("../../native-component/android") { name = "nativeview-native-component-android" }
    includeBuild("../../native-component/compose") { name = "nativeview-native-component-compose" }
    includeBuild("../android") { name = "nativeview-text-input-android" }
}
