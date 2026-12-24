import org.gradle.api.artifacts.component.ModuleComponentSelector
import org.gradle.api.tasks.testing.Test
import org.gradle.api.tasks.testing.TestDescriptor
import org.gradle.api.tasks.testing.TestListener
import org.gradle.api.tasks.testing.TestResult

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

// A test that does not run must not look like a test that passed ([INV:no-silent-tests]).
val liveTestsRequired = providers.environmentVariable("NV_REQUIRE_LIVE_TESTS").orNull == "1"

subprojects {
    configurations.configureEach {
        resolutionStrategy.eachDependency {
            val outdated = requested.group == "org.junit.platform" &&
                requested.version.orEmpty().startsWith("1.") &&
                requested.version!!.split(".")[1].toInt() < 13
            if (outdated) {
                throw GradleException(
                    "$requested does not report the test methods it ignores: use JUnit 5.13 / Platform 1.13 or newer.",
                )
            }
        }
    }

    tasks.withType<Test>().configureEach {
        // JUnit ignores a `@Test` method that returns a value (`fun x() = runBlocking { … }`), is
        // private, or is static, and only warns about it. As a critical issue it fails the task.
        systemProperty("junit.platform.discovery.issue.severity.critical", "WARNING")

        if (liveTestsRequired) {
            // The native libraries are no task inputs: a cached result says nothing about them.
            outputs.upToDateWhen { false }
            outputs.doNotCacheIf("live tests load native libraries") { true }
        }

        val executed = java.util.concurrent.atomic.AtomicInteger()
        val skipped = java.util.concurrent.ConcurrentSkipListSet<String>()
        addTestListener(object : TestListener {
            override fun beforeSuite(suite: TestDescriptor) = Unit
            override fun beforeTest(test: TestDescriptor) = Unit
            override fun afterSuite(suite: TestDescriptor, result: TestResult) = Unit
            override fun afterTest(test: TestDescriptor, result: TestResult) {
                executed.incrementAndGet()
                if (result.resultType == TestResult.ResultType.SKIPPED) {
                    skipped += "${test.className}.${test.name}"
                }
            }
        })
        doLast {
            if (executed.get() == 0 && project.file("src/test").isDirectory) {
                throw GradleException("$path has test classes, but no test engine ran a test from them.")
            }
            if (skipped.isEmpty()) return@doLast
            val report = "$path skipped ${skipped.size} test(s): ${skipped.joinToString()}"
            if (liveTestsRequired) throw GradleException(report)
            logger.warn(report)
        }
    }
}

apply(from = rootProject.file("gradle/spec-sync.gradle.kts"))
apply(from = rootProject.file("gradle/robolectric.gradle.kts"))
