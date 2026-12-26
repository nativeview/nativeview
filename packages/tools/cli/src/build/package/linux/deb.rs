//! Pure-Rust cross-platform Debian `.deb` binary package writer (`ar` archive containing
//! `debian-binary`, deterministic `control.tar.gz` with RFC-822 `control` + `md5sums`, and
//! `data.tar.zst`) — zero `dpkg-deb` dependency on macOS, Linux, and Windows.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use flate2::{Compression, GzBuilder};
use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use tar::{Builder as TarBuilder, EntryType, Header as TarHeader};

use super::{
    maybe_sign_linux_artifact, render_linux_bin_wrapper, sanitize_single_line,
    validate_linux_filename_segment, LinuxPackageSpec,
};
use crate::build::artwork::linux_icon_png;
use crate::build::assets_stage::{stage_assets, AssetStageSpec};
use crate::build::package::archive::{ArchiveEntry, ArchiveEntryKind, DEFAULT_ZSTD_LEVEL};
use crate::build::package::delta::{write_unix_ar, ArEntry};
use crate::build::package::updater_config::{
    render_updater_config_json_if_needed, UPDATER_CONFIG_FILENAME,
};
use crate::build::package::{resolved_artifact_stem, PackageArtifact, PackageFormat};

/// Output `.deb` path for Linux packaging.
pub(crate) fn linux_deb_path(
    out_dir: &Path,
    stem: &str,
    version: &str,
    deb_arch: &str,
) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-{deb_arch}.deb"))
}

/// Maps a Rust `ARCH` string to its Debian `Architecture:` identifier.
pub(crate) fn debian_arch_from_rust(arch: &str) -> Result<&'static str, String> {
    match arch {
        "x86_64" | "amd64" => Ok("amd64"),
        "aarch64" | "arm64" => Ok("arm64"),
        "arm" | "armhf" => Ok("armhf"),
        "x86" | "i386" | "i686" => Ok("i386"),
        "riscv64" => Ok("riscv64"),
        other => Err(format!("unsupported Debian architecture '{other}'")),
    }
}

/// Pure-Rust RFC 1321 MD5 digest formatted as 32 lowercase hex characters (used exclusively for
/// Debian `control.tar.gz`'s `md5sums` file; never for security).
pub(crate) fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20,
        5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76a_a478, 0xe8c7_b756, 0x2420_70db, 0xc1bd_ceee, 0xf57c_0faf, 0x4787_c62a, 0xa830_4613,
        0xfd46_9501, 0x6980_98d8, 0x8b44_f7af, 0xffff_5bb1, 0x895c_d7be, 0x6b90_1122, 0xfd98_7193,
        0xa679_438e, 0x49b4_0821, 0xf61e_2562, 0xc040_b340, 0x265e_5a51, 0xe9b6_c7aa, 0xd62f_105d,
        0x0244_1453, 0xd8a1_e681, 0xe7d3_fbc8, 0x21e1_cde6, 0xc337_07d6, 0xf4d5_0d87, 0x455a_14ed,
        0xa9e3_e905, 0xfcef_a3f8, 0x676f_02d9, 0x8d2a_4c8a, 0xfffa_3942, 0x8771_f681, 0x6d9d_6122,
        0xfde5_380c, 0xa4be_ea44, 0x4bde_cfa9, 0xf6bb_4b60, 0xbebf_bc70, 0x289b_7ec6, 0xeaa1_27fa,
        0xd4ef_3085, 0x0488_1d05, 0xd9d4_d039, 0xe6db_99e5, 0x1fa2_7cf8, 0xc4ac_5665, 0xf429_2244,
        0x432a_ff97, 0xab94_23a7, 0xfc93_a039, 0x655b_59c3, 0x8f0c_cc92, 0xffef_f47d, 0x8584_5dd1,
        0x6fa8_7e4f, 0xfe2c_e6e0, 0xa301_4314, 0x4e08_11a1, 0xf753_7e82, 0xbd3a_f235, 0x2ad7_d2bb,
        0xeb86_d391,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x6745_2301;
    let mut b0: u32 = 0xefcd_ab89;
    let mut c0: u32 = 0x98ba_dcfe;
    let mut d0: u32 = 0x1032_5476;

    for chunk in padded.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (i, slot) in m.iter_mut().enumerate() {
            let off = i * 4;
            *slot = u32::from_le_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let tmp = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(tmp.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut digest = [0u8; 16];
    digest[0..4].copy_from_slice(&a0.to_le_bytes());
    digest[4..8].copy_from_slice(&b0.to_le_bytes());
    digest[8..12].copy_from_slice(&c0.to_le_bytes());
    digest[12..16].copy_from_slice(&d0.to_le_bytes());
    nativeview_hash::hex_lower(&digest)
}

/// Sanitizes an arbitrary package/executable name into a valid Debian package name
/// (`[a-z0-9][a-z0-9+.-]+`, length >= 2).
pub(crate) fn debian_package_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_lowercase()
            || lower.is_ascii_digit()
            || matches!(lower, '+' | '.' | '-')
        {
            out.push(lower);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    let mut name = if trimmed.is_empty() { "nativeview-app".to_owned() } else { trimmed.to_owned() };
    if name.len() < 2 {
        name.push('0');
    }
    name
}

/// Converts a SemVer version string into a Debian-policy-compliant version (`-` prereleases
/// normalized to `~` so prereleases sort before their final release).
pub(crate) fn debian_version(semver: &str) -> String {
    let clean = sanitize_single_line(semver);
    let normalized = clean.replace('-', "~");
    if normalized.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        normalized
    } else {
        format!("0.{normalized}")
    }
}

