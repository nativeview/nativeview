plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")
description = "NativeView standard Android Views and Jetpack Compose pack."

android {
    namespace = "io.github.nativeview.standard"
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
    api("io.github.nativeview:nativeview-host-java")
    api("io.github.nativeview:nativeview-backend-android")
    api("io.github.nativeview:nativeview-backend-compose")
    api("io.github.nativeview:nativeview-app-scene-android")
    api("io.github.nativeview:nativeview-glass-android")
    api("io.github.nativeview:nativeview-glass-compose")
    api("io.github.nativeview:nativeview-particles-android")
    api("io.github.nativeview:nativeview-particles-compose")
    api("io.github.nativeview:nativeview-lottie-android")
    api("io.github.nativeview:nativeview-lottie-compose")
    api("io.github.nativeview:nativeview-button-android")
    api("io.github.nativeview:nativeview-button-compose")
    api("io.github.nativeview:nativeview-canvas-android")
    api("io.github.nativeview:nativeview-canvas-compose")
    api("io.github.nativeview:nativeview-charts-android")
    api("io.github.nativeview:nativeview-charts-compose")
    api("io.github.nativeview:nativeview-checkbox-android")
    api("io.github.nativeview:nativeview-checkbox-compose")
    api("io.github.nativeview:nativeview-clipboard-android")
    api("io.github.nativeview:nativeview-color-picker-android")
    api("io.github.nativeview:nativeview-color-picker-compose")
    api("io.github.nativeview:nativeview-context-menu-android")
    api("io.github.nativeview:nativeview-context-menu-compose")
    api("io.github.nativeview:nativeview-date-picker-android")
    api("io.github.nativeview:nativeview-date-picker-compose")
    api("io.github.nativeview:nativeview-date-text-android")
    api("io.github.nativeview:nativeview-date-text-compose")
    api("io.github.nativeview:nativeview-filesystem-android")
    api("io.github.nativeview:nativeview-gauge-android")
    api("io.github.nativeview:nativeview-gauge-compose")
    api("io.github.nativeview:nativeview-gpu-canvas-android")
    api("io.github.nativeview:nativeview-gpu-canvas-compose")
    api("io.github.nativeview:nativeview-haptics-android")
    api("io.github.nativeview:nativeview-haptics-compose")
    api("io.github.nativeview:nativeview-image-android")
    api("io.github.nativeview:nativeview-image-compose")
    api("io.github.nativeview:nativeview-linking-android")
    api("io.github.nativeview:nativeview-media-fit-android")
    api("io.github.nativeview:nativeview-native-component-android")
    api("io.github.nativeview:nativeview-native-component-compose")
    api("io.github.nativeview:nativeview-progress-android")
    api("io.github.nativeview:nativeview-progress-compose")
    api("io.github.nativeview:nativeview-secure-store-android")
    api("io.github.nativeview:nativeview-segmented-control-android")
    api("io.github.nativeview:nativeview-segmented-control-compose")
    api("io.github.nativeview:nativeview-select-android")
    api("io.github.nativeview:nativeview-select-compose")
    api("io.github.nativeview:nativeview-shader-android")
    api("io.github.nativeview:nativeview-shader-compose")
    api("io.github.nativeview:nativeview-share-android")
    api("io.github.nativeview:nativeview-slider-android")
    api("io.github.nativeview:nativeview-slider-compose")
    api("io.github.nativeview:nativeview-splash-android")
    api("io.github.nativeview:nativeview-stepper-android")
    api("io.github.nativeview:nativeview-stepper-compose")
    api("io.github.nativeview:nativeview-svg-android")
    api("io.github.nativeview:nativeview-svg-compose")
    api("io.github.nativeview:nativeview-system-env-android")
    api("io.github.nativeview:nativeview-text-input-android")
    api("io.github.nativeview:nativeview-text-input-compose")
    api("io.github.nativeview:nativeview-time-picker-android")
    api("io.github.nativeview:nativeview-time-picker-compose")
    api("io.github.nativeview:nativeview-toggle-android")
    api("io.github.nativeview:nativeview-toggle-compose")
    api("io.github.nativeview:nativeview-video-android")
    api("io.github.nativeview:nativeview-video-compose")
    api("io.github.nativeview:nativeview-webview-android")

    val composeBom = platform("androidx.compose:compose-bom:2025.05.00")
    implementation(composeBom)
    implementation("androidx.compose.runtime:runtime")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.10.0")
    implementation("androidx.core:core:1.13.1")

    testImplementation(testFixtures("io.github.nativeview:nativeview-host-java"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-backend-android"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-canvas-android"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-charts-android"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-image-android"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-svg-android"))

    testImplementation("org.junit.jupiter:junit-jupiter:5.14.5")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.14.5")

    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.14.5")
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation("androidx.test:core:1.6.1")
}
