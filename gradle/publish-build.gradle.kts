import org.gradle.api.artifacts.component.ModuleComponentSelector

plugins {
    id("com.android.library") apply false
    id("org.jetbrains.kotlin.android") apply false
    id("org.jetbrains.kotlin.plugin.compose") apply false
    id("nativeview.maven-publish") apply false
}

val nvVersion = providers.gradleProperty("nativeviewVersion").getOrElse("0.1.0")
val subprojectNames = subprojects.map { it.name }.toSet()

subprojects {
    group = "io.github.nativeview"
    version = nvVersion

    configurations.configureEach {
        resolutionStrategy.dependencySubstitution {
            all {
                val req = requested
                if (req is ModuleComponentSelector && req.group == "io.github.nativeview" && req.module in subprojectNames) {
                    val target = project(":${req.module}")
                    val isTestFixtures = req.requestedCapabilities.any { it.name.endsWith("-test-fixtures") }
                    if (isTestFixtures) {
                        useTarget(
                            variant(target) {
                                capabilities {
                                    requireCapability("io.github.nativeview:${req.module}-test-fixtures")
                                }
                            },
                            "Substitute local NativeView testFixtures project",
                        )
                    } else {
                        useTarget(target, "Substitute local NativeView project")
                    }
                }
            }
        }
    }

    pluginManager.withPlugin("java-library") {
        pluginManager.apply("nativeview.maven-publish")
    }
    pluginManager.withPlugin("com.android.library") {
        pluginManager.apply("nativeview.maven-publish")
    }
}

apply(from = rootProject.file("gradle/spec-sync.gradle.kts"))
