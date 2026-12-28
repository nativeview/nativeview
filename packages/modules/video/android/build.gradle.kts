plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.2.0")

android {
    namespace = "io.github.nativeview.video"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    kotlinOptions {
        jvmTarget = "11"
    }

    buildFeatures {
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

tasks.withType<JavaCompile>().configureEach {
    if (!name.contains("Test")) {
        options.compilerArgs.addAll(listOf("-Xlint:all", "-Xlint:-options", "-Werror"))
    }
}

dependencies {
    api("io.github.nativeview:nativeview-host-java")
    api("io.github.nativeview:nativeview-media-fit-android")
    api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.1")
    api("io.github.nativeview:nativeview-backend-android")
    implementation("androidx.startup:startup-runtime:1.2.0")

    testImplementation(testFixtures("io.github.nativeview:nativeview-host-java"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-backend-android"))
    testImplementation("org.junit.jupiter:junit-jupiter:5.14.5")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.14.5")

    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.14.5")
    testImplementation("org.robolectric:robolectric:4.14.1")
}