fn write_tar_entries_to_writer<W: Write>(
    entries: &[ArchiveEntry],
    writer: W,
    dot_slash_prefix: bool,
) -> Result<W, String> {
    let mut sorted: Vec<&ArchiveEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.path.cmp(&b.path));

    let mut tar_builder = TarBuilder::new(writer);
    for entry in sorted {
        let mut hdr = TarHeader::new_gnu();
        hdr.set_mtime(0);
        hdr.set_uid(0);
        hdr.set_gid(0);
        let _ = hdr.set_username("root");
        let _ = hdr.set_groupname("root");
        let _ = hdr.set_device_major(0);
        let _ = hdr.set_device_minor(0);
        hdr.set_mode(entry.mode & 0o777);

        let tar_path = if dot_slash_prefix {
            format!("./{}", entry.path)
        } else {
            entry.path.clone()
        };
        match &entry.kind {
            ArchiveEntryKind::Directory => {
                hdr.set_entry_type(EntryType::Directory);
                hdr.set_size(0);
                tar_builder
                    .append_data(&mut hdr, format!("{tar_path}/"), std::io::empty())
                    .map_err(|e| format!("failed appending tar dir '{tar_path}': {e}"))?;
            }
            ArchiveEntryKind::File(bytes) => {
                hdr.set_entry_type(EntryType::Regular);
                hdr.set_size(bytes.len() as u64);
                tar_builder
                    .append_data(&mut hdr, &tar_path, bytes.as_slice())
                    .map_err(|e| format!("failed appending tar file '{tar_path}': {e}"))?;
            }
            ArchiveEntryKind::Symlink(target) => {
                hdr.set_entry_type(EntryType::Symlink);
                hdr.set_size(0);
                tar_builder
                    .append_link(&mut hdr, &tar_path, target)
                    .map_err(|e| format!("failed appending tar symlink '{tar_path}': {e}"))?;
            }
        }
    }
    tar_builder
        .into_inner()
        .map_err(|e| format!("failed finalizing tar archive: {e}"))
}

fn collect_parent_dirs(entries: &[ArchiveEntry]) -> Vec<ArchiveEntry> {
    let mut dirs = BTreeSet::new();
    for entry in entries {
        let mut cur = Path::new(&entry.path).parent();
        while let Some(p) = cur {
            let s = p.to_string_lossy();
            if !s.is_empty() {
                dirs.insert(s.into_owned());
            }
            cur = p.parent();
        }
    }
    dirs.into_iter()
        .map(|path| ArchiveEntry { path, mode: 0o755, kind: ArchiveEntryKind::Directory })
        .collect()
}

fn collect_dir_files_as_entries(
    src_dir: &Path,
    dest_prefix: &str,
    out: &mut Vec<ArchiveEntry>,
) -> Result<(), String> {
    if !src_dir.is_dir() {
        return Ok(());
    }
    let mut stack = vec![src_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let mut children: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
            .flatten()
            .map(|e| e.path())
            .collect();
        children.sort();
        for path in children {
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                let rel = path
                    .strip_prefix(src_dir)
                    .map_err(|e| format!("failed relative path for '{}': {e}", path.display()))?;
                let rel_str = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                let bytes = fs::read(&path)
                    .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
                out.push(ArchiveEntry {
                    path: format!("{dest_prefix}/{rel_str}"),
                    mode: 0o644,
                    kind: ArchiveEntryKind::File(bytes),
                });
            }
        }
    }
    Ok(())
}

