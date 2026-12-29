//! Android 16 KB page-size ELF `PT_LOAD` segment alignment verification (`>= 16384` bytes,
//! `-Wl,-z,max-page-size=16384`) for `nv build -t android*` and `nv package -t android`.
//!
//! Google Play requires all 64-bit (`arm64-v8a`, `x86_64`) native shared libraries in Android 15+
//! apps to align every `PT_LOAD` segment to at least 16,384 bytes (`0x4000`) with congruent
//! `p_offset` and `p_vaddr` modulo `16384`.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::build::package::zip::{read_zip_matching_heads, ZipCompression};

/// Minimum required `PT_LOAD` segment alignment in bytes for Android 16 KB page-size devices.
pub(crate) const ANDROID_16KB_PAGE_SIZE: u64 = 16_384;

/// Rustc linker argument enforcing 16 KB ELF `PT_LOAD` alignment on Android shared libraries.
pub(crate) const ANDROID_16KB_LINK_ARG: &str = "link-arg=-Wl,-z,max-page-size=16384";

/// Linkers put the program headers right after the ELF header, so they are in the first bytes of a
/// library. A debug library can be larger than what should be in memory at once.
const ELF_HEAD_BYTES: usize = 64 * 1024;

const ELF_MAGIC: [u8; 4] = [0x7F, b'E', b'L', b'F'];
const ELFCLASS32: u8 = 1;
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const ELFDATA2MSB: u8 = 2;
const PT_LOAD: u32 = 1;

/// Returns `true` for 64-bit Android ABIs subject to Google Play's 16 KB page-size mandate.
pub(crate) fn abi_requires_16kb_alignment(abi: &str) -> bool {
    matches!(abi, "arm64-v8a" | "x86_64")
}

/// Returns `true` for 64-bit Android Rust target triples subject to 16 KB page-size alignment.
pub(crate) fn triple_requires_16kb_alignment(triple: &str) -> bool {
    matches!(triple, "aarch64-linux-android" | "x86_64-linux-android")
}

/// Appends `-C link-arg=-Wl,-z,max-page-size=16384` to `args` when `triple` targets a 64-bit
/// Android ABI and the flag is not already present.
pub(crate) fn push_android_16kb_rustc_args(args: &mut Vec<String>, triple: &str) {
    if !triple_requires_16kb_alignment(triple) {
        return;
    }
    if !args.iter().any(|a| a.contains("max-page-size=16384")) {
        args.push("-C".to_owned());
        args.push(ANDROID_16KB_LINK_ARG.to_owned());
    }
}

/// Single parsed `PT_LOAD` program header segment from an ELF binary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ElfLoadSegment {
    pub index: usize,
    pub p_offset: u64,
    pub p_vaddr: u64,
    pub p_align: u64,
}

/// Detailed failure for one non-compliant `PT_LOAD` segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ElfAlignmentViolation {
    pub path: String,
    pub segment: ElfLoadSegment,
    pub reason: String,
}

#[derive(Clone, Copy)]
enum Endian {
    Little,
    Big,
}

fn read_u16(bytes: &[u8], off: usize, endian: Endian) -> Option<u16> {
    let b = bytes.get(off..off + 2)?;
    let arr = [b[0], b[1]];
    Some(match endian {
        Endian::Little => u16::from_le_bytes(arr),
        Endian::Big => u16::from_be_bytes(arr),
    })
}

fn read_u32(bytes: &[u8], off: usize, endian: Endian) -> Option<u32> {
    let b = bytes.get(off..off + 4)?;
    let arr = [b[0], b[1], b[2], b[3]];
    Some(match endian {
        Endian::Little => u32::from_le_bytes(arr),
        Endian::Big => u32::from_be_bytes(arr),
    })
}

fn read_u64(bytes: &[u8], off: usize, endian: Endian) -> Option<u64> {
    let b = bytes.get(off..off + 8)?;
    let arr = [b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]];
    Some(match endian {
        Endian::Little => u64::from_le_bytes(arr),
        Endian::Big => u64::from_be_bytes(arr),
    })
}

