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

rootProject.name = "nativeview-secure-store-showcase-android"

includeBuild("../../../../core/host-java")
includeBuild("../../android") {
    name = "nativeview-secure-store-android"
}
