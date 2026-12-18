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

rootProject.name = "nativeview-companion-android"

val repoRoot = settingsDir.parentFile.parentFile.parentFile.parentFile
includeBuild(repoRoot.resolve("packages/core/host-java"))
includeBuild(repoRoot.resolve("packages/backends/android"))
includeBuild(repoRoot.resolve("packages/backends/compose"))
includeBuild(repoRoot.resolve("packages/packs/standard-android"))
includeBuild(repoRoot.resolve("packages/modules/camera/android"))
includeBuild(repoRoot.resolve("packages/modules/media-picker/android"))
includeBuild(repoRoot.resolve("packages/modules/notifications/android"))
includeBuild(repoRoot.resolve("packages/modules/notifications/android-live"))
includeBuild(repoRoot.resolve("packages/modules/share/android"))
includeBuild(repoRoot.resolve("packages/modules/web-auth/android"))
