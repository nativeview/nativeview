plugins {
    id("com.android.application") version "8.8.2"
}

val extraJniLibsDir: String? = providers.gradleProperty("nvJniLibsDir").orNull

android {
    namespace = "io.github.nativeview.widgets.demo"
    compileSdk = 35

    defaultConfig {
        applicationId = "io.github.nativeview.widgets.demo"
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
    implementation("io.github.nativeview:nativeview-host-java")
    implementation("io.github.nativeview:nativeview-widgets-android")
}

tasks.withType<JavaCompile>().configureEach {
    options.compilerArgs.addAll(listOf("-Xlint:all", "-Xlint:-options", "-Werror"))
}
