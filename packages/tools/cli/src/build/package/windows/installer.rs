//! Deterministic Windows `.exe` installer generation (NSIS `.nsi` → `makensis` and Inno Setup
//! `.iss` → `iscc`) supporting per-user (`%LocalAppData%\Programs\<App>`, zero UAC) and
//! per-machine (`%ProgramFiles%\<App>`) scopes, Start Menu + Desktop shortcuts, ARP `Uninstall`
//! registry keys, optional license page, and Authenticode signing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{WindowsArch, WindowsInstallerScope, WindowsInstallerTool};

use crate::build::package::{PackageArtifact, PackageFormat};
use crate::build::signing::windows::{sign_windows_artifacts, ResolvedWindowsSigning};
use crate::build::signing::{run_resolved_command, ResolvedCommand};

/// Concrete external installer compiler selected for `.exe` installer builds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolvedExeInstallerTool {
    Nsis,
    Inno,
}

impl ResolvedExeInstallerTool {
    pub(crate) const fn bin_name(self) -> &'static str {
        match self {
            Self::Nsis => "makensis",
            Self::Inno => "iscc",
        }
    }

    pub(crate) const fn script_extension(self) -> &'static str {
        match self {
            Self::Nsis => "nsi",
            Self::Inno => "iss",
        }
    }

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Nsis => "NSIS (makensis)",
            Self::Inno => "Inno Setup (iscc)",
        }
    }
}

/// Inputs for deterministic Windows `.exe` installer generation (NSIS or Inno Setup).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsExeInstallerSpec {
    pub app_name: String,
    pub app_id: String,
    pub publisher: String,
    pub version: String,
    pub exe_filename: String,
    pub arch: WindowsArch,
    pub stage_dir: PathBuf,
    pub output_exe: PathBuf,
    pub scope: WindowsInstallerScope,
    pub tool: ResolvedExeInstallerTool,
    pub license_path: Option<PathBuf>,
}

/// Output `.exe` installer path for Windows packaging.
pub(crate) fn windows_exe_installer_path(
    out_dir: &Path,
    stem: &str,
    version: &str,
    arch: WindowsArch,
    unsigned: bool,
) -> PathBuf {
    let suffix = if unsigned { "-unsigned" } else { "" };
    out_dir.join(format!("{stem}-v{version}-{}-setup{suffix}.exe", arch.as_str()))
}

/// Builds the `makensis` command compiling a generated `.nsi` script.
pub(crate) fn build_makensis_command(nsi_path: &Path) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("makensis");
    cmd.args([if cfg!(windows) { "/V2" } else { "-V2" }, &nsi_path.display().to_string()]);
    cmd
}

/// Builds the `iscc` command compiling a generated Inno Setup `.iss` script.
pub(crate) fn build_iscc_command(iss_path: &Path) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("iscc");
    cmd.args(["/Q", &iss_path.display().to_string()]);
    cmd
}

/// Resolves which Windows `.exe` installer compiler to run using a pluggable PATH probe.
pub(crate) fn select_exe_installer_tool(
    requested: WindowsInstallerTool,
    has_tool: impl Fn(&str) -> bool,
) -> Result<ResolvedExeInstallerTool, String> {
    match requested {
        WindowsInstallerTool::Nsis => {
            if has_tool("makensis") {
                Ok(ResolvedExeInstallerTool::Nsis)
            } else {
                Err("Windows NSIS installer requested (`installer_tool = \"nsis\"`) but `makensis` was not found on PATH".to_owned())
            }
        }
        WindowsInstallerTool::Inno => {
            if has_tool("iscc") {
                Ok(ResolvedExeInstallerTool::Inno)
            } else {
                Err("Windows Inno Setup installer requested (`installer_tool = \"inno\"`) but `iscc` was not found on PATH".to_owned())
            }
        }
        WindowsInstallerTool::Auto | WindowsInstallerTool::Stub => {
            if has_tool("makensis") {
                Ok(ResolvedExeInstallerTool::Nsis)
            } else if has_tool("iscc") {
                Ok(ResolvedExeInstallerTool::Inno)
            } else {
                Err("Windows .exe installer requires NSIS (`makensis`) or Inno Setup (`iscc`) on PATH".to_owned())
            }
        }
    }
}

