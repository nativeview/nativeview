import org.gradle.api.artifacts.component.ModuleComponentSelector

plugins {
    id("com.android.application") apply false
    id("com.android.library") apply false
    id("org.jetbrains.kotlin.android") apply false
    id("org.jetbrains.kotlin.plugin.compose") apply false
}

val subprojectNames = subprojects.map { it.name }.toSet()

subprojects {
    group = "io.github.nativeview"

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
                            "Substitute local testFixtures project",
                        )
                    } else {
                        useTarget(target, "Substitute local project")
                    }
                }
            }
        }
    }
}

apply(from = rootProject.file("gradle/nv-spec-sync.gradle.kts"))
