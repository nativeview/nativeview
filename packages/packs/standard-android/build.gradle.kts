plugins {
    id("com.android.library") version "8.8.2"
    id("org.jetbrains.kotlin.android") version "2.1.10"
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.10"
}

group = "dev.nve"
version = "0.1.0"

android {
    namespace = "dev.nve.standard"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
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

    testOptions {
        unitTests {
            isReturnDefaultValues = true
            isIncludeAndroidResources = true
            all { test ->
                test.useJUnitPlatform()
                test.testLogging {
                    events("passed", "skipped", "failed")
                    showStandardStreams = false
                }
            }
        }
    }
}

dependencies {
    api("dev.nve:nve-host-java")
    api("dev.nve:nve-backend-android")
    api("dev.nve:nve-backend-compose")
    api("dev.nve:nve-app-scene-android")
    api("dev.nve:nve-canvas-android")
    api("dev.nve:nve-canvas-compose")
    api("dev.nve:nve-charts-android")
    api("dev.nve:nve-charts-compose")
    api("dev.nve:nve-clipboard-android")
    api("dev.nve:nve-date-text-android")
    api("dev.nve:nve-date-text-compose")
    api("dev.nve:nve-filesystem-android")
    api("dev.nve:nve-gauge-android")
    api("dev.nve:nve-gauge-compose")
    api("dev.nve:nve-haptics-android")
    api("dev.nve:nve-image-android")
    api("dev.nve:nve-image-compose")
    api("dev.nve:nve-linking-android")
    api("dev.nve:nve-media-fit-android")
    api("dev.nve:nve-progress-android")
    api("dev.nve:nve-progress-compose")
    api("dev.nve:nve-secure-store-android")
    api("dev.nve:nve-svg-android")
    api("dev.nve:nve-svg-compose")
    api("dev.nve:nve-system-env-android")
    api("dev.nve:nve-text-input-android")
    api("dev.nve:nve-text-input-compose")
    api("dev.nve:nve-toggle-android")
    api("dev.nve:nve-toggle-compose")

    val composeBom = platform("androidx.compose:compose-bom:2025.05.00")
    implementation(composeBom)
    implementation("androidx.compose.runtime:runtime")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.10.0")

    testImplementation(testFixtures("dev.nve:nve-host-java"))
    testImplementation(testFixtures("dev.nve:nve-backend-android"))
    testImplementation(testFixtures("dev.nve:nve-charts-android"))
    testImplementation(testFixtures("dev.nve:nve-image-android"))
    testImplementation(testFixtures("dev.nve:nve-svg-android"))

    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.11.4")

    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.11.4")
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation("androidx.test:core:1.6.1")
}
