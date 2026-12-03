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

rootProject.name = "nve-standard-android"

if (gradle.parent == null) {
    includeBuild("../../core/host-java") { name = "nve-host-java" }
    includeBuild("../../backends/android") { name = "nve-backend-android" }
    includeBuild("../../backends/compose") { name = "nve-backend-compose" }
    includeBuild("../../modules/app-scene/android") { name = "nve-app-scene-android" }
    includeBuild("../../modules/clipboard/android") { name = "nve-clipboard-android" }
    includeBuild("../../modules/filesystem/android") { name = "nve-filesystem-android" }
    includeBuild("../../modules/haptics/android") { name = "nve-haptics-android" }
    includeBuild("../../modules/linking/android") { name = "nve-linking-android" }
    includeBuild("../../modules/secure-store/android") { name = "nve-secure-store-android" }
    includeBuild("../../modules/system-env/android") { name = "nve-system-env-android" }
}