/// Renders the RFC-822 Debian `control` file honoring `[package.linux]` metadata.
pub(crate) fn render_debian_control(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    deb_arch: &str,
    installed_size_kib: u64,
) -> String {
    let pkg = debian_package_name(&resolved_artifact_stem(manifest, info));
    let version = debian_version(&info.package_version);
    let section = manifest
        .package
        .linux
        .section
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "utils".to_owned());
    let app_name = sanitize_single_line(&manifest.resolved_name(info));
    let maintainer = manifest
        .package
        .linux
        .maintainer
        .as_deref()
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{app_name} Maintainers <maintainers@example.invalid>"));
    let summary = manifest
        .package
        .linux
        .summary
        .as_deref()
        .or(manifest.linux.comment.as_deref())
        .map(sanitize_single_line)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| app_name.clone());

    let mut out = format!(
        "Package: {pkg}\n\
         Version: {version}\n\
         Section: {section}\n\
         Priority: optional\n\
         Architecture: {deb_arch}\n\
         Installed-Size: {}\n\
         Maintainer: {maintainer}\n",
        installed_size_kib.max(1)
    );
    if !manifest.package.linux.depends_deb.is_empty() {
        let deps: Vec<String> = manifest
            .package
            .linux
            .depends_deb
            .iter()
            .map(|d| sanitize_single_line(d))
            .collect();
        out.push_str(&format!("Depends: {}\n", deps.join(", ")));
    }
    if let Some(homepage) = manifest.package.linux.homepage.as_deref() {
        out.push_str(&format!("Homepage: {}\n", sanitize_single_line(homepage)));
    }
    out.push_str(&format!("Description: {summary}\n"));
    out
}

