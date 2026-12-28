//! Cached Jetpack Compose (`com.android.application`) Gradle project synthesis for
//! `nv build/run -t android --shell compose` (zero LOC added to `packages/backends/compose`).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidShell, ManifestAppInfo, NvManifest};

use super::resources::{sync_android_resources, write_if_changed};

/// Paths inside a synthesized cached Android Compose Gradle wrapper project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SynthesizedComposeProject {
    pub project_dir: PathBuf,
    pub settings_gradle: PathBuf,
    pub build_gradle: PathBuf,
    pub gradle_properties: PathBuf,
    pub local_properties: PathBuf,
    pub manifest_xml: PathBuf,
    pub main_activity_kt: PathBuf,
    pub jni_arm64_dir: PathBuf,
}

pub(crate) fn escape_kotlin_str(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$")
}

/// Escapes a filesystem path for a Java `.properties` value (`\`, `:`, `=`, and leading whitespace).
pub(crate) fn escape_properties_path(path: &Path) -> String {
    let raw = path.display().to_string();
    let mut out = String::with_capacity(raw.len() + 8);
    let mut leading_ws = true;
    for ch in raw.chars() {
        match ch {
            '\\' => {
                leading_ws = false;
                out.push_str("\\\\");
            }
            ':' => {
                leading_ws = false;
                out.push_str("\\:");
            }
            '=' => {
                leading_ws = false;
                out.push_str("\\=");
            }
            ' ' | '\t' if leading_ws => {
                out.push('\\');
                out.push(ch);
            }
            other => {
                leading_ws = false;
                out.push(other);
            }
        }
    }
    out
}

/// Returns the cached Gradle project directory (`<target_dir>/nv-apps/<lib_name>/android-compose/`).
pub(crate) fn compose_project_dir(target_dir: &Path, lib_name: &str) -> PathBuf {
    target_dir.join("nv-apps").join(lib_name).join("android-compose")
}

/// The standard Android pack, relative to the SDK root.
const STANDARD_ANDROID_PACK: &str = "packages/packs/standard-android";

/// The pack's composite builds `(SDK-relative dir, build name)`, read from its own
/// `settings.gradle.kts` (the single list of the leaves it bundles), then the pack itself. Gradle
/// does not include builds transitively, so an application including the pack lists them all.
pub(crate) fn standard_android_pack_builds(sdk_root: &Path) -> Result<Vec<(String, String)>, String> {
    let path = sdk_root.join(STANDARD_ANDROID_PACK).join("settings.gradle.kts");
    let text = fs::read_to_string(&path).map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
    let mut builds = parse_pack_include_builds(&text);
    if builds.is_empty() {
        return Err(format!("no `includeBuild(\"../../…\") {{ name = \"…\" }}` lines in '{}'", path.display()));
    }
    builds.push((STANDARD_ANDROID_PACK.to_owned(), "nativeview-standard-android".to_owned()));
    Ok(builds)
}

/// `includeBuild("../../<rel>") { name = "<name>" }` lines of a pack's settings, as
/// `("packages/<rel>", "<name>")`.
pub(crate) fn parse_pack_include_builds(settings: &str) -> Vec<(String, String)> {
    settings
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("includeBuild(\"../../")?;
            let (rel, rest) = rest.split_once('"')?;
            let name = rest.split_once("name = \"")?.1.split_once('"')?.0;
            Some((format!("packages/{rel}"), name.to_owned()))
        })
        .collect()
}

