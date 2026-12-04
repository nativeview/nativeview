plugins {
    id("com.android.library")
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
    compileSdk = 35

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
    implementation("io.github.nativeview:nativeview-host-java")
    implementation("io.github.nativeview:nativeview-adaptive-paint-android")
    implementation("io.github.nativeview:nativeview-media-fit-android")
    implementation("io.github.nativeview:nativeview-image-android")
    implementation("io.github.nativeview:nativeview-linking-android")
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

tasks.withType<JavaCompile>().configureEach {
    val args = mutableListOf("-Xlint:all", "-Xlint:-options", "-Werror")
    if (name.contains("UnitTest")) {
        // Robolectric JARs reference Android's hidden android.annotation.RequiresApi.
        args.add("-Xlint:-classfile")
    }
    options.compilerArgs.addAll(args)
}
