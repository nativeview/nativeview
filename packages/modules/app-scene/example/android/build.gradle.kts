plugins {
    id("com.android.application") version "8.8.2"
    id("org.jetbrains.kotlin.android") version "2.1.10"
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.10"
}

android {
    namespace = "dev.nve.appscene.demo"
    compileSdk = 36

    defaultConfig {
        applicationId = "dev.nve.appscene.demo"
        minSdk = 24
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk {
            abiFilters += listOf("arm64-v8a")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
        buildConfig = false
    }

    sourceSets.getByName("main").jniLibs.srcDir(layout.projectDirectory.dir("build-native/jniLibs"))
}

dependencies {
    implementation("dev.nve:compose-kit")
    implementation("androidx.activity:activity-compose:1.10.0")
}