/// Renders `settings.gradle.kts` `includeBuild`ing `packages/packs/standard-android` plus its
/// composite builds ([`standard_android_pack_builds`]) and (when `"camera"` is in `host_modules`)
/// `packages/modules/camera/android`.
pub(crate) fn render_compose_settings_gradle(
    sdk_root: &Path,
    lib_name: &str,
    has_camera: bool,
) -> Result<String, String> {
    let project_name = escape_kotlin_str(&format!("{}-android", lib_name.replace('_', "-")));
    let included = standard_android_pack_builds(sdk_root)?;
    let mut out = format!(
        "pluginManagement {{\n\
         \x20   repositories {{\n\
         \x20       google()\n\
         \x20       mavenCentral()\n\
         \x20       gradlePluginPortal()\n\
         \x20   }}\n\
         }}\n\
         \n\
         dependencyResolutionManagement {{\n\
         \x20   repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)\n\
         \x20   repositories {{\n\
         \x20       google()\n\
         \x20       mavenCentral()\n\
         \x20   }}\n\
         }}\n\
         \n\
         rootProject.name = \"{project_name}\"\n\n",
    );
    for (rel, build_name) in &included {
        let dir = escape_kotlin_str(&sdk_root.join(rel).display().to_string());
        out.push_str(&format!("includeBuild(\"{dir}\") {{ name = \"{build_name}\" }}\n"));
    }
    if has_camera {
        let cam = escape_kotlin_str(
            &sdk_root.join("packages/modules/camera/android").display().to_string(),
        );
        out.push_str(&format!(
            "\nincludeBuild(\"{cam}\") {{\n\
             \x20   name = \"nativeview-module-camera-android\"\n\
             \x20   dependencySubstitution {{\n\
             \x20       substitute(module(\"io.github.nativeview:camera\")).using(project(\":\"))\n\
             \x20   }}\n\
             }}\n",
        ));
    }
    Ok(out)
}

/// Renders `build.gradle.kts` for the synthesized `com.android.application` project.
pub(crate) fn render_compose_build_gradle(
    android_id: &str,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    has_camera: bool,
) -> Result<String, String> {
    let app_id = escape_kotlin_str(android_id);
    let version_code = manifest
        .resolved_android_version_code(info)
        .map_err(|e| e.to_string())?;
    let version_name = escape_kotlin_str(&info.package_version);
    let min_sdk = manifest.android.min_sdk;
    let target_sdk = manifest.android.target_sdk;
    let compile_sdk = target_sdk.max(36);

    let abi_list = manifest
        .android
        .resolved_abis()
        .iter()
        .map(|a| format!("\"{}\"", escape_kotlin_str(a)))
        .collect::<Vec<_>>()
        .join(", ");

    let mut deps = String::from(
        "    implementation(\"io.github.nativeview:nativeview-standard-android\")\n\
         \x20   implementation(\"androidx.activity:activity-compose:1.10.0\")\n",
    );
    if has_camera {
        deps.push_str("    implementation(\"io.github.nativeview:camera\")\n");
    }

    Ok(format!(
        "plugins {{\n\
         \x20   id(\"com.android.application\") version \"8.8.2\"\n\
         \x20   id(\"org.jetbrains.kotlin.android\") version \"2.1.10\"\n\
         \x20   id(\"org.jetbrains.kotlin.plugin.compose\") version \"2.1.10\"\n\
         }}\n\
         \n\
         android {{\n\
         \x20   namespace = \"{app_id}\"\n\
         \x20   compileSdk = {compile_sdk}\n\
         \n\
         \x20   defaultConfig {{\n\
         \x20       applicationId = \"{app_id}\"\n\
         \x20       minSdk = {min_sdk}\n\
         \x20       targetSdk = {target_sdk}\n\
         \x20       versionCode = {version_code}\n\
         \x20       versionName = \"{version_name}\"\n\
         \x20       ndk {{\n\
         \x20           abiFilters += listOf({abi_list})\n\
         \x20       }}\n\
         \x20   }}\n\
         \n\
         \x20   signingConfigs {{\n\
         \x20       val ksPath = System.getenv(\"NV_GRADLE_KEYSTORE\")\n\
         \x20       if (!ksPath.isNullOrBlank()) {{\n\
         \x20           create(\"release\") {{\n\
         \x20               storeFile = file(ksPath)\n\
         \x20               storePassword = System.getenv(\"NV_GRADLE_STORE_PASS\") ?: \"\"\n\
         \x20               keyAlias = System.getenv(\"NV_GRADLE_KEY_ALIAS\") ?: \"\"\n\
         \x20               keyPassword = System.getenv(\"NV_GRADLE_KEY_PASS\") ?: storePassword\n\
         \x20           }}\n\
         \x20       }}\n\
         \x20   }}\n\
         \n\
         \x20   buildTypes {{\n\
         \x20       getByName(\"debug\") {{\n\
         \x20           if (System.getenv(\"NV_GRADLE_DISABLE_SIGNING\") == \"1\") {{\n\
         \x20               signingConfig = null\n\
         \x20           }}\n\
         \x20       }}\n\
         \x20       getByName(\"release\") {{\n\
         \x20           isMinifyEnabled = true\n\
         \x20           isShrinkResources = true\n\
         \x20           proguardFiles(getDefaultProguardFile(\"proguard-android-optimize.txt\"), \"proguard-rules.pro\")\n\
         \x20           ndk {{\n\
         \x20               debugSymbolLevel = \"FULL\"\n\
         \x20           }}\n\
         \x20           if (System.getenv(\"NV_GRADLE_DISABLE_SIGNING\") == \"1\") {{\n\
         \x20               signingConfig = null\n\
         \x20           }} else {{\n\
         \x20               signingConfigs.findByName(\"release\")?.let {{ signingConfig = it }}\n\
         \x20           }}\n\
         \x20       }}\n\
         \x20   }}\n\
         \n\
         \x20   compileOptions {{\n\
         \x20       sourceCompatibility = JavaVersion.VERSION_17\n\
         \x20       targetCompatibility = JavaVersion.VERSION_17\n\
         \x20   }}\n\
         \n\
         \x20   kotlinOptions {{\n\
         \x20       jvmTarget = \"17\"\n\
         \x20   }}\n\
         \n\
         \x20   buildFeatures {{\n\
         \x20       compose = true\n\
         \x20       buildConfig = false\n\
         \x20   }}\n\
         \n\
         \x20   packaging {{\n\
         \x20       jniLibs {{\n\
         \x20           useLegacyPackaging = true\n\
         \x20       }}\n\
         \x20   }}\n\
         }}\n\
         \n\
         dependencies {{\n\
         {deps}}}\n"
    ))
}

