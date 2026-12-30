plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.2.0")

val nvAndroidSdkDir =
    System.getenv("ANDROID_HOME")
        ?: System.getenv("ANDROID_SDK_ROOT")
        ?: "${System.getProperty("user.home")}/Library/Android/sdk"
val nvHasAndroidNdk =
    !System.getenv("ANDROID_NDK_HOME").isNullOrEmpty() ||
        !System.getenv("ANDROID_NDK_ROOT").isNullOrEmpty() ||
        file("$nvAndroidSdkDir/ndk").listFiles()?.any { it.isDirectory } == true
val nvEnableCameraNativeBuild =
    providers.gradleProperty("nvSkipCameraNativeBuild").orNull?.toBoolean() != true &&
        nvHasAndroidNdk

android {
    namespace = "io.github.nativeview.camera"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
        if (nvEnableCameraNativeBuild) {
            val rustStaticLib = providers.gradleProperty("nvCameraRustStaticLib").orNull
                ?: System.getenv("NV_CAMERA_RUST_STATICLIB")
            ndk {
                if (!rustStaticLib.isNullOrEmpty()) {
                    abiFilters += listOf("arm64-v8a")
                } else {
                    abiFilters += listOf("arm64-v8a", "x86_64", "armeabi-v7a", "x86")
                }
            }
            externalNativeBuild {
                cmake {
                    targets("nv_camera_barcode_jni_shared")
                    if (!rustStaticLib.isNullOrEmpty()) {
                        arguments("-DNV_CAMERA_RUST_STATICLIB=$rustStaticLib")
                    }
                }
            }
        }
    }

    if (nvEnableCameraNativeBuild) {
        externalNativeBuild {
            cmake {
                path = file("jni/CMakeLists.txt")
            }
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
    api("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.8.1")
    implementation("io.github.nativeview:nativeview-media-fit-android")
    val composeBom = platform("androidx.compose:compose-bom:2025.05.00")
    implementation(composeBom)
    implementation("androidx.compose.runtime:runtime")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.10.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")

    // Opt-in Jetpack CameraX 1.5.3 + Camera2Interop + Compose Viewfinder + ExifInterface
    val cameraXVersion = "1.5.3"
    implementation("androidx.camera:camera-core:$cameraXVersion")
    implementation("androidx.camera:camera-camera2:$cameraXVersion")
    implementation("androidx.camera:camera-lifecycle:$cameraXVersion")
    implementation("androidx.camera:camera-video:$cameraXVersion")
    implementation("androidx.camera:camera-view:$cameraXVersion")
    implementation("androidx.camera:camera-compose:$cameraXVersion")
    implementation("androidx.exifinterface:exifinterface:1.4.1")

    // JUnit 5 (binary codec & backend tests)
    testImplementation("org.junit.jupiter:junit-jupiter:5.14.5")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.14.5")

    // JUnit 4 + Vintage Engine + Robolectric (Compose + CameraX lifecycle tests)
    testImplementation("androidx.concurrent:concurrent-futures:1.1.0")
    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.14.5")
    testImplementation("org.robolectric:robolectric:4.14.1")
}
