plugins {
    id("com.android.application") version "8.8.2"
}

val extraJniLibsDir: String? = providers.gradleProperty("nveJniLibsDir").orNull

android {
    namespace = "dev.nve.widgets.demo"
    compileSdk = 35

    defaultConfig {
        applicationId = "dev.nve.widgets.demo"
        minSdk = 24
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    buildFeatures {
        buildConfig = false
    }

    if (!extraJniLibsDir.isNullOrBlank()) {
        sourceSets.named("main") {
            jniLibs.srcDir(extraJniLibsDir)
        }
    }
}

dependencies {
    implementation("dev.nve:nve-host-java")
    implementation("dev.nve:nve-widgets-android")
}

tasks.withType<JavaCompile>().configureEach {
    options.compilerArgs.addAll(listOf("-Xlint:all", "-Xlint:-options", "-Werror"))
}
