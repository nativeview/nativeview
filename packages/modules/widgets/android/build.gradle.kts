plugins {
    id("com.android.library") version "8.8.2"
}

group = "dev.nve"
version = "0.1.0"

android {
    namespace = "dev.nve.modules.widgets"
    compileSdk = 35

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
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

dependencies {
    implementation("dev.nve:nve-host-java")
    implementation("dev.nve:nve-adaptive-paint-android")
    implementation("dev.nve:nve-media-fit-android")
    implementation("dev.nve:nve-image-android")
    implementation("dev.nve:nve-linking-android")
    implementation("dev.nve:nve-svg-android")
    implementation("dev.nve:nve-gauge-android")
    implementation("dev.nve:nve-progress-android")
    implementation("dev.nve:nve-date-text-android")
    implementation("dev.nve:nve-toggle-android")

    testImplementation(testFixtures("dev.nve:nve-host-java"))
    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.11.4")

    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.11.4")
    testImplementation("org.robolectric:robolectric:4.14.1")
}

tasks.withType<JavaCompile>().configureEach {
    val args = mutableListOf("-Xlint:all", "-Xlint:-options", "-Werror")
    if (name.contains("UnitTest")) {
        // Robolectric JARs reference Android's hidden android.annotation.RequiresApi.
        args.add("-Xlint:-classfile")
    }
    options.compilerArgs.addAll(args)
}
