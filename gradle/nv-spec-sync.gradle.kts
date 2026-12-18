import org.gradle.api.GradleException
import java.io.File
import java.security.MessageDigest

// Shared Gradle pre-compile guard ensuring no Android / JVM module build can ever compile stale
// `*.generated.*` hybrid bindings (e.g. after a spec edit, ID-scheme update, or branch switch).
//
// Applied from `gradle/test-build.gradle.kts` and `gradle/publish-build.gradle.kts`.
// - Fast path (< 2 ms): checks `../nv_spec.generated.stamp` SHA-256 digests of spec inputs and
//   `android/` generated outputs plus core codegen/hash source mtimes.
// - On missing stamp or drift:
//   - If `NV_CODEGEN_CHECK=1` (or `-PnvCodegenCheck=true`), fails the build immediately.
//   - Otherwise runs `cargo build --locked -p <crate>` so the crate's `build.rs` regenerates
//     every language leaf, then re-verifies the stamp (failing if still drifted or `cargo` fails).
// - Opt-out: `-PnvSkipCodegen=true` or `NV_SKIP_CODEGEN=1`.

val nvRepoRoot: File = rootProject.projectDir
val nvSkipCodegen: Boolean =
    (providers.gradleProperty("nvSkipCodegen").orNull?.equals("true", ignoreCase = true) == true) ||
        (System.getenv("NV_SKIP_CODEGEN") in setOf("1", "true", "TRUE", "yes", "YES"))
val nvCodegenCheckOnly: Boolean =
    (providers.gradleProperty("nvCodegenCheck").orNull?.equals("true", ignoreCase = true) == true) ||
        (System.getenv("NV_CODEGEN_CHECK") in setOf("1", "true", "TRUE", "yes", "YES"))

fun nvSha256Hex(file: File): String {
    val md = MessageDigest.getInstance("SHA-256")
    file.inputStream().buffered().use { stream ->
        val buf = ByteArray(8192)
        while (true) {
            val n = stream.read(buf)
            if (n <= 0) break
            md.update(buf, 0, n)
        }
    }
    return md.digest().joinToString("") { "%02x".format(it) }
}