/// Deterministic planned installer tool for `--dry-run` output (never probes host PATH).
pub(crate) fn planned_exe_installer_tool(
    requested: WindowsInstallerTool,
) -> ResolvedExeInstallerTool {
    match requested {
        WindowsInstallerTool::Inno => ResolvedExeInstallerTool::Inno,
        WindowsInstallerTool::Auto | WindowsInstallerTool::Nsis | WindowsInstallerTool::Stub => {
            ResolvedExeInstallerTool::Nsis
        }
    }
}

fn sanitize_install_dir_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') && !c.is_control())
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() { "NativeViewApp".to_owned() } else { trimmed.to_owned() }
}

fn validate_installer_app_id(raw: &str) -> Result<&str, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('\\')
        || trimmed.contains('/')
        || trimmed.contains("..")
        || trimmed.chars().any(char::is_control)
    {
        return Err(format!(
            "invalid Windows installer app_id '{raw}' (must be non-empty without path separators, '..', or control characters)"
        ));
    }
    Ok(trimmed)
}

fn escape_nsis_str(raw: &str) -> String {
    raw.replace('$', "$$")
        .replace('"', "$\\\"")
        .replace('\r', "$\\r")
        .replace('\n', "$\\n")
        .replace('\t', "$\\t")
}

fn escape_inno_str(raw: &str) -> String {
    raw.replace('"', "\"\"").replace(['\r', '\n'], " ")
}

fn escape_inno_braces(raw: &str) -> String {
    escape_inno_str(raw).replace('{', "{{")
}

fn escape_inno_cm_arg(raw: &str) -> String {
    escape_inno_braces(raw)
        .replace('%', "%%")
        .replace(',', "%,")
        .replace('}', "%}")
}

fn windows_backslash_path(path: &Path) -> String {
    path.display().to_string().replace('/', "\\")
}

/// Collects relative file paths and relative subdirectory paths (deepest-first) inside `stage_dir`
/// so NSIS uninstallation deletes only files owned by the installer and removes directories
/// non-recursively.
fn collect_staged_uninstall_manifest(stage_dir: &Path) -> (Vec<String>, Vec<String>) {
    if !stage_dir.is_dir() {
        return (Vec::new(), Vec::new());
    }
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    let mut stack = vec![stage_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        let mut children: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        children.sort();
        for path in children {
            let Ok(rel) = path.strip_prefix(stage_dir) else { continue };
            let rel_win = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("\\");
            if path.is_dir() {
                dirs.push(rel_win);
                stack.push(path);
            } else if path.is_file() {
                files.push(rel_win);
            }
        }
    }
    files.sort();
    // Remove deepest subdirectories first so parent `RMDir` calls see empty directories.
    dirs.sort_by(|a, b| {
        b.matches('\\')
            .count()
            .cmp(&a.matches('\\').count())
            .then_with(|| a.cmp(b))
    });
    (files, dirs)
}

