import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "io.github.nativeview.camera.showcase"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.github.nativeview.camera.showcase"
        minSdk = 24
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        buildConfig = false
    }

    testOptions {
        unitTests {
            isReturnDefaultValues = true
            isIncludeAndroidResources = true
            all { test ->
                test.testLogging {
                    events("passed", "skipped", "failed")
                    showStandardStreams = false
                }
            }
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
        allWarningsAsErrors.set(true)
    }
}

dependencies {
    implementation("io.github.nativeview:nativeview-host-java")
    implementation("io.github.nativeview:nativeview-showcase-android")
    implementation("io.github.nativeview:nativeview-media-fit-android")
    implementation("io.github.nativeview:nativeview-camera-android")
    implementation("androidx.activity:activity:1.10.0")
    implementation("androidx.camera:camera-core:1.5.3")
    implementation("androidx.camera:camera-view:1.5.3")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation("androidx.test:core:1.6.1")
    testImplementation("androidx.lifecycle:lifecycle-common:2.8.7")
}
