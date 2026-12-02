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

rootProject.name = "nve-app-scene-demo-android"

includeBuild("../../../../../hosts/compose-kit") {
    dependencySubstitution {
        substitute(module("dev.nve:compose-kit")).using(project(":"))
    }
}
