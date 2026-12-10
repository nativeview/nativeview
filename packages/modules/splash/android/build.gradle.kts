plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

// The generated `io.github.nativeview.hybrid.HybridSplashHost` (`nv codegen abi`) needs the static Java
// host runtime (`io.github.nativeview.host`).
val nvRepoRoot = projectDir.resolve("../../../..").canonicalFile

android {
    namespace = "io.github.nativeview.splash"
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
