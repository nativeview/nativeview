// Zero-dependency NV host runtime for the JVM and Android (`io.github.nativeview.host`, Java 11 bytecode).
// Consumers: `includeBuild("../../packages/core/host-java")` + `implementation("io.github.nativeview:nativeview-host-java")`.
plugins {
    `java-library`
    `java-test-fixtures`
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.2.0")
description = "Zero-dependency NativeView JVM/Android host runtime (SceneReader, WireCodec, XXH64)."

tasks.withType<JavaCompile>().configureEach {
    options.release.set(11)
    options.compilerArgs.addAll(listOf("-Xlint:all", "-Werror"))
}

// Multi-Release JAR (META-INF/versions/22) for JDK 22+ desktop FFM transport (`FfmNvTransport`),
// keeping the base JAR 100% Java 11 bytecode for Android ART and JVM 11-21.
if (JavaVersion.current().isCompatibleWith(JavaVersion.VERSION_22)) {
    val java22 by sourceSets.creating {
        java.srcDir("src/main/java22")
        compileClasspath += sourceSets["main"].output
    }
    tasks.named<JavaCompile>(java22.compileJavaTaskName) {
        options.release.set(22)
        options.compilerArgs.addAll(listOf("-Xlint:all", "-Werror"))
    }
    tasks.named<Jar>("jar") {
        into("META-INF/versions/22") {
            from(java22.output)
        }
        manifest {
            attributes("Multi-Release" to "true")
        }
    }
}

// The suite is a plain `main` (no test framework download), so it also runs offline.
val hostTests by tasks.registering(JavaExec::class) {
    description = "Runs the host-java golden-vector, codec, and table/scene suites."
    group = "verification"
    classpath = sourceSets["test"].runtimeClasspath
    mainClass.set("io.github.nativeview.host.HostTestMain")
}

tasks.register<JavaExec>("windowAppearanceJniTest") {
    description = "Checks Rust appearance propagation with --args='<absolute shell JNI library> <absolute kitchen sink library>'."
    group = "verification"
    classpath = sourceSets["test"].runtimeClasspath
    mainClass.set("io.github.nativeview.host.WindowAppearanceJniTest")
    jvmArgs("-Xcheck:jni")
}

// `gradle test` / `gradle check` run the suite; the framework-based `Test` task has nothing to run.
tasks.test {
    enabled = false
    dependsOn(hostTests)
}