/// Renders `gradle.properties` for the synthesized Compose application.
pub(crate) fn render_compose_gradle_properties(compile_sdk: u32) -> String {
    format!(
        "android.useAndroidX=true\n\
         android.suppressUnsupportedCompileSdk={compile_sdk}\n\
         org.gradle.jvmargs=-Xmx2g\n"
    )
}

/// Renders `MainActivity.kt` extending `NvHostActivity()` (which loads bundled `libnv_app.so`
/// by default), forwarding `EXTRA_NV_SURFACE_KEY` / `EXTRA_NV_SURFACE_TITLE` into
/// `controller?.setProps`, and registering `AndroidCameraHost` via `CameraHostBridge.register(...)`
/// when `"camera"` is in `host_modules`.
pub(crate) fn render_compose_main_activity(android_id: &str, has_camera: bool) -> String {
    let camera_imports = if has_camera {
        "import androidx.activity.ComponentActivity\n\
         import io.github.nativeview.camera.ActivityCameraDelegate\n\
         import io.github.nativeview.camera.AndroidCameraHost\n\
         import io.github.nativeview.host.NativeRuntime\n\
         import io.github.nativeview.hybrid.CameraHostBridge\n"
    } else {
        ""
    };

    let camera_on_create = if has_camera {
        "        acquireCamera(this)\n"
    } else {
        ""
    };

    let camera_lifecycle = if has_camera {
        "\n    override fun onDestroy() {\n\
         \x20       // Tear down the NV surface first so HostOpsKeepAlive leases drop to 0.\n\
         \x20       super.onDestroy()\n\
         \x20       releaseCamera(this)\n\
         \x20   }\n\
         \n\
         \x20   companion object {\n\
         \x20       init {\n\
         \x20           runCatching { System.loadLibrary(\"nv_android_shell\") }\n\
         \x20       }\n\
         \n\
         \x20       private val cameraLock = Any()\n\
         \x20       private var sharedCameraHost: AndroidCameraHost? = null\n\
         \x20       private var sharedCameraReg: AutoCloseable? = null\n\
         \x20       private val cameraActivities = ArrayList<ComponentActivity>()\n\
         \x20       private val cameraDelegates = java.util.IdentityHashMap<ComponentActivity, ActivityCameraDelegate>()\n\
         \n\
         \x20       private fun acquireCamera(activity: ComponentActivity) {\n\
         \x20           val delegate = ActivityCameraDelegate(activity)\n\
         \x20           val host: AndroidCameraHost\n\
         \x20           val newlyCreated: Boolean\n\
         \x20           synchronized(cameraLock) {\n\
         \x20               val existing = sharedCameraHost\n\
         \x20               if (existing != null) {\n\
         \x20                   host = existing\n\
         \x20                   newlyCreated = false\n\
         \x20               } else {\n\
         \x20                   host = AndroidCameraHost(activity.applicationContext ?: activity, delegate)\n\
         \x20                   sharedCameraHost = host\n\
         \x20                   newlyCreated = true\n\
         \x20               }\n\
         \x20               cameraActivities.remove(activity)\n\
         \x20               cameraActivities.add(activity)\n\
         \x20               cameraDelegates[activity] = delegate\n\
         \x20               host.attachActivityDelegate(delegate)\n\
         \x20           }\n\
         \x20           if (newlyCreated) {\n\
         \x20               try {\n\
         \x20                   val regFn = NativeRuntime.registerHostOpsPtr()\n\
         \x20                   if (regFn != 0L) {\n\
         \x20                       val reg = CameraHostBridge.register(\n\
         \x20                           regFn,\n\
         \x20                           host,\n\
         \x20                           NativeRuntime.unregisterHostOpsPtr(),\n\
         \x20                           NativeRuntime.registerWireBridgePtr(),\n\
         \x20                       )\n\
         \x20                       synchronized(cameraLock) { sharedCameraReg = reg }\n\
         \x20                       val eventSink = NativeRuntime.directEventEmitPtr()\n\
         \x20                       if (eventSink != 0L) {\n\
         \x20                           host.attachEventSink(eventSink)\n\
         \x20                       }\n\
         \x20                   }\n\
         \x20               } catch (_: UnsatisfiedLinkError) {\n\
         \x20                   // Host unit tests without libnv_android_shell.so stay runnable.\n\
         \x20               } catch (t: Throwable) {\n\
         \x20                   releaseCamera(activity)\n\
         \x20                   throw t\n\
         \x20               }\n\
         \x20           }\n\
         \x20       }\n\
         \n\
         \x20       private fun releaseCamera(activity: ComponentActivity) {\n\
         \x20           var regToClose: AutoCloseable? = null\n\
         \x20           var hostToClose: AndroidCameraHost? = null\n\
         \x20           synchronized(cameraLock) {\n\
         \x20               cameraActivities.remove(activity)\n\
         \x20               cameraDelegates.remove(activity)\n\
         \x20               val current = sharedCameraHost ?: return\n\
         \x20               val fallback = cameraActivities.lastOrNull()\n\
         \x20               if (fallback != null) {\n\
         \x20                   current.attachActivityDelegate(cameraDelegates[fallback])\n\
         \x20               } else {\n\
         \x20                   sharedCameraHost = null\n\
         \x20                   regToClose = sharedCameraReg\n\
         \x20                   sharedCameraReg = null\n\
         \x20                   hostToClose = current\n\
         \x20               }\n\
         \x20           }\n\
         \x20           hostToClose?.detachEventSink()\n\
         \x20           regToClose?.close()\n\
         \x20           hostToClose?.close()\n\
         \x20       }\n\
         \x20   }\n"
    } else {
        ""
    };

    format!(
        "package {android_id}\n\
         \n\
         import android.content.Intent\n\
         import android.os.Bundle\n\
         {camera_imports}import io.github.nativeview.appscene.AndroidAppSceneHost\n\
         import io.github.nativeview.compose.NvHostActivity\n\
         \n\
         class MainActivity : NvHostActivity() {{\n\
         \x20   override fun onCreate(savedInstanceState: Bundle?) {{\n\
         {camera_on_create}\
         \x20       intent?.let {{ applySurfaceIntentMetadata(it) }}\n\
         \x20       super.onCreate(savedInstanceState)\n\
         \x20   }}\n\
         \n\
         \x20   override fun onNewIntent(intent: Intent) {{\n\
         \x20       super.onNewIntent(intent)\n\
         \x20       applySurfaceIntentMetadata(intent)\n\
         \x20   }}\n\
         \n\
         \x20   override fun initialSurfaceKey(source: Intent): String? =\n\
         \x20       source.getStringExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_KEY)?.trim()\n\
         \n\
         \x20   private fun applySurfaceIntentMetadata(source: Intent) {{\n\
         \x20       val surfaceTitle = source.getStringExtra(AndroidAppSceneHost.EXTRA_NV_SURFACE_TITLE)\n\
         \x20       if (!surfaceTitle.isNullOrBlank()) {{\n\
         \x20           title = surfaceTitle\n\
         \x20       }}\n\
         \x20   }}\n\
         {camera_lifecycle}}}\n"
    )
}

