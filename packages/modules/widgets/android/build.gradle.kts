import java.util.zip.ZipFile

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")
description = "NativeView Android AppWidgets & RemoteViews module (bundles libnv_widgets_jni.so)."

val nvRepoRoot = projectDir.resolve("../../../..").canonicalFile
val nvHasGeneratedAbiHeaders =
    nvRepoRoot.resolve("packages/core/host-cxx/include/nv/generated/nv_abi.generated.h").isFile &&
        nvRepoRoot.resolve("packages/modules/widgets/cxx/include/nv/widgets/WidgetsHybridSpec.generated.hpp").isFile
val nvEnableWidgetsNativeBuild =
    providers.gradleProperty("nvSkipWidgetsNativeBuild").orNull?.toBoolean() != true &&
        nvHasGeneratedAbiHeaders

android {
    namespace = "io.github.nativeview.modules.widgets"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
        if (nvEnableWidgetsNativeBuild) {
            ndk {
                abiFilters += listOf("arm64-v8a", "x86_64", "armeabi-v7a", "x86")
            }
            externalNativeBuild {
                cmake {
                    targets("nv_widgets_jni_shared")
                }
            }
        }
    }

    if (nvEnableWidgetsNativeBuild) {
        externalNativeBuild {
            cmake {
                path = file("jni/CMakeLists.txt")
            }
        }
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

dependencies {
    api("io.github.nativeview:nativeview-host-java")
    api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.1")
    implementation("io.github.nativeview:nativeview-adaptive-paint-android")
    implementation("io.github.nativeview:nativeview-media-fit-android")
    implementation("io.github.nativeview:nativeview-image-android")
    implementation("io.github.nativeview:nativeview-linking-android")
    implementation("io.github.nativeview:nativeview-notifications-android-live")
    implementation("io.github.nativeview:nativeview-svg-android")
    implementation("io.github.nativeview:nativeview-gauge-android")
    implementation("io.github.nativeview:nativeview-progress-android")
    implementation("io.github.nativeview:nativeview-date-text-android")
    implementation("io.github.nativeview:nativeview-toggle-android")

    testImplementation(testFixtures("io.github.nativeview:nativeview-host-java"))
    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.11.4")

    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.11.4")
    testImplementation("org.robolectric:robolectric:4.14.1")
}

val requiredWidgetsAbis = listOf("arm64-v8a", "x86_64", "armeabi-v7a", "x86")
gradle.taskGraph.whenReady {
    val publishingCentral = allTasks.any { it.name.lowercase().contains("mavencentral") }
    if (publishingCentral) {
        if (!nvHasGeneratedAbiHeaders) {
            throw GradleException(
                "nativeview-widgets-android requires materialized generated headers " +
                    "(packages/core/host-cxx/include/nv/generated/nv_abi.generated.h and " +
                    "packages/modules/widgets/cxx/include/nv/widgets/WidgetsHybridSpec.generated.hpp) " +
                    "when publishing to Maven Central.",
            )
        }
        if (!nvEnableWidgetsNativeBuild) {
            throw GradleException(
                "nativeview-widgets-android cannot skip native CMake build (-PnvSkipWidgetsNativeBuild=true) " +
                    "when publishing to Maven Central.",
            )
        }
    }
}

tasks.matching { it.name == "bundleReleaseAar" }.configureEach {
    doLast {
        val publishingCentral = gradle.taskGraph.allTasks.any { it.name.lowercase().contains("mavencentral") }
        if (publishingCentral) {
            val aars = outputs.files.files.filter { it.isFile && it.extension == "aar" }
            if (aars.isEmpty()) {
                throw GradleException("nativeview-widgets-android: bundleReleaseAar produced no .aar file.")
            }
            for (aar in aars) {
                ZipFile(aar).use { zip ->
                    val missing = requiredWidgetsAbis.filter { abi ->
                        zip.getEntry("jni/$abi/libnv_widgets_jni.so") == null
                    }
                    if (missing.isNotEmpty()) {
                        throw GradleException(
                            "nativeview-widgets-android: ${aar.name} is missing jni/<abi>/libnv_widgets_jni.so " +
                                "for ABI(s) $missing. Refusing to publish a native-less AAR to Maven Central.",
                        )
                    }
                }
            }
        }
    }
}

tasks.withType<JavaCompile>().configureEach {
    val args = mutableListOf("-Xlint:all", "-Xlint:-options", "-Werror")
    if (name.contains("UnitTest")) {
        // Robolectric JARs reference Android's hidden android.annotation.RequiresApi.
        args.add("-Xlint:-classfile")
    }
    options.compilerArgs.addAll(args)
}
