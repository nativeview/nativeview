plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.2.0")

android {
    namespace = "io.github.nativeview.modules.textinput.compose"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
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

    // Hardware focus sequences run unchanged under Robolectric and Android instrumentation.
    sourceSets.getByName("test").kotlin.srcDir("src/test/shared")
    sourceSets.getByName("androidTest").kotlin.srcDir("src/test/shared")

    testOptions {
        targetSdk = 36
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

// The Android fixture artifact also contains JVM-only Robolectric helpers.
configurations.named("androidTestImplementation") { exclude(group = "org.robolectric") }

dependencies {
    api("io.github.nativeview:nativeview-text-input-android")
    api("io.github.nativeview:nativeview-backend-compose")

    val composeBom = platform("androidx.compose:compose-bom:2025.05.00")
    implementation(composeBom)
    implementation("androidx.compose.runtime:runtime")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")

    testImplementation("io.github.nativeview:nativeview-button-compose")
    testImplementation("io.github.nativeview:nativeview-native-component-compose")
    testImplementation(testFixtures("io.github.nativeview:nativeview-host-java"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-backend-android"))
    testImplementation("org.junit.jupiter:junit-jupiter:5.14.5")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.14.5")

    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.14.5")
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation(composeBom)
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")

    androidTestImplementation(testFixtures("io.github.nativeview:nativeview-host-java"))
    androidTestImplementation(testFixtures("io.github.nativeview:nativeview-backend-android"))
    androidTestImplementation("io.github.nativeview:nativeview-button-compose")
    androidTestImplementation("io.github.nativeview:nativeview-native-component-compose")
    androidTestImplementation(composeBom)
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
}
