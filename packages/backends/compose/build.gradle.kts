plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")
description = "NativeView Jetpack Compose rendering backend."

android {
    namespace = "io.github.nativeview.compose"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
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
        targetSdk = 36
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
    api("io.github.nativeview:nativeview-backend-android")

    val composeBom = platform("androidx.compose:compose-bom:2025.05.00")
    implementation(composeBom)
    implementation("androidx.compose.runtime:runtime")
    implementation("androidx.compose.animation:animation")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.10.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")

    // Shared packed-scene and Android test fixtures
    testImplementation(testFixtures("io.github.nativeview:nativeview-host-java"))
    testImplementation(testFixtures("io.github.nativeview:nativeview-backend-android"))

    // JUnit 5 (pure-JVM binary codec, scene buffer, state & controller tests)
    testImplementation("org.junit.jupiter:junit-jupiter:5.14.5")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.14.5")

    // JUnit 4 + Vintage Engine + Robolectric (Compose UI tests of `NvSurface`)
    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.14.5")
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation(composeBom)
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")

    // On-device / Android Emulator (`connectedDebugAndroidTest`) Compose instrumentation
    androidTestImplementation(testFixtures("io.github.nativeview:nativeview-host-java"))
    androidTestImplementation(composeBom)
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
}

val nvRepoRoot = projectDir.resolve("../../..").canonicalFile

// Real Kotlin compile & execution verification of `nativeview-codegen` `export_rn` (Android) +
// `export_compose` generated sources (written inside `build/`, never committed).
val nvExportSpecDir = projectDir.resolve("src/test/resources/export-specs")
val nvExportKotlinOutDir = layout.buildDirectory.dir("generated/nv-export-test")
android.sourceSets.getByName("test").kotlin.srcDir(nvExportKotlinOutDir)

val generateExportKotlinFixtures by tasks.registering {
    group = "codegen"
    description = "Emit real `export_rn` (Android) and `export_compose` .generated.kt test sources via nativeview-cli."
    inputs.dir(nvExportSpecDir)
    inputs.dir(nvRepoRoot.resolve("packages/core/codegen/src"))
    inputs.dir(nvRepoRoot.resolve("packages/core/codegen/templates"))
    inputs.file(nvRepoRoot.resolve("Cargo.lock"))
    outputs.dir(nvExportKotlinOutDir)
    doLast {
        val outRoot = nvExportKotlinOutDir.get().asFile
        outRoot.deleteRecursively()
        outRoot.mkdirs()
        val specs = nvExportSpecDir.listFiles { f -> f.isFile && f.extension == "rs" }?.sortedBy { it.name }.orEmpty()
        check(specs.isNotEmpty()) { "No export spec Rust fixtures found in $nvExportSpecDir" }

        // Build `nv` once and invoke the compiled binary directly for each spec fixture.
        val buildProc = ProcessBuilder("cargo", "build", "--locked", "-q", "-p", "nativeview-cli", "--bin", "nv")
            .directory(nvRepoRoot)
            .redirectErrorStream(true)
            .start()
        val buildOut = buildProc.inputStream.bufferedReader().readText()
        val buildRc = buildProc.waitFor()
        check(buildRc == 0) { "cargo build -p nativeview-cli failed ($buildRc):\n$buildOut" }

        val targetDir = System.getenv("CARGO_TARGET_DIR")?.takeIf { it.isNotBlank() }
            ?.let { raw -> File(raw).let { if (it.isAbsolute) it else nvRepoRoot.resolve(raw) } }
            ?: nvRepoRoot.resolve("target")
        val exeName = if (System.getProperty("os.name").lowercase().contains("win")) "nv.exe" else "nv"
        val nvBin = targetDir.resolve("debug").resolve(exeName)
        check(nvBin.isFile) { "Built nativeview-cli binary not found at $nvBin" }

        for (spec in specs) {
            val outDir = outRoot.resolve(spec.nameWithoutExtension)
            val proc = ProcessBuilder(
                nvBin.absolutePath,
                "codegen", "export", spec.absolutePath, "--target", "rn,compose", "--out", outDir.absolutePath,
            )
                .directory(nvRepoRoot)
                .redirectErrorStream(true)
                .start()
            val output = proc.inputStream.bufferedReader().readText()
            val rc = proc.waitFor()
            check(rc == 0) { "nv codegen export failed ($rc) for ${spec.name}:\n$output" }
        }
    }
}

tasks.matching {
    it.name.startsWith("compile") && it.name.endsWith("UnitTestKotlin")
}.configureEach {
    dependsOn(generateExportKotlinFixtures)
}
