plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

group = "io.github.nativeview"

val nvWebAuthFlutterLocalDev =
    findProperty("nativeviewLocalDev")?.toString()?.toBoolean() == true

val nvWebAuthStandaloneGradleTest =
    findProperty("nativeviewStandaloneGradleTest")?.toString()?.toBoolean() == true

val nvWebAuthFlutterVersion: String = providers.gradleProperty("nativeviewVersion").orNull
    ?.takeIf { it.isNotBlank() }
    ?: "0.1.0-rc.1"

version = nvWebAuthFlutterVersion

val nvWebAuthFlutterEmbeddingVersion =
    providers.gradleProperty("flutterEmbeddingVersion")
        .getOrElse("1.0.0-5f77625673248ee5846fbcaf5d3e1a3878386fd7")

android {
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

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        buildConfig = false
    }

    sourceSets {
        getByName("main") {
            if (nvWebAuthFlutterLocalDev) {
                java.srcDirs(
                    "src/main/kotlin",
                    "../../android/src/main/java",
                    "../../android/src/main/kotlin",
                    "../../../../core/host-java/src/main/java",
                )
            } else {
                java.srcDirs("src/main/kotlin")
            }
        }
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
