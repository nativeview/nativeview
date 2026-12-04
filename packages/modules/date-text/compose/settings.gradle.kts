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

rootProject.name = "nativeview-date-text-compose"

if (gradle.parent == null) {
    includeBuild("../../../core/host-java")
    includeBuild("../../../backends/android")
    includeBuild("../../../backends/compose")
    includeBuild("../android") { name = "nativeview-date-text-android" }
}