/// Parses all `PT_LOAD` program headers from the start of an ELF32 or ELF64 binary.
pub(crate) fn parse_elf_load_segments(bytes: &[u8], label: &str) -> Result<Vec<ElfLoadSegment>, String> {
    if bytes.len() < 16 || bytes[0..4] != ELF_MAGIC {
        return Err(format!("'{label}' is not a valid ELF binary (missing \\x7fELF header)"));
    }
    let class = bytes[4];
    let endian = match bytes[5] {
        ELFDATA2LSB => Endian::Little,
        ELFDATA2MSB => Endian::Big,
        other => return Err(format!("'{label}': unsupported ELF data encoding ({other})")),
    };

    let (phoff, phentsize, phnum) = match class {
        ELFCLASS64 => {
            if bytes.len() < 64 {
                return Err(format!("'{label}': truncated ELF64 header ({} bytes)", bytes.len()));
            }
            let phoff = read_u64(bytes, 32, endian).ok_or_else(|| format!("'{label}': bad e_phoff"))?;
            let phentsize =
                read_u16(bytes, 54, endian).ok_or_else(|| format!("'{label}': bad e_phentsize"))?;
            let phnum = read_u16(bytes, 56, endian).ok_or_else(|| format!("'{label}': bad e_phnum"))?;
            if usize::from(phentsize) < 56 {
                return Err(format!("'{label}': invalid ELF64 e_phentsize ({phentsize} < 56)"));
            }
            let phoff = usize::try_from(phoff)
                .map_err(|_| format!("'{label}': ELF64 e_phoff ({phoff}) exceeds addressable range"))?;
            (phoff, usize::from(phentsize), usize::from(phnum))
        }
        ELFCLASS32 => {
            if bytes.len() < 52 {
                return Err(format!("'{label}': truncated ELF32 header ({} bytes)", bytes.len()));
            }
            let phoff = read_u32(bytes, 28, endian).ok_or_else(|| format!("'{label}': bad e_phoff"))?;
            let phentsize =
                read_u16(bytes, 42, endian).ok_or_else(|| format!("'{label}': bad e_phentsize"))?;
            let phnum = read_u16(bytes, 44, endian).ok_or_else(|| format!("'{label}': bad e_phnum"))?;
            if usize::from(phentsize) < 32 {
                return Err(format!("'{label}': invalid ELF32 e_phentsize ({phentsize} < 32)"));
            }
            let phoff = usize::try_from(phoff)
                .map_err(|_| format!("'{label}': ELF32 e_phoff ({phoff}) exceeds addressable range"))?;
            (phoff, usize::from(phentsize), usize::from(phnum))
        }
        other => return Err(format!("'{label}': unsupported ELF class ({other})")),
    };

    if phnum == 0 {
        return Err(format!("'{label}': ELF binary declares zero program headers"));
    }
    let table_len = phentsize
        .checked_mul(phnum)
        .and_then(|n| phoff.checked_add(n))
        .ok_or_else(|| format!("'{label}': ELF program header table offset overflow"))?;
    if table_len > bytes.len() {
        return Err(format!(
            "'{label}': ELF program header table extends past the {} bytes read (it ends at {table_len})",
            bytes.len()
        ));
    }

    let mut loads = Vec::new();
    for idx in 0..phnum {
        let base = phoff + idx * phentsize;
        let p_type = read_u32(bytes, base, endian).ok_or_else(|| format!("'{label}': bad p_type"))?;
        if p_type != PT_LOAD {
            continue;
        }
        let (p_offset, p_vaddr, p_align) = if class == ELFCLASS64 {
            (
                read_u64(bytes, base + 8, endian).ok_or_else(|| format!("'{label}': bad p_offset"))?,
                read_u64(bytes, base + 16, endian).ok_or_else(|| format!("'{label}': bad p_vaddr"))?,
                read_u64(bytes, base + 48, endian).ok_or_else(|| format!("'{label}': bad p_align"))?,
            )
        } else {
            (
                u64::from(read_u32(bytes, base + 4, endian).ok_or_else(|| format!("'{label}': bad p_offset"))?),
                u64::from(read_u32(bytes, base + 8, endian).ok_or_else(|| format!("'{label}': bad p_vaddr"))?),
                u64::from(read_u32(bytes, base + 28, endian).ok_or_else(|| format!("'{label}': bad p_align"))?),
            )
        };
        loads.push(ElfLoadSegment { index: idx, p_offset, p_vaddr, p_align });
    }
    if loads.is_empty() {
        return Err(format!("'{label}': ELF binary contains no PT_LOAD segments"));
    }
    Ok(loads)
}