fn remove_stale_kotlin_files(kotlin_root: &Path, keep: &Path) -> Result<(), String> {
    if !kotlin_root.is_dir() {
        return Ok(());
    }
    let mut stack = vec![kotlin_root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().and_then(|e| e.to_str()) == Some("kt") && path != keep {
                fs::remove_file(&path)
                    .map_err(|e| format!("failed to remove stale '{}': {e}", path.display()))?;
            }
        }
    }
    Ok(())
}

/// Shared Gradle project writer used by both standard Compose apps and Android Companion so both
/// always stage `proguard-rules.pro`, `gradle.properties`, `local.properties`, resources, and
/// stale-free Kotlin sources identically.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_compose_gradle_inputs(
    project_dir: &Path,
    manifest_dir: &Path,
    android_sdk_root: &Path,
    manifest: &NvManifest,
    android_id: &str,
    settings_gradle_src: &str,
    build_gradle_src: &str,
    manifest_xml_src: &str,
    main_activity_src: &str,
) -> Result<SynthesizedComposeProject, String> {
    let compile_sdk = manifest.android.target_sdk.max(36);
    let settings_gradle = project_dir.join("settings.gradle.kts");
    let build_gradle = project_dir.join("build.gradle.kts");
    let gradle_properties = project_dir.join("gradle.properties");
    let local_properties = project_dir.join("local.properties");
    let manifest_xml = project_dir.join("src/main/AndroidManifest.xml");
    let kotlin_root = project_dir.join("src/main/kotlin");
    let mut pkg_dir = kotlin_root.clone();
    for seg in android_id.split('.') {
        pkg_dir.push(seg);
    }
    let main_activity_kt = pkg_dir.join("MainActivity.kt");
    let jni_arm64_dir = project_dir.join("src/main/jniLibs/arm64-v8a");

    write_if_changed(&settings_gradle, settings_gradle_src)?;
    write_if_changed(&build_gradle, build_gradle_src)?;
    write_if_changed(
        &project_dir.join("proguard-rules.pro"),
        crate::build::hygiene::r8_rules::render_compose_proguard_rules(),
    )?;
    write_if_changed(&gradle_properties, &render_compose_gradle_properties(compile_sdk))?;
    write_if_changed(
        &local_properties,
        &format!("sdk.dir={}\n", escape_properties_path(android_sdk_root)),
    )?;
    write_if_changed(&manifest_xml, manifest_xml_src)?;
    sync_android_resources(manifest_dir, &manifest.app, &project_dir.join("src/main/res"))?;
    remove_stale_kotlin_files(&kotlin_root, &main_activity_kt)?;
    write_if_changed(&main_activity_kt, main_activity_src)?;
    fs::create_dir_all(&jni_arm64_dir)
        .map_err(|e| format!("failed to create '{}': {e}", jni_arm64_dir.display()))?;

    Ok(SynthesizedComposeProject {
        project_dir: project_dir.to_path_buf(),
        settings_gradle,
        build_gradle,
        gradle_properties,
        local_properties,
        manifest_xml,
        main_activity_kt,
        jni_arm64_dir,
    })
}

/// Synthesizes or updates the cached Gradle Compose project on disk (preserving mtimes on unchanged files).
pub(crate) fn synthesize_compose_project(
    project_dir: &Path,
    manifest_dir: &Path,
    sdk_root: &Path,
    android_sdk_root: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    host_modules: &[String],
) -> Result<SynthesizedComposeProject, String> {
    let has_camera = host_modules.iter().any(|m| m == "camera");
    let android_id = manifest.resolved_android_id(info).map_err(|e| e.to_string())?;
    let settings_src = render_compose_settings_gradle(sdk_root, &info.lib_name, has_camera)?;
    let build_src = render_compose_build_gradle(&android_id, manifest, info, has_camera)?;
    let manifest_src = manifest
        .emit_android_manifest_xml_for(info, AndroidShell::Compose)
        .map_err(|e| e.to_string())?;
    let main_kt = render_compose_main_activity(&android_id, has_camera);
    write_compose_gradle_inputs(
        project_dir,
        manifest_dir,
        android_sdk_root,
        manifest,
        &android_id,
        &settings_src,
        &build_src,
        &manifest_src,
        &main_kt,
    )
}
