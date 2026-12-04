plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

val nvCameraFlutterLocalDev =
    findProperty("nativeviewLocalDev")?.toString()?.toBoolean() == true

val nvCameraFlutterVersion: String = providers.gradleProperty("nativeviewVersion").orNull
    ?.takeIf { it.isNotBlank() }
    ?: run {
        val pubspec = file("../pubspec.yaml")
        val match = if (pubspec.isFile) {
            Regex("""(?m)^version:\s*([^\s#]+)""").find(pubspec.readText())
        } else {
            null
        }
        match?.groupValues?.get(1)?.trim('"', '\'')
            ?: throw GradleException("Failed to resolve nativeview_camera_flutter version from ../pubspec.yaml")
    }

android {
    namespace = "io.github.nativeview.camera.flutter"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    sourceSets {
        getByName("main") {
            if (nvCameraFlutterLocalDev) {
                java.srcDirs(
                    "src/main/kotlin",
                    "../../android/src/main/kotlin",
                    "../../../../core/host-java/src/main/java",
                )
                // Flutter renders live camera preview via TextureRegistry.SurfaceProducer, not Compose.
                java.exclude("**/AndroidCameraPreviewBinders.kt")
            } else {
                java.srcDirs("src/main/kotlin")
            }
        }
    }
}

dependencies {
    if (!nvCameraFlutterLocalDev) {
        implementation("io.github.nativeview:nativeview-camera-android:$nvCameraFlutterVersion")
        implementation("io.github.nativeview:nativeview-host-java:$nvCameraFlutterVersion")
    }

    val cameraXVersion = "1.5.3"
    implementation("androidx.activity:activity-ktx:1.10.0")
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("androidx.camera:camera-core:$cameraXVersion")
    implementation("androidx.camera:camera-camera2:$cameraXVersion")
    implementation("androidx.camera:camera-lifecycle:$cameraXVersion")
    implementation("androidx.camera:camera-video:$cameraXVersion")
    implementation("androidx.exifinterface:exifinterface:1.4.1")
}