/// Verifies every `PT_LOAD` segment in `bytes` satisfies Android 16 KB page-size alignment
/// (`p_align >= 16384`, power-of-two, and `p_offset % 16384 == p_vaddr % 16384`).
pub(crate) fn verify_elf_bytes_16kb_alignment(bytes: &[u8], label: &str) -> Result<(), String> {
    let loads = parse_elf_load_segments(bytes, label)?;
    let mut violations = Vec::new();
    for seg in loads {
        if seg.p_align < ANDROID_16KB_PAGE_SIZE || !seg.p_align.is_power_of_two() {
            violations.push(ElfAlignmentViolation {
                path: label.to_owned(),
                segment: seg,
                reason: format!(
                    "p_align={} (0x{:x}) < {} (0x{:x})",
                    seg.p_align, seg.p_align, ANDROID_16KB_PAGE_SIZE, ANDROID_16KB_PAGE_SIZE
                ),
            });
        } else if (seg.p_offset % ANDROID_16KB_PAGE_SIZE) != (seg.p_vaddr % ANDROID_16KB_PAGE_SIZE)
        {
            violations.push(ElfAlignmentViolation {
                path: label.to_owned(),
                segment: seg,
                reason: format!(
                    "p_offset (0x{:x}) and p_vaddr (0x{:x}) are not congruent modulo {} bytes",
                    seg.p_offset, seg.p_vaddr, ANDROID_16KB_PAGE_SIZE
                ),
            });
        }
    }
    if violations.is_empty() {
        return Ok(());
    }
    let mut msg = format!(
        "Android 16 KB page-size alignment check failed for '{label}':\n"
    );
    for v in &violations {
        msg.push_str(&format!(
            "  - PT_LOAD segment #{}: {}\n",
            v.segment.index, v.reason
        ));
    }
    msg.push_str(
        "Fix: link all 64-bit Android `.so` libraries with `-Wl,-z,max-page-size=16384` \
         (Rust: `-C link-arg=-Wl,-z,max-page-size=16384`; CMake/NDK: `target_link_options(... PRIVATE -Wl,-z,max-page-size=16384)` or Android NDK r28+).",
    );
    Err(msg)
}

/// Verifies a single `.so` binary file on disk for Android 16 KB `PT_LOAD` alignment.
pub(crate) fn verify_elf_file_16kb_alignment(path: &Path) -> Result<(), String> {
    let mut head = Vec::new();
    File::open(path)
        .and_then(|file| file.take(ELF_HEAD_BYTES as u64).read_to_end(&mut head))
        .map_err(|e| format!("failed to read Android shared library '{}': {e}", path.display()))?;
    verify_elf_bytes_16kb_alignment(&head, &path.display().to_string())
}

