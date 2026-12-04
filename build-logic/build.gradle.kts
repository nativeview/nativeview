plugins {
    `java-gradle-plugin`
}

java {
    sourceCompatibility = JavaVersion.VERSION_17
    targetCompatibility = JavaVersion.VERSION_17
}

dependencies {
    implementation("com.vanniktech:gradle-maven-publish-plugin:0.35.0")
}

gradlePlugin {
    plugins {
        register("nativeviewMavenPublish") {
            id = "nativeview.maven-publish"
            implementationClass = "io.github.nativeview.buildlogic.NativeViewMavenPublishPlugin"
        }
    }
}
