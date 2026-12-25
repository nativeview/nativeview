dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        maven { url = uri("https://maven-central.storage-download.googleapis.com/maven2") } // Google's mirror of Maven Central
        mavenCentral()
        gradlePluginPortal()
    }
}

rootProject.name = "build-logic"