/// Renders a deterministic NSIS (`.nsi`) installer script supporting per-user (zero-UAC
/// `%LocalAppData%\Programs\<App>`) and per-machine (`%ProgramFiles%\<App>`) scopes, Start Menu +
/// Desktop shortcuts, ARP `Uninstall` registry keys, optional license page, and safe tracked-file
/// uninstallation (never blind `RMDir /r "$INSTDIR"`).
pub(crate) fn render_nsis_script(spec: &WindowsExeInstallerSpec) -> Result<String, String> {
    let validated_id = validate_installer_app_id(&spec.app_id)?;
    let app_name = escape_nsis_str(&spec.app_name);
    let app_id = escape_nsis_str(validated_id);
    let publisher = escape_nsis_str(&spec.publisher);
    let version = escape_nsis_str(&spec.version);
    let exe_name = escape_nsis_str(&spec.exe_filename);
    let dir_name = escape_nsis_str(&sanitize_install_dir_name(&spec.app_name));
    let stage_win = escape_nsis_str(&windows_backslash_path(&spec.stage_dir));
    let out_win = escape_nsis_str(&windows_backslash_path(&spec.output_exe));

    let (install_dir, exec_level, reg_root, shell_ctx) = match spec.scope {
        WindowsInstallerScope::PerUser => {
            (format!("$LOCALAPPDATA\\Programs\\{dir_name}"), "user", "HKCU", "current")
        }
        WindowsInstallerScope::PerMachine => {
            let root = match spec.arch {
                WindowsArch::X86 => "$PROGRAMFILES",
                WindowsArch::X64 | WindowsArch::Arm64 => "$PROGRAMFILES64",
            };
            (format!("{root}\\{dir_name}"), "admin", "HKLM", "all")
        }
    };
    let uninstall_key = format!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{app_id}");
    let license_page = spec
        .license_path
        .as_deref()
        .map(|p| {
            format!(
                "!insertmacro MUI_PAGE_LICENSE \"{}\"\n",
                escape_nsis_str(&windows_backslash_path(p))
            )
        })
        .unwrap_or_default();

    let (mut tracked_files, tracked_dirs) = collect_staged_uninstall_manifest(&spec.stage_dir);
    if !tracked_files
        .iter()
        .any(|f| f.eq_ignore_ascii_case(&spec.exe_filename))
    {
        tracked_files.push(spec.exe_filename.clone());
        tracked_files.sort();
    }
    let mut uninstall_body = String::new();
    for rel in &tracked_files {
        uninstall_body.push_str(&format!(
            "  Delete \"$INSTDIR\\{}\"\n",
            escape_nsis_str(rel)
        ));
    }
    uninstall_body.push_str("  Delete \"$INSTDIR\\Uninstall.exe\"\n");
    for rel_dir in &tracked_dirs {
        uninstall_body.push_str(&format!(
            "  RMDir \"$INSTDIR\\{}\"\n",
            escape_nsis_str(rel_dir)
        ));
    }
    uninstall_body.push_str("  RMDir \"$INSTDIR\"\n");

    Ok(format!(
        "; Generated by Native View Engine (`nv package`)\n\
         Unicode true\n\
         SetCompressor /SOLID lzma\n\
         !include \"MUI2.nsh\"\n\
         \n\
         Name \"{app_name}\"\n\
         OutFile \"{out_win}\"\n\
         InstallDir \"{install_dir}\"\n\
         InstallDirRegKey {reg_root} \"{uninstall_key}\" \"InstallLocation\"\n\
         RequestExecutionLevel {exec_level}\n\
         \n\
         !define MUI_ABORTWARNING\n\
         {license_page}\
         !insertmacro MUI_PAGE_DIRECTORY\n\
         !insertmacro MUI_PAGE_INSTFILES\n\
         !insertmacro MUI_UNPAGE_CONFIRM\n\
         !insertmacro MUI_UNPAGE_INSTFILES\n\
         !insertmacro MUI_LANGUAGE \"English\"\n\
         \n\
         Section \"Install\"\n\
         \x20 SetShellVarContext {shell_ctx}\n\
         \x20 SetOutPath \"$INSTDIR\"\n\
         \x20 File /r \"{stage_win}\\*.*\"\n\
         \x20 WriteUninstaller \"$INSTDIR\\Uninstall.exe\"\n\
         \n\
         \x20 CreateDirectory \"$SMPROGRAMS\\{dir_name}\"\n\
         \x20 CreateShortcut \"$SMPROGRAMS\\{dir_name}\\{dir_name}.lnk\" \"$INSTDIR\\{exe_name}\"\n\
         \x20 CreateShortcut \"$SMPROGRAMS\\{dir_name}\\Uninstall {dir_name}.lnk\" \"$INSTDIR\\Uninstall.exe\"\n\
         \x20 CreateShortcut \"$DESKTOP\\{dir_name}.lnk\" \"$INSTDIR\\{exe_name}\"\n\
         \n\
         \x20 WriteRegStr {reg_root} \"{uninstall_key}\" \"DisplayName\" \"{app_name}\"\n\
         \x20 WriteRegStr {reg_root} \"{uninstall_key}\" \"DisplayVersion\" \"{version}\"\n\
         \x20 WriteRegStr {reg_root} \"{uninstall_key}\" \"Publisher\" \"{publisher}\"\n\
         \x20 WriteRegStr {reg_root} \"{uninstall_key}\" \"InstallLocation\" \"$INSTDIR\"\n\
         \x20 WriteRegStr {reg_root} \"{uninstall_key}\" \"DisplayIcon\" \"$INSTDIR\\{exe_name},0\"\n\
         \x20 WriteRegStr {reg_root} \"{uninstall_key}\" \"UninstallString\" \"$\\\"$INSTDIR\\Uninstall.exe$\\\"\"\n\
         \x20 WriteRegDWORD {reg_root} \"{uninstall_key}\" \"NoModify\" 1\n\
         \x20 WriteRegDWORD {reg_root} \"{uninstall_key}\" \"NoRepair\" 1\n\
         SectionEnd\n\
         \n\
         Section \"Uninstall\"\n\
         \x20 SetShellVarContext {shell_ctx}\n\
         \x20 Delete \"$DESKTOP\\{dir_name}.lnk\"\n\
         \x20 Delete \"$SMPROGRAMS\\{dir_name}\\{dir_name}.lnk\"\n\
         \x20 Delete \"$SMPROGRAMS\\{dir_name}\\Uninstall {dir_name}.lnk\"\n\
         \x20 RMDir \"$SMPROGRAMS\\{dir_name}\"\n\
         {uninstall_body}\
         \x20 DeleteRegKey {reg_root} \"{uninstall_key}\"\n\
         SectionEnd\n"
    ))
}

