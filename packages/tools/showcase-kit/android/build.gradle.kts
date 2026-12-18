// Shared Android Views scaffolding for the module example apps (`packages/modules/*/example/android`):
// theme, cards, buttons, inputs, the stage frame, the in-process frame host (plus host-java's
// `PackedSceneBuilder` fixture to build the frames it serves), and bounded logs.
// Consumers: `includeBuild("../../../../tools/showcase-kit/android")` +
// `implementation("io.github.nativeview:nativeview-showcase-android")`. Never published.
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"
version = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")
description = "Shared Android Views scaffolding for NativeView module example apps."

android {
    namespace = "io.github.nativeview.showcase"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        buildConfig = false
    }

    testOptions {
        unitTests.isReturnDefaultValues = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
        allWarningsAsErrors.set(true)
    }
}

dependencies {
    api("io.github.nativeview:nativeview-host-java")
    api(testFixtures("io.github.nativeview:nativeview-host-java"))

    testImplementation("junit:junit:4.13.2")
}
