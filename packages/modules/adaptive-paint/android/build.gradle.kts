plugins {
    id("com.android.library") version "8.8.2"
}

group = "io.github.nativeview"
version = "0.1.0"

android {
    namespace = "io.github.nativeview.modules.adaptivepaint"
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
    options.compilerArgs.addAll(listOf("-Xlint:all", "-Xlint:-options", "-Werror"))
}

dependencies {
    api("io.github.nativeview:nativeview-host-java")
}
