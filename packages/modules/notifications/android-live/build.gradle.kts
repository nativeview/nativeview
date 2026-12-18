// Android Live Update content policy shared by `nativeview-notifications-android` and
// `nativeview-widgets-android`: no manifest entries, no dependencies.
plugins {
    id("com.android.library")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0-rc.1")

android {
    namespace = "io.github.nativeview.notifications.live"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    buildFeatures {
        buildConfig = false
    }
}

tasks.withType<JavaCompile>().configureEach {
    if (!name.contains("Test")) {
        options.compilerArgs.addAll(listOf("-Xlint:all", "-Xlint:-options", "-Werror"))
    }
}
