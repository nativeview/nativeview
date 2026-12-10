import com.android.build.api.dsl.LibraryExtension
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.tasks.KotlinCompile

plugins {
    id("com.android.library")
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

configure<LibraryExtension> {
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
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

if (nvCameraFlutterLocalDev) {
    // Compile the capability's Android sources and host-java straight from the repo checkout.
    androidComponents.onVariants { variant ->
        listOf(
            "../../android/src/main/kotlin",
            "../../../../core/host-java/src/main/java",
        ).forEach { variant.sources.java?.addStaticSourceDirectory(it) }
    }
    // Flutter renders live camera preview via TextureRegistry.SurfaceProducer, not Compose.
    tasks.withType<KotlinCompile>().configureEach {
        exclude("**/AndroidCameraPreviewBinders.kt")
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
    implementation("androidx.camera:camera-view:$cameraXVersion")
    implementation("androidx.exifinterface:exifinterface:1.4.1")
}