/// Renders a deterministic Inno Setup (`.iss`) script supporting per-user (zero-UAC
/// `{localappdata}\Programs\<App>`) and per-machine (`{autopf}\<App>`) scopes, Start Menu +
/// Desktop shortcuts, ARP uninstall registration, and optional license page.
pub(crate) fn render_inno_script(spec: &WindowsExeInstallerSpec) -> Result<String, String> {
    let validated_id = validate_installer_app_id(&spec.app_id)?;
    let app_name = escape_inno_braces(&spec.app_name);
    let app_name_cm = escape_inno_cm_arg(&spec.app_name);
    let app_id = escape_inno_braces(validated_id);
    let publisher = escape_inno_braces(&spec.publisher);
    let version = escape_inno_braces(&spec.version);
    let exe_name = escape_inno_braces(&spec.exe_filename);
    let dir_name = escape_inno_braces(&sanitize_install_dir_name(&spec.app_name));
    let stage_win = escape_inno_str(&windows_backslash_path(&spec.stage_dir));
    let out_dir = escape_inno_str(
        &spec
            .output_exe
            .parent()
            .map(windows_backslash_path)
            .unwrap_or_else(|| ".".to_owned()),
    );
    let out_base = escape_inno_str(
        spec.output_exe
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("setup"),
    );

    let (default_dir, privileges) = match spec.scope {
        WindowsInstallerScope::PerUser => {
            (format!("{{localappdata}}\\Programs\\{dir_name}"), "lowest")
        }
        WindowsInstallerScope::PerMachine => (format!("{{autopf}}\\{dir_name}"), "admin"),
    };
    let (arch_allowed, arch_64_mode) = match spec.arch {
        WindowsArch::X64 => ("x64compatible", Some("x64compatible")),
        WindowsArch::Arm64 => ("arm64", Some("arm64")),
        WindowsArch::X86 => ("x86compatible", None),
    };
    let arch_64_line = arch_64_mode
        .map(|m| format!("ArchitecturesInstallIn64BitMode={m}\n"))
        .unwrap_or_default();
    let license_line = spec
        .license_path
        .as_deref()
        .map(|p| format!("LicenseFile={}\n", escape_inno_str(&windows_backslash_path(p))))
        .unwrap_or_default();

    Ok(format!(
        "; Generated by Native View Engine (`nv package`)\n\
         [Setup]\n\
         AppId={{{{{app_id}}}\n\
         AppName={app_name}\n\
         AppVersion={version}\n\
         AppPublisher={publisher}\n\
         DefaultDirName={default_dir}\n\
         DefaultGroupName={dir_name}\n\
         PrivilegesRequired={privileges}\n\
         ArchitecturesAllowed={arch_allowed}\n\
         {arch_64_line}\
         OutputDir={out_dir}\n\
         OutputBaseFilename={out_base}\n\
         UninstallDisplayIcon={{app}}\\{exe_name}\n\
         Compression=lzma2/ultra64\n\
         SolidCompression=yes\n\
         WizardStyle=modern\n\
         {license_line}\
         \n\
         [Tasks]\n\
         Name: \"desktopicon\"; Description: \"{{cm:CreateDesktopIcon}}\"; GroupDescription: \"{{cm:AdditionalIcons}}\"\n\
         \n\
         [Files]\n\
         Source: \"{stage_win}\\*\"; DestDir: \"{{app}}\"; Flags: ignoreversion recursesubdirs createallsubdirs\n\
         \n\
         [Icons]\n\
         Name: \"{{group}}\\{dir_name}\"; Filename: \"{{app}}\\{exe_name}\"\n\
         Name: \"{{group}}\\Uninstall {dir_name}\"; Filename: \"{{uninstallexe}}\"\n\
         Name: \"{{autodesktop}}\\{dir_name}\"; Filename: \"{{app}}\\{exe_name}\"; Tasks: desktopicon\n\
         \n\
         [Run]\n\
         Filename: \"{{app}}\\{exe_name}\"; Description: \"{{cm:LaunchProgram,{app_name_cm}}}\"; Flags: nowait postinstall skipifsilent\n"
    ))
}

