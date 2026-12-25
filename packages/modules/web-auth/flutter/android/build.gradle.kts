import com.android.build.api.dsl.LibraryExtension
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
}

group = "io.github.nativeview"

val nvWebAuthFlutterLocalDev =
    providers.gradleProperty("nativeviewLocalDev").orNull?.toBoolean() == true

val nvWebAuthStandaloneGradleTest =
    findProperty("nativeviewStandaloneGradleTest")?.toString()?.toBoolean() == true

val nvWebAuthFlutterVersion: String = providers.gradleProperty("nativeviewVersion").orNull
    ?.takeIf { it.isNotBlank() }
    ?: run {
        val pubspec = file("../pubspec.yaml")
        val match = if (pubspec.isFile) {
            Regex("""(?m)^version:\s*([^\s#]+)""").find(pubspec.readText())
        } else {
            null
        }
        match?.groupValues?.get(1)?.trim('"', '\'')
            ?: throw GradleException("Failed to resolve nativeview_web_auth_flutter version from ../pubspec.yaml")
    }

version = nvWebAuthFlutterVersion

val nvWebAuthFlutterEmbeddingVersion =
    providers.gradleProperty("flutterEmbeddingVersion")
        .getOrElse("1.0.0-5f77625673248ee5846fbcaf5d3e1a3878386fd7")

configure<LibraryExtension> {
    namespace = "io.github.nativeview.webauth.flutter"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    if (nvWebAuthFlutterLocalDev) {
        // Compile the capability's Android sources and host-java straight from the repo checkout.
        // Source-set directories (not `variant.sources`) reach every compiler: AGP 9 built-in Kotlin
        // with or without product flavors, and KGP on AGP 8, which never reads `sources.kotlin`.
        sourceSets.getByName("main") {
            kotlin.directories += "../../android/src/main/kotlin"
            java.directories += listOf(
                "../../android/src/main/java",
                "../../../../core/host-java/src/main/java",
            )
            // The compiled-in host's Custom Tabs / browser `<queries>`.
            manifest.srcFile("../../android/src/main/AndroidManifest.xml")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.JVM_17)
    }
}

dependencies {
    if (!nvWebAuthFlutterLocalDev) {
        implementation("io.github.nativeview:nativeview-web-auth-android:$nvWebAuthFlutterVersion")
        implementation("io.github.nativeview:nativeview-host-java:$nvWebAuthFlutterVersion")
    }

    if (nvWebAuthStandaloneGradleTest) {
        compileOnly("io.flutter:flutter_embedding_debug:$nvWebAuthFlutterEmbeddingVersion")
        testImplementation("io.flutter:flutter_embedding_debug:$nvWebAuthFlutterEmbeddingVersion")
    }
}