/// Pure-Rust cross-platform `.deb` writer (works on macOS, Linux, and Windows with zero
/// `dpkg-deb` dependency). Emits a deterministic Unix `ar` archive containing `debian-binary`
/// (`"2.0\n"`), `control.tar.gz` (`./control` + `./md5sums`), and `data.tar.zst`.
pub(crate) fn package_linux_deb(
    spec: &LinuxPackageSpec<'_>,
) -> Result<(PackageArtifact, Option<PathBuf>), String> {
    let deb_arch = debian_arch_from_rust(spec.arch)?;
    let stem = resolved_artifact_stem(spec.manifest, spec.info);
    let deb_pkg = debian_package_name(&stem);
    let executable = spec.manifest.resolved_executable(spec.info);
    let app_id = spec.manifest.resolved_id(spec.info);

    validate_linux_filename_segment("executable", &executable)?;
    validate_linux_filename_segment("app_id", &app_id)?;

    let bin_bytes = fs::read(spec.shell_binary)
        .map_err(|e| format!("failed to read '{}': {e}", spec.shell_binary.display()))?;
    let desktop_bytes = spec
        .manifest
        .emit_linux_desktop_entry(spec.info, &executable, &app_id)
        .into_bytes();
    let icon_bytes = linux_icon_png(spec.manifest_dir, &spec.manifest.app)?;

    let mut files = vec![
        ArchiveEntry {
            path: format!("usr/share/applications/{app_id}.desktop"),
            mode: 0o644,
            kind: ArchiveEntryKind::File(desktop_bytes),
        },
        ArchiveEntry {
            path: format!("usr/share/icons/hicolor/256x256/apps/{app_id}.png"),
            mode: 0o644,
            kind: ArchiveEntryKind::File(icon_bytes),
        },
    ];

    let updater_cfg_bytes = render_updater_config_json_if_needed(
        spec.manifest,
        spec.info,
        Some("linux"),
        Some(spec.arch),
    )?;
    if spec.app_dylib.is_some() || updater_cfg_bytes.is_some() {
        let wrapper = render_linux_bin_wrapper(&deb_pkg, &executable)?;
        files.push(ArchiveEntry {
            path: format!("usr/bin/{executable}"),
            mode: 0o755,
            kind: ArchiveEntryKind::File(wrapper.into_bytes()),
        });
        files.push(ArchiveEntry {
            path: format!("usr/lib/{deb_pkg}/{executable}"),
            mode: 0o755,
            kind: ArchiveEntryKind::File(bin_bytes),
        });
    } else {
        files.push(ArchiveEntry {
            path: format!("usr/bin/{executable}"),
            mode: 0o755,
            kind: ArchiveEntryKind::File(bin_bytes),
        });
    }
    if let Some(cfg_bytes) = updater_cfg_bytes {
        files.push(ArchiveEntry {
            path: format!("usr/lib/{deb_pkg}/{UPDATER_CONFIG_FILENAME}"),
            mode: 0o644,
            kind: ArchiveEntryKind::File(cfg_bytes),
        });
    }

    if let Some(dylib) = spec.app_dylib
        && let Some(name) = dylib.file_name().and_then(|n| n.to_str())
    {
        validate_linux_filename_segment("library", name)?;
        let bytes = fs::read(dylib)
            .map_err(|e| format!("failed to read '{}': {e}", dylib.display()))?;
        files.push(ArchiveEntry {
            path: format!("usr/lib/{deb_pkg}/{name}"),
            mode: 0o644,
            kind: ArchiveEntryKind::File(bytes),
        });
    }
    for extra in spec.extra_files {
        if let Some(name) = extra.file_name().and_then(|n| n.to_str()) {
            validate_linux_filename_segment("extra file", name)?;
            let bytes = fs::read(extra)
                .map_err(|e| format!("failed to read '{}': {e}", extra.display()))?;
            files.push(ArchiveEntry {
                path: format!("usr/lib/{deb_pkg}/{name}"),
                mode: 0o644,
                kind: ArchiveEntryKind::File(bytes),
            });
        }
    }
    if spec.include_assets {
        let tmp_assets = spec.out_dir.join(".deb-assets-stage");
        if tmp_assets.exists() {
            let _ = fs::remove_dir_all(&tmp_assets);
        }
        stage_assets(&AssetStageSpec {
            manifest_dir: spec.manifest_dir,
            bundle_root: &tmp_assets,
            cdn_out_dir: spec.out_dir,
            assets: &spec.manifest.assets,
            bundle_is_assets_dir: false,
        })?;
        collect_dir_files_as_entries(&tmp_assets, &format!("usr/lib/{deb_pkg}"), &mut files)?;
        let _ = fs::remove_dir_all(&tmp_assets);
    }

    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut total_bytes: u64 = 0;
    let mut md5sums = String::new();
    for entry in &files {
        if let ArchiveEntryKind::File(bytes) = &entry.kind {
            total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            md5sums.push_str(&format!("{}  {}\n", md5_hex(bytes), entry.path));
        }
    }

    let mut data_entries = collect_parent_dirs(&files);
    data_entries.extend(files);

    let zstd_enc = zstd::stream::write::Encoder::new(Vec::new(), DEFAULT_ZSTD_LEVEL)
        .map_err(|e| format!("failed to initialize zstd encoder for data.tar.zst: {e}"))?;
    let zstd_enc = write_tar_entries_to_writer(&data_entries, zstd_enc, true)?;
    let data_tar_zst = zstd_enc
        .finish()
        .map_err(|e| format!("failed to finalize data.tar.zst: {e}"))?;

    let control_text =
        render_debian_control(spec.manifest, spec.info, deb_arch, total_bytes.div_ceil(1024));
    let control_entries = vec![
        ArchiveEntry {
            path: "control".to_owned(),
            mode: 0o644,
            kind: ArchiveEntryKind::File(control_text.into_bytes()),
        },
        ArchiveEntry {
            path: "md5sums".to_owned(),
            mode: 0o644,
            kind: ArchiveEntryKind::File(md5sums.into_bytes()),
        },
    ];
    let gz_enc = GzBuilder::new()
        .mtime(0)
        .operating_system(3)
        .write(Vec::new(), Compression::default());
    let gz_enc = write_tar_entries_to_writer(&control_entries, gz_enc, true)?;
    let control_tar_gz = gz_enc
        .finish()
        .map_err(|e| format!("failed to finalize control.tar.gz: {e}"))?;

    let deb_path = linux_deb_path(spec.out_dir, &stem, &spec.info.package_version, deb_arch);
    write_unix_ar(
        &[
            ArEntry { name: "debian-binary", mode: 0o100_644, data: b"2.0\n" },
            ArEntry { name: "control.tar.gz", mode: 0o100_644, data: &control_tar_gz },
            ArEntry { name: "data.tar.zst", mode: 0o100_644, data: &data_tar_zst },
        ],
        &deb_path,
    )?;

    let (signed, sig_path) = maybe_sign_linux_artifact(spec.signing, &deb_path)?;
    let artifact = PackageArtifact::from_file(
        PackageFormat::Deb,
        "linux",
        deb_arch,
        &deb_path,
        signed,
        sig_path.clone(),
        Some("application/vnd.debian.binary-package"),
    )?;
    Ok((artifact, sig_path))
}
