plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")

// The generated `io.github.nativeview.hybrid.HybridMediaPickerHost` (`nv codegen abi`) needs the static Java
// host runtime (`io.github.nativeview.host`).
val nvRepoRoot = projectDir.resolve("../../../..").canonicalFile

android {
    namespace = "io.github.nativeview.mediapicker"
    compileSdk = 35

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

    sourceSets.getByName("main").java.srcDir(nvRepoRoot.resolve("packages/core/host-java/src/main/java"))
}

dependencies {
    testImplementation("junit:junit:4.13.2")
}