fun nvParseSpecPackageName(cargoToml: File): String? {
    if (!cargoToml.isFile) return null
    val text = cargoToml.readText()
    if (!Regex("""(?m)^\[package\.metadata\.nativeview]\s*$""").containsMatchIn(text)) return null
    if (!Regex("""(?m)^\s*spec\s*=\s*"[^"]+"""").containsMatchIn(text)) return null
    val pkgMatch = Regex("""(?ms)^\[package]\s.*?^\s*name\s*=\s*"([^"]+)"""").find(text)
    return pkgMatch?.groupValues?.get(1)
}

fun nvLatestCoreCodegenMtime(repoRoot: File): Long {
    var latest = 0L
    for (rel in listOf(
        "packages/core/hash/src",
        "packages/core/hybrid-spec/src",
        "packages/core/codegen/src",
        "packages/core/codegen/templates",
    )) {
        val dir = File(repoRoot, rel)
        if (!dir.isDirectory) continue
        dir.walkTopDown().forEach { f ->
            if (f.isFile && f.lastModified() > latest) {
                latest = f.lastModified()
            }
        }
    }
    return latest
}

fun nvVerifySpecStamp(crateDir: File, repoRoot: File): String? {
    val stampFile = File(crateDir, "nv_spec.generated.stamp")
    if (!stampFile.isFile) {
        return "missing ${stampFile.relativeTo(repoRoot).path}"
    }
    val stampMtime = stampFile.lastModified()
    val coreMtime = nvLatestCoreCodegenMtime(repoRoot)
    if (coreMtime > stampMtime) {
        return "core codegen/hash sources changed after ${stampFile.name}"
    }
    var sawFormat = false
    var sawScheme = false
    var inputCount = 0
    for (raw in stampFile.readLines()) {
        val line = raw.trim()
        if (line.isEmpty()) continue
        when {
            line.startsWith("format=") -> {
                if (line != "format=1") return "unsupported stamp format `$line`"
                sawFormat = true
            }
            line.startsWith("id_scheme=") -> {
                if (line != "id_scheme=xxh64-v1:0x10000000:0x0FFFFFFF:abi=1") {
                    return "ID scheme drifted (`$line`)"
                }
                sawScheme = true
            }
            line.startsWith("input=") -> {
                val rest = line.removePrefix("input=")
                val sep = rest.lastIndexOf(' ')
                if (sep <= 0) return "malformed stamp input line `$line`"
                val rel = rest.substring(0, sep)
                val want = rest.substring(sep + 1)
                val f = File(crateDir, rel)
                if (!f.isFile) return "missing spec input `$rel`"
                val got = nvSha256Hex(f)
                if (got != want) return "spec input `$rel` changed since bindings were generated"
                inputCount++
            }
            line.startsWith("output=") -> {
                val rest = line.removePrefix("output=")
                val sep = rest.lastIndexOf(' ')
                if (sep <= 0) return "malformed stamp output line `$line`"
                val rel = rest.substring(0, sep)
                if (!rel.startsWith("android/")) continue
                val want = rest.substring(sep + 1)
                val f = File(crateDir, rel)
                if (!f.isFile) return "missing generated binding `$rel`"
                val got = nvSha256Hex(f)
                if (got != want) return "stale generated binding `$rel` (content hash mismatch)"
            }
        }
    }
    if (!sawFormat || !sawScheme || inputCount == 0) {
        return "incomplete ${stampFile.name}"
    }
    return null
}

fun nvFindCargo(): String {
    val home = System.getProperty("user.home") ?: ""
    val candidates = listOfNotNull(
        System.getenv("CARGO_HOME")?.let { File(it, "bin/cargo") },
        File(home, ".cargo/bin/cargo"),
        File("/usr/local/bin/cargo"),
        File("/opt/homebrew/bin/cargo"),
    )
    return candidates.firstOrNull { it.canExecute() }?.absolutePath ?: "cargo"
}

if (!nvSkipCodegen) {
    subprojects {
        val crateDir = projectDir.parentFile ?: return@subprojects
        val pkgName = nvParseSpecPackageName(File(crateDir, "Cargo.toml")) ?: return@subprojects

        val syncTask = tasks.register("ensureNvSpecBindings") {
            group = "nativeview"
            description = "Ensures generated hybrid bindings for $pkgName are fresh before compilation."
            outputs.upToDateWhen { false }
            doLast {
                val reason = nvVerifySpecStamp(crateDir, nvRepoRoot) ?: return@doLast
                if (nvCodegenCheckOnly) {
                    throw GradleException(
                        "NativeView spec binding drift in `$pkgName` ($reason). " +
                            "Run `cargo build --locked -p $pkgName` to regenerate.",
                    )
                }
                logger.lifecycle("[nv-spec-sync] regenerating bindings for $pkgName ($reason)")
                val cargo = nvFindCargo()
                val proc = ProcessBuilder(cargo, "build", "--locked", "-p", pkgName)
                    .directory(nvRepoRoot)
                    .inheritIO()
                    .start()
                val exitCode = proc.waitFor()
                if (exitCode != 0) {
                    throw GradleException(
                        "Failed to regenerate NativeView spec bindings for `$pkgName` " +
                            "(`$cargo build --locked -p $pkgName` exited $exitCode).",
                    )
                }
                val afterBuild = nvVerifySpecStamp(crateDir, nvRepoRoot)
                if (afterBuild != null) {
                    // Cargo's build-script fingerprint may already be fresh if a generated file was
                    // deleted or left stale by a branch switch without touching `src/spec.rs`.
                    logger.lifecycle("[nv-spec-sync] forcing spec sync via xtask ($afterBuild)")
                    val xtaskProc = ProcessBuilder(cargo, "run", "--locked", "-p", "nativeview-xtask", "--", "codegen", "specs")
                        .directory(nvRepoRoot)
                        .inheritIO()
                        .start()
                    val xtaskRc = xtaskProc.waitFor()
                    if (xtaskRc != 0) {
                        throw GradleException(
                            "Failed to force-regenerate NativeView spec bindings for `$pkgName` (xtask exited $xtaskRc).",
                        )
                    }
                    val afterXtask = nvVerifySpecStamp(crateDir, nvRepoRoot)
                    if (afterXtask != null) {
                        throw GradleException(
                            "NativeView spec bindings for `$pkgName` remain drifted after regeneration: $afterXtask",
                        )
                    }
                }
            }
        }

        tasks.configureEach {
            if (name == "preBuild" ||
                name == "compileKotlin" ||
                name == "compileDebugKotlin" ||
                name == "compileReleaseKotlin" ||
                name == "compileJava"
            ) {
                dependsOn(syncTask)
            }
        }
    }
}