/// Verifies a slice of `(abi, so_path)` native libraries, enforcing 16 KB alignment on every
/// 64-bit ABI (`arm64-v8a`, `x86_64`) and aggregating all failures into one actionable error.
pub(crate) fn verify_android_so_list_16kb<'a>(
    libs: impl IntoIterator<Item = (&'a str, &'a Path)>,
) -> Result<(), String> {
    let mut errors = Vec::new();
    for (abi, path) in libs {
        if !abi_requires_16kb_alignment(abi) {
            continue;
        }
        if let Err(err) = verify_elf_file_16kb_alignment(path) {
            errors.push(err);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n\n"))
    }
}

/// Verifies every `.so` under `<jni_libs_root>/<abi>/` for all 64-bit ABIs (`arm64-v8a`, `x86_64`).
pub(crate) fn verify_jnilibs_dir_16kb(jni_libs_root: &Path) -> Result<(), String> {
    if !jni_libs_root.is_dir() {
        return Ok(());
    }
    let mut targets: Vec<(String, PathBuf)> = Vec::new();
    let entries = fs::read_dir(jni_libs_root)
        .map_err(|e| format!("failed to read '{}': {e}", jni_libs_root.display()))?;
    for entry in entries.flatten() {
        let abi_dir = entry.path();
        if !abi_dir.is_dir() {
            continue;
        }
        let Some(abi) = abi_dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        if !abi_requires_16kb_alignment(&abi) {
            continue;
        }
        let Ok(files) = fs::read_dir(&abi_dir) else {
            continue;
        };
        for file in files.flatten() {
            let p = file.path();
            if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("so") {
                targets.push((abi.clone(), p));
            }
        }
    }
    targets.sort();
    verify_android_so_list_16kb(targets.iter().map(|(a, p)| (a.as_str(), p.as_path())))
}

fn abi_from_android_archive_entry(path: &str, is_aab: bool) -> Option<&str> {
    if !is_aab {
        let rest = path.strip_prefix("lib/")?;
        let (abi, file) = rest.split_once('/')?;
        return (file.ends_with(".so") && !file.contains('/')).then_some(abi);
    }
    // AAB archives carry native libraries under `<module>/lib/<abi>/*.so` (e.g. `base/lib/...`
    // as well as dynamic feature modules like `camera_feature/lib/...`).
    let mut parts = path.split('/');
    let _module = parts.next()?;
    if parts.next()? != "lib" {
        return None;
    }
    let abi = parts.next()?;
    let file = parts.next()?;
    if parts.next().is_some() || !file.ends_with(".so") {
        return None;
    }
    Some(abi)
}

/// Verifies every 64-bit `.so` entry inside a packaged `.apk` or `.aab` ZIP archive using the
/// repository's streaming ZIP reader (`read_zip_matching_heads`, validating Central Directory &
/// CRC-32 integrity across all APK libs and all AAB modules `<module>/lib/<abi>/*.so`):
/// 1. ELF `PT_LOAD` segment alignment >= 16 KB (`16384`) and congruent `p_offset`/`p_vaddr`.
/// 2. For uncompressed (`STORE`) `.so` entries inside `.apk` archives (`!is_aab`), the ZIP payload
///    byte offset is a multiple of 16,384 bytes (`zipalign -P 16`).
pub(crate) fn verify_android_archive_16kb(archive_path: &Path, is_aab: bool) -> Result<(), String> {
    let entries = read_zip_matching_heads(archive_path, ELF_HEAD_BYTES, |entry_name| {
        abi_from_android_archive_entry(entry_name, is_aab)
            .is_some_and(abi_requires_16kb_alignment)
    })?;

    let mut errors = Vec::new();
    for entry in &entries {
        if !is_aab
            && entry.compression == ZipCompression::Store
            && (entry.data_offset % ANDROID_16KB_PAGE_SIZE) != 0
        {
            errors.push(format!(
                "Android 16 KB ZIP alignment check failed for '{}!{}': uncompressed .so data offset {} (0x{:x}) is not 16 KB aligned (offset % 16384 = {}).\nFix: align APKs with `zipalign -P 16 -f 4`.",
                archive_path.display(),
                entry.path,
                entry.data_offset,
                entry.data_offset,
                entry.data_offset % ANDROID_16KB_PAGE_SIZE
            ));
        }
        let label = format!("{}!{}", archive_path.display(), entry.path);
        if let Err(err) = verify_elf_bytes_16kb_alignment(&entry.data, &label) {
            errors.push(err);
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n\n")) }
}