/// Writes the deterministic NSIS (`.nsi`) or Inno Setup (`.iss`) script, executes `makensis` /
/// `iscc`, Authenticode-signs the resulting `.exe` when configured, and returns its
/// [`PackageArtifact`].
pub(crate) fn package_windows_exe_installer(
    spec: &WindowsExeInstallerSpec,
    script_dir: &Path,
    signing: &ResolvedWindowsSigning,
) -> Result<(PackageArtifact, PathBuf), String> {
    fs::create_dir_all(script_dir)
        .map_err(|e| format!("failed to create '{}': {e}", script_dir.display()))?;
    if let Some(parent) = spec.output_exe.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    let script_path = script_dir.join(format!("installer.{}", spec.tool.script_extension()));
    let content = match spec.tool {
        ResolvedExeInstallerTool::Nsis => render_nsis_script(spec)?,
        ResolvedExeInstallerTool::Inno => render_inno_script(spec)?,
    };
    fs::write(&script_path, content)
        .map_err(|e| format!("failed to write '{}': {e}", script_path.display()))?;

    let cmd = match spec.tool {
        ResolvedExeInstallerTool::Nsis => build_makensis_command(&script_path),
        ResolvedExeInstallerTool::Inno => build_iscc_command(&script_path),
    };
    run_resolved_command(&cmd, &BTreeMap::new())?;
    if !spec.output_exe.is_file() {
        return Err(format!(
            "{} succeeded but expected installer '{}' was not produced",
            spec.tool.label(),
            spec.output_exe.display()
        ));
    }

    let signed = !matches!(signing, ResolvedWindowsSigning::Disabled);
    if signed {
        sign_windows_artifacts(signing, std::slice::from_ref(&spec.output_exe), script_dir)?;
    }

    let artifact = PackageArtifact::from_file(
        PackageFormat::ExeInstaller,
        "windows",
        spec.arch.as_str(),
        &spec.output_exe,
        signed,
        None,
        Some("application/vnd.microsoft.portable-executable"),
    )?;
    Ok((artifact, script_path))
}
