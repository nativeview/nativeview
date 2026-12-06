// Module-free Android JNI runtime AAR packaging 4-ABI `libnv_android_shell.so` and
// `libnativeview_image.so` (`arm64-v8a`, `x86_64`, `armeabi-v7a`, `x86`), consumed by
// `nativeview-backend-android`, `nativeview-backend-compose`, `@nativeview/rn`, and `@nativeview/nitro-ui`.
//
// In CI (`release.yml`), `NV_ANDROID_RUNTIME_DIR` (or `-PnvAndroidRuntimeDir=...`) points to the
// unpacked `libnv_runtime-vX.Y.Z-android-all` archive containing `jniLibs/<abi>/{libnv_android_shell.so,libnativeview_image.so}`.
plugins {
    id("com.android.library")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0-rc.1")
description = "NativeView Android 4-ABI JNI runtime library (libnv_android_shell.so + libnativeview_image.so)."

val runtimeJniLibsDir: File? = providers.gradleProperty("nvAndroidRuntimeDir").orNull
    ?.takeIf { it.isNotBlank() }
    ?.let { File(it, "jniLibs") }
    ?: System.getenv("NV_ANDROID_RUNTIME_DIR")
        ?.takeIf { it.isNotBlank() }
        ?.let { File(it, "jniLibs") }

android {
    namespace = "io.github.nativeview.android.runtime"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    buildFeatures {
        buildConfig = false
    }

    sourceSets {
        getByName("main") {
            if (runtimeJniLibsDir != null && runtimeJniLibsDir.isDirectory) {
                jniLibs.srcDir(runtimeJniLibsDir)
            }
        }
    }
}

val requiredAbis = listOf("arm64-v8a", "x86_64", "armeabi-v7a", "x86")
val requiredLibs = listOf("libnv_android_shell.so", "libnativeview_image.so")
gradle.taskGraph.whenReady {
    val publishingCentral = allTasks.any { it.name.lowercase().contains("mavencentral") }
    if (publishingCentral) {
        if (runtimeJniLibsDir == null || !runtimeJniLibsDir.isDirectory) {
            throw GradleException(
                "nativeview-android-runtime requires NV_ANDROID_RUNTIME_DIR (or -PnvAndroidRuntimeDir=...) " +
                    "pointing to unpacked jniLibs/<abi>/{libnv_android_shell.so,libnativeview_image.so} when publishing to Maven Central.",
            )
        }
        val missingLibs = requiredAbis.flatMap { abi ->
            requiredLibs.mapNotNull { lib ->
                if (File(runtimeJniLibsDir, "$abi/$lib").isFile) null else "$abi/$lib"
            }
        }
        if (missingLibs.isNotEmpty()) {
            throw GradleException(
                "nativeview-android-runtime is missing required native libraries $missingLibs " +
                    "under '${runtimeJniLibsDir.absolutePath}'. Refusing to publish an incomplete AAR to Maven Central.",
            )
        }
    }
}
