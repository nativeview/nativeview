plugins {
    id("com.android.library") version "8.8.2"
    id("org.jetbrains.kotlin.android") version "2.1.10"
    id("org.jetbrains.kotlin.plugin.compose") version "2.1.10"
}

group = "dev.nve"
version = "0.1.0"

android {
    namespace = "dev.nve.compose"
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
    api("dev.nve:nve-host-java")
    api("dev.nve:nve-backend-android")

    val composeBom = platform("androidx.compose:compose-bom:2025.05.00")
    implementation(composeBom)
    implementation("androidx.compose.runtime:runtime")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:1.10.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")

    // Shared packed-scene and Android test fixtures
    testImplementation(testFixtures("dev.nve:nve-host-java"))
    testImplementation(testFixtures("dev.nve:nve-backend-android"))

    // JUnit 5 (pure-JVM binary codec, scene buffer, state & controller tests)
    testImplementation("org.junit.jupiter:junit-jupiter:5.11.4")
    testRuntimeOnly("org.junit.platform:junit-platform-launcher:1.11.4")

    // JUnit 4 + Vintage Engine + Robolectric (Compose UI tests of `NveSurface`)
    testImplementation("junit:junit:4.13.2")
    testRuntimeOnly("org.junit.vintage:junit-vintage-engine:5.11.4")
    testImplementation("org.robolectric:robolectric:4.14.1")
    testImplementation(composeBom)
    testImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

val nveRepoRoot = projectDir.resolve("../../..").canonicalFile

// Real Kotlin compile & execution verification of `nve-codegen` `export_rn` (Android) +
// `export_compose` generated sources (written inside `build/`, never committed).
val nveExportSpecDir = projectDir.resolve("src/test/resources/export-specs")
val nveExportKotlinOutDir = layout.buildDirectory.dir("generated/nve-export-test")
android.sourceSets.getByName("test").kotlin.srcDir(nveExportKotlinOutDir)

val generateExportKotlinFixtures by tasks.registering {
    group = "codegen"
    description = "Emit real `export_rn` (Android) and `export_compose` .generated.kt test sources via nve-cli."
    inputs.dir(nveExportSpecDir)
    inputs.dir(nveRepoRoot.resolve("packages/core/codegen/src"))
    inputs.dir(nveRepoRoot.resolve("packages/core/codegen/templates"))
    inputs.file(nveRepoRoot.resolve("Cargo.lock"))
    outputs.dir(nveExportKotlinOutDir)
    doLast {
        val outRoot = nveExportKotlinOutDir.get().asFile
        outRoot.deleteRecursively()
        outRoot.mkdirs()
        val specs = nveExportSpecDir.listFiles { f -> f.isFile && f.extension == "rs" }?.sortedBy { it.name }.orEmpty()
        check(specs.isNotEmpty()) { "No export spec Rust fixtures found in $nveExportSpecDir" }

        // Build `nve` once and invoke the compiled binary directly for each spec fixture.
        val buildProc = ProcessBuilder("cargo", "build", "--locked", "-q", "-p", "nve-cli", "--bin", "nve")
            .directory(nveRepoRoot)
            .redirectErrorStream(true)
            .start()
        val buildOut = buildProc.inputStream.bufferedReader().readText()
        val buildRc = buildProc.waitFor()
        check(buildRc == 0) { "cargo build -p nve-cli failed ($buildRc):\n$buildOut" }

        val targetDir = System.getenv("CARGO_TARGET_DIR")?.takeIf { it.isNotBlank() }
            ?.let { raw -> File(raw).let { if (it.isAbsolute) it else nveRepoRoot.resolve(raw) } }
            ?: nveRepoRoot.resolve("target")
        val exeName = if (System.getProperty("os.name").lowercase().contains("win")) "nve.exe" else "nve"
        val nveBin = targetDir.resolve("debug").resolve(exeName)
        check(nveBin.isFile) { "Built nve-cli binary not found at $nveBin" }

        for (spec in specs) {
            val outDir = outRoot.resolve(spec.nameWithoutExtension)
            val proc = ProcessBuilder(
                nveBin.absolutePath,
                "codegen", "export", spec.absolutePath, "--target", "rn,compose", "--out", outDir.absolutePath,
            )
                .directory(nveRepoRoot)
                .redirectErrorStream(true)
                .start()
            val output = proc.inputStream.bufferedReader().readText()
            val rc = proc.waitFor()
            check(rc == 0) { "nve codegen export failed ($rc) for ${spec.name}:\n$output" }
        }
    }
}

tasks.matching {
    it.name.startsWith("compile") && it.name.endsWith("UnitTestKotlin")
}.configureEach {
    dependsOn(generateExportKotlinFixtures)
}
