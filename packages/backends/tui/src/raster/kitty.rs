//! Kitty graphics protocol encoder with `U=1` Unicode placeholders (`U+10EEEE` + diacritics),
//! local POSIX `t=s` shm transport, SSH `t=d,o=z` zlib-chunked transport, and optional tmux DCS
//! passthrough wrapping.

use std::io::Write;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use flate2::{Compress, Compression, FlushCompress, Status};

use crate::cell::{CellFlags, CellGrid};
use crate::color::TermColor;
use crate::units::{CellRect, SignedCellRect};

use super::blocks::PixelBuffer;
use super::cache::RasterId;

/// Kitty graphics Unicode placeholder base code point (Plane 16 Private Use Area).
pub const PLACEHOLDER_CHAR: char = '\u{10EEEE}';

/// Official 297-entry Kitty `rowcolumn-diacritics.txt` lookup table mapping 0-based row/column
/// (and optional high-ID byte) indices to Unicode combining diacritics.
pub const ROWCOL_DIACRITICS: [char; 297] = [
    '\u{0305}', '\u{030D}', '\u{030E}', '\u{0310}', '\u{0312}', '\u{033D}', '\u{033E}', '\u{033F}',
    '\u{0346}', '\u{034A}', '\u{034B}', '\u{034C}', '\u{0350}', '\u{0351}', '\u{0352}', '\u{0357}',
    '\u{035B}', '\u{0363}', '\u{0364}', '\u{0365}', '\u{0366}', '\u{0367}', '\u{0368}', '\u{0369}',
    '\u{036A}', '\u{036B}', '\u{036C}', '\u{036D}', '\u{036E}', '\u{036F}', '\u{0483}', '\u{0484}',
    '\u{0485}', '\u{0486}', '\u{0487}', '\u{0592}', '\u{0593}', '\u{0594}', '\u{0595}', '\u{0597}',
    '\u{0598}', '\u{0599}', '\u{059C}', '\u{059D}', '\u{059E}', '\u{059F}', '\u{05A0}', '\u{05A1}',
    '\u{05A8}', '\u{05A9}', '\u{05AB}', '\u{05AC}', '\u{05AF}', '\u{05C4}', '\u{0610}', '\u{0611}',
    '\u{0612}', '\u{0613}', '\u{0614}', '\u{0615}', '\u{0616}', '\u{0617}', '\u{0657}', '\u{0658}',
    '\u{0659}', '\u{065A}', '\u{065B}', '\u{065D}', '\u{065E}', '\u{06D6}', '\u{06D7}', '\u{06D8}',
    '\u{06D9}', '\u{06DA}', '\u{06DB}', '\u{06DC}', '\u{06DF}', '\u{06E0}', '\u{06E1}', '\u{06E2}',
    '\u{06E4}', '\u{06E7}', '\u{06E8}', '\u{06EB}', '\u{06EC}', '\u{0730}', '\u{0732}', '\u{0733}',
    '\u{0735}', '\u{0736}', '\u{073A}', '\u{073D}', '\u{073F}', '\u{0740}', '\u{0741}', '\u{0743}',
    '\u{0745}', '\u{0747}', '\u{0749}', '\u{074A}', '\u{07EB}', '\u{07EC}', '\u{07ED}', '\u{07EE}',
    '\u{07EF}', '\u{07F0}', '\u{07F1}', '\u{07F3}', '\u{0816}', '\u{0817}', '\u{0818}', '\u{0819}',
    '\u{081B}', '\u{081C}', '\u{081D}', '\u{081E}', '\u{081F}', '\u{0820}', '\u{0821}', '\u{0822}',
    '\u{0823}', '\u{0825}', '\u{0826}', '\u{0827}', '\u{0829}', '\u{082A}', '\u{082B}', '\u{082C}',
    '\u{082D}', '\u{0951}', '\u{0953}', '\u{0954}', '\u{0F82}', '\u{0F83}', '\u{0F86}', '\u{0F87}',
    '\u{135D}', '\u{135E}', '\u{135F}', '\u{17DD}', '\u{193A}', '\u{1A17}', '\u{1A75}', '\u{1A76}',
    '\u{1A77}', '\u{1A78}', '\u{1A79}', '\u{1A7A}', '\u{1A7B}', '\u{1A7C}', '\u{1B6B}', '\u{1B6D}',
    '\u{1B6E}', '\u{1B6F}', '\u{1B70}', '\u{1B71}', '\u{1B72}', '\u{1B73}', '\u{1CD0}', '\u{1CD1}',
    '\u{1CD2}', '\u{1CDA}', '\u{1CDB}', '\u{1CE0}', '\u{1DC0}', '\u{1DC1}', '\u{1DC3}', '\u{1DC4}',
    '\u{1DC5}', '\u{1DC6}', '\u{1DC7}', '\u{1DC8}', '\u{1DC9}', '\u{1DCB}', '\u{1DCC}', '\u{1DD1}',
    '\u{1DD2}', '\u{1DD3}', '\u{1DD4}', '\u{1DD5}', '\u{1DD6}', '\u{1DD7}', '\u{1DD8}', '\u{1DD9}',
    '\u{1DDA}', '\u{1DDB}', '\u{1DDC}', '\u{1DDD}', '\u{1DDE}', '\u{1DDF}', '\u{1DE0}', '\u{1DE1}',
    '\u{1DE2}', '\u{1DE3}', '\u{1DE4}', '\u{1DE5}', '\u{1DE6}', '\u{1DFE}', '\u{20D0}', '\u{20D1}',
    '\u{20D4}', '\u{20D5}', '\u{20D6}', '\u{20D7}', '\u{20DB}', '\u{20DC}', '\u{20E1}', '\u{20E7}',
    '\u{20E9}', '\u{20F0}', '\u{2CEF}', '\u{2CF0}', '\u{2CF1}', '\u{2DE0}', '\u{2DE1}', '\u{2DE2}',
    '\u{2DE3}', '\u{2DE4}', '\u{2DE5}', '\u{2DE6}', '\u{2DE7}', '\u{2DE8}', '\u{2DE9}', '\u{2DEA}',
    '\u{2DEB}', '\u{2DEC}', '\u{2DED}', '\u{2DEE}', '\u{2DEF}', '\u{2DF0}', '\u{2DF1}', '\u{2DF2}',
    '\u{2DF3}', '\u{2DF4}', '\u{2DF5}', '\u{2DF6}', '\u{2DF7}', '\u{2DF8}', '\u{2DF9}', '\u{2DFA}',
    '\u{2DFB}', '\u{2DFC}', '\u{2DFD}', '\u{2DFE}', '\u{2DFF}', '\u{A66F}', '\u{A67C}', '\u{A67D}',
    '\u{A6F0}', '\u{A6F1}', '\u{A8E0}', '\u{A8E1}', '\u{A8E2}', '\u{A8E3}', '\u{A8E4}', '\u{A8E5}',
    '\u{A8E6}', '\u{A8E7}', '\u{A8E8}', '\u{A8E9}', '\u{A8EA}', '\u{A8EB}', '\u{A8EC}', '\u{A8ED}',
    '\u{A8EE}', '\u{A8EF}', '\u{A8F0}', '\u{A8F1}', '\u{AAB0}', '\u{AAB2}', '\u{AAB3}', '\u{AAB7}',
    '\u{AAB8}', '\u{AABE}', '\u{AABF}', '\u{AAC1}', '\u{FE20}', '\u{FE21}', '\u{FE22}', '\u{FE23}',
    '\u{FE24}', '\u{FE25}', '\u{FE26}', '\u{10A0F}', '\u{10A38}', '\u{1D185}', '\u{1D186}',
    '\u{1D187}', '\u{1D188}', '\u{1D189}', '\u{1D1AA}', '\u{1D1AB}', '\u{1D1AC}', '\u{1D1AD}',
    '\u{1D242}', '\u{1D243}', '\u{1D244}',
];

/// Maximum rows or columns expressible via Kitty `U=1` Unicode placeholders.
pub const MAX_PLACEHOLDER_DIM: u16 = ROWCOL_DIACRITICS.len() as u16;

/// Kitty base64 chunk payload size (4096 base64 chars = 3072 raw bytes).
const KITTY_B64_CHUNK_BYTES: usize = 4096;

/// Soft capacity cap retained by scratch buffers after oversized frames.
pub(crate) const SOFT_SCRATCH_CAP: usize = 256 * 1024;

/// Stack-allocated NUL-terminated POSIX shared-memory object name (`< 31` bytes for macOS
/// `PSHMNAMLEN`), eliminating per-upload `String`/`CString` heap allocations.
#[cfg(unix)]
#[derive(Clone, Copy)]
pub(crate) struct ShmName {
    buf: [u8; 32],
    len: u8,
}

#[cfg(unix)]
impl ShmName {
    fn format(pid: u32, seq: u32) -> Option<Self> {
        let mut buf = [0u8; 32];
        // Leave the final byte strictly `0` so `buf.as_ptr()` is always NUL-terminated.
        let mut cursor = std::io::Cursor::new(&mut buf[..31]);
        write!(&mut cursor, "/nv-tui-{pid:x}-{seq:x}").ok()?;
        let len = cursor.position() as u8;
        Some(Self { buf, len })
    }

    #[inline]
    fn as_bytes(&self) -> &[u8] {
        &self.buf[..usize::from(self.len)]
    }

    #[inline]
    pub(crate) fn as_c_ptr(&self) -> *const libc::c_char {
        self.buf.as_ptr().cast::<libc::c_char>()
    }
}

/// Kitty pixel data transport mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KittyTransport {
    /// Local POSIX `shm_open` (`t=s`), falling back to `DirectZlib` if shm creation fails or on
    /// non-Unix hosts.
    Shm,
    /// Inline zlib-compressed chunked base64 (`t=d,o=z`) suitable for SSH and remote terminals.
    DirectZlib,
}

/// Reusable scratch buffers for zero-steady-state-allocation Kitty encoding.
#[derive(Default)]
pub struct KittyScratch {
    pub(crate) zlib: Vec<u8>,
    pub(crate) b64: String,
    pub(crate) apc: Vec<u8>,
    pub(crate) compress: Option<Compress>,
}

impl KittyScratch {
    fn trim_oversized(&mut self) {
        if self.zlib.capacity() > SOFT_SCRATCH_CAP {
            self.zlib.clear();
            self.zlib.shrink_to(SOFT_SCRATCH_CAP);
        }
        if self.b64.capacity() > SOFT_SCRATCH_CAP {
            self.b64.clear();
            self.b64.shrink_to(SOFT_SCRATCH_CAP);
        }
        if self.apc.capacity() > SOFT_SCRATCH_CAP {
            self.apc.clear();
            self.apc.shrink_to(SOFT_SCRATCH_CAP);
        }
    }
}

/// Writes `raw_seq` into `out`, optionally wrapping it in a tmux DCS passthrough envelope
/// (`\x1bPtmux;...\x1b\\` with inner `0x1B` bytes doubled).
pub fn write_with_tmux_wrap(out: &mut Vec<u8>, raw_seq: &[u8], tmux_passthrough: bool) {
    if !tmux_passthrough {
        out.extend_from_slice(raw_seq);
        return;
    }
    out.extend_from_slice(b"\x1bPtmux;");
    for &b in raw_seq {
        if b == 0x1B {
            out.push(0x1B);
        }
        out.push(b);
    }
    out.extend_from_slice(b"\x1b\\");
}

/// Emits a Kitty virtual placement transmit command (`a=T,f=32,U=1,q=2`) for `pixels` into `out`.
///
/// Returns `true` when bytes were written. When POSIX shm (`t=s`) is used on Unix, appends the
/// created shm name into `pending_shm` so the caller can unlink it if the frame is dropped or
/// reset before reaching the terminal.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_kitty_upload(
    pixels: &PixelBuffer<'_>,
    id: RasterId,
    cols: u16,
    rows: u16,
    #[cfg_attr(not(unix), expect(unused_variables, reason = "shared memory is a Unix transport"))] transport: KittyTransport,
    tmux_passthrough: bool,
    scratch: &mut KittyScratch,
    #[cfg(unix)] pending_shm: &mut Vec<ShmName>,
    out: &mut Vec<u8>,
) -> bool {
    let Some(rgba) = pixels.tight_bytes() else {
        return false;
    };
    if id == RasterId::NONE || cols == 0 || rows == 0 {
        return false;
    }

    #[cfg(unix)]
    if transport == KittyTransport::Shm
        && let Some(shm_name) = create_posix_shm_buffer(rgba)
    {
        scratch.b64.clear();
        BASE64.encode_string(shm_name.as_bytes(), &mut scratch.b64);
        scratch.apc.clear();
        let _ = write!(
            &mut scratch.apc,
            "\x1b_Ga=T,f=32,s={},v={},S={},i={},c={},r={},U=1,t=s,q=2;{}\x1b\\",
            pixels.width,
            pixels.height,
            rgba.len(),
            id.raw(),
            cols,
            rows,
            scratch.b64
        );
        write_with_tmux_wrap(out, &scratch.apc, tmux_passthrough);
        pending_shm.push(shm_name);
        return true;
    }

    encode_kitty_direct_zlib(pixels, rgba, id, cols, rows, tmux_passthrough, scratch, out)
}

#[allow(clippy::too_many_arguments)]
fn encode_kitty_direct_zlib(
    pixels: &PixelBuffer<'_>,
    rgba: &[u8],
    id: RasterId,
    cols: u16,
    rows: u16,
    tmux_passthrough: bool,
    scratch: &mut KittyScratch,
    out: &mut Vec<u8>,
) -> bool {
    scratch.zlib.clear();
    let comp = scratch
        .compress
        .get_or_insert_with(|| Compress::new(Compression::fast(), true));
    comp.reset();
    let min_cap = rgba.len() + rgba.len() / 16 + 64;
    if scratch.zlib.capacity() < min_cap {
        scratch.zlib.reserve(min_cap);
    }
    let mut pos = 0usize;
    loop {
        let before_in = comp.total_in() as usize;
        let status =
            match comp.compress_vec(&rgba[pos..], &mut scratch.zlib, FlushCompress::Finish) {
                Ok(s) => s,
                Err(_) => return false,
            };
        pos = comp.total_in() as usize;
        match status {
            Status::StreamEnd => break,
            Status::Ok | Status::BufError => {
                if scratch.zlib.len() == scratch.zlib.capacity() {
                    scratch.zlib.reserve(4096);
                } else if pos == before_in && status == Status::BufError {
                    return false;
                }
            }
        }
    }
    scratch.b64.clear();
    BASE64.encode_string(&scratch.zlib, &mut scratch.b64);

    let b64_bytes = scratch.b64.as_bytes();
    if b64_bytes.is_empty() {
        return false;
    }

    let total = b64_bytes.len();
    let mut offset = 0usize;
    let mut chunk_idx = 0usize;
    while offset < total {
        let end = (offset + KITTY_B64_CHUNK_BYTES).min(total);
        let more = u8::from(end < total);
        let chunk = &b64_bytes[offset..end];

        scratch.apc.clear();
        if chunk_idx == 0 {
            let _ = write!(
                &mut scratch.apc,
                "\x1b_Ga=T,f=32,s={},v={},i={},c={},r={},U=1,t=d,o=z,q=2,m={more};",
                pixels.width,
                pixels.height,
                id.raw(),
                cols,
                rows
            );
        } else {
            let _ = write!(&mut scratch.apc, "\x1b_Gm={more},q=2;");
        }
        scratch.apc.extend_from_slice(chunk);
        scratch.apc.extend_from_slice(b"\x1b\\");
        write_with_tmux_wrap(out, &scratch.apc, tmux_passthrough);

        offset = end;
        chunk_idx += 1;
    }
    scratch.trim_oversized();
    true
}

/// Emits a Kitty delete command (`a=d,d=I,i=<id>,q=2`) freeing stored image data and placements
/// for slot `id` on the terminal.
pub fn write_kitty_delete(out: &mut Vec<u8>, id: RasterId, tmux_passthrough: bool) {
    if id == RasterId::NONE {
        return;
    }
    let mut tmp = [0u8; 48];
    let mut cursor = std::io::Cursor::new(&mut tmp[..]);
    if write!(&mut cursor, "\x1b_Ga=d,d=I,i={},q=2\x1b\\", id.raw()).is_ok() {
        let len = cursor.position() as usize;
        write_with_tmux_wrap(out, &tmp[..len], tmux_passthrough);
    }
}

/// Paints Kitty `U=1` Unicode placeholder cells (`U+10EEEE` + row/col diacritics) into `grid`
/// for the clipped sub-rectangle `world.intersect(clip)` with zero heap allocations.
pub fn paint_kitty_placeholders(
    grid: &mut CellGrid,
    world: impl Into<SignedCellRect>,
    clip: CellRect,
    id: RasterId,
) -> bool {
    let world = world.into();
    if id == RasterId::NONE
        || world.is_empty()
        || world.width > MAX_PLACEHOLDER_DIM
        || world.height > MAX_PLACEHOLDER_DIM
    {
        return false;
    }
    let vis = world.intersect(clip);
    if vis.is_empty() {
        return false;
    }

    let raw = id.raw();
    let fg = TermColor::Rgb(((raw >> 16) & 0xFF) as u8, ((raw >> 8) & 0xFF) as u8, (raw & 0xFF) as u8);
    let hi_byte = ((raw >> 24) & 0xFF) as usize;
    let mut hi_bytes = [0u8; 4];
    let hi_len = if hi_byte > 0 {
        ROWCOL_DIACRITICS
            .get(hi_byte)
            .map_or(0, |hd| hd.encode_utf8(&mut hi_bytes).len())
    } else {
        0
    };
    let slot_tag = id.cell_tag();

    let mut stack_buf = [0u8; 16];
    let mut base_bytes = [0u8; 4];
    let base_len = PLACEHOLDER_CHAR.encode_utf8(&mut base_bytes).len();
    stack_buf[..base_len].copy_from_slice(&base_bytes[..base_len]);

    for cy in vis.y..vis.bottom() {
        let rel_r = (i32::from(cy) - world.y) as usize;
        let Some(&row_d) = ROWCOL_DIACRITICS.get(rel_r) else {
            continue;
        };
        let mut row_bytes = [0u8; 4];
        let row_len = row_d.encode_utf8(&mut row_bytes).len();
        stack_buf[base_len..base_len + row_len].copy_from_slice(&row_bytes[..row_len]);

        for cx in vis.x..vis.right() {
            let rel_c = (i32::from(cx) - world.x) as usize;
            let Some(&col_d) = ROWCOL_DIACRITICS.get(rel_c) else {
                continue;
            };
            let mut col_bytes = [0u8; 4];
            let col_len = col_d.encode_utf8(&mut col_bytes).len();
            let mut total = base_len + row_len;
            stack_buf[total..total + col_len].copy_from_slice(&col_bytes[..col_len]);
            total += col_len;

            if hi_len > 0 && total + hi_len <= stack_buf.len() {
                stack_buf[total..total + hi_len].copy_from_slice(&hi_bytes[..hi_len]);
                total += hi_len;
            }

            if let Ok(grapheme) = core::str::from_utf8(&stack_buf[..total]) {
                let existing_bg = grid.get(cx, cy).map_or(TermColor::Reset, |c| c.bg);
                grid.set_raster_cell(cx, cy, grapheme, fg, existing_bg, slot_tag, CellFlags::NONE);
            }
        }
    }
    true
}

#[cfg(unix)]
pub(crate) fn unlink_shm_names(names: &mut Vec<ShmName>) {
    for name in names.drain(..) {
        // SAFETY: every entry is a NUL-terminated POSIX shm name created by `create_posix_shm_buffer`.
        unsafe {
            libc::shm_unlink(name.as_c_ptr());
        }
    }
}

#[cfg(unix)]
fn create_posix_shm_buffer(data: &[u8]) -> Option<ShmName> {
    use std::sync::atomic::{AtomicU32, Ordering};

    static SHM_COUNTER: AtomicU32 = AtomicU32::new(1);

    if data.is_empty() {
        return None;
    }
    let pid = std::process::id() & 0xFFFFF;
    let mut opened: Option<(libc::c_int, ShmName)> = None;
    for _ in 0..8 {
        let seq = SHM_COUNTER.fetch_add(1, Ordering::Relaxed) & 0xFFFFF;
        let name = ShmName::format(pid, seq)?;
        // SAFETY: `shm_open` creates a private 0600 POSIX shared-memory object with a valid
        // NUL-terminated stack name; retry with the next counter on `EEXIST`.
        let fd = unsafe {
            libc::shm_open(
                name.as_c_ptr(),
                libc::O_CREAT | libc::O_RDWR | libc::O_EXCL,
                0o600,
            )
        };
        if fd >= 0 {
            opened = Some((fd, name));
            break;
        }
        if std::io::Error::last_os_error().raw_os_error() != Some(libc::EEXIST) {
            return None;
        }
    }
    let (fd, name) = opened?;

    let ok = write_shm_fd(fd, data);
    // SAFETY: `fd` is an open file descriptor owned exclusively by this function.
    unsafe {
        libc::close(fd);
    }
    if ok {
        Some(name)
    } else {
        // SAFETY: unlinking the failed shm object cleans up the leaked name.
        unsafe {
            libc::shm_unlink(name.as_c_ptr());
        }
        None
    }
}

#[cfg(target_os = "linux")]
fn write_shm_fd(fd: libc::c_int, data: &[u8]) -> bool {
    // On Linux, writing via `write()` avoids SIGBUS if `/dev/shm` is full.
    let mut written = 0usize;
    while written < data.len() {
        // SAFETY: `fd` is valid and `data[written..]` is readable for the requested length.
        let n = unsafe {
            libc::write(
                fd,
                data.as_ptr().add(written).cast::<libc::c_void>(),
                data.len() - written,
            )
        };
        if n < 0 {
            if std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return false;
        }
        if n == 0 {
            return false;
        }
        written += n as usize;
    }
    true
}

#[cfg(all(unix, not(target_os = "linux")))]
fn write_shm_fd(fd: libc::c_int, data: &[u8]) -> bool {
    let Ok(len_off) = libc::off_t::try_from(data.len()) else {
        return false;
    };
    // SAFETY: `fd` is an open POSIX shm fd; `ftruncate` sizes it before `mmap`.
    if unsafe { libc::ftruncate(fd, len_off) } != 0 {
        return false;
    }
    // SAFETY: mapping `data.len()` writable bytes backed by the sized shm fd.
    let ptr = unsafe {
        libc::mmap(
            core::ptr::null_mut(),
            data.len(),
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        )
    };
    if ptr == libc::MAP_FAILED || ptr.is_null() {
        return false;
    }
    // SAFETY: `ptr` points to `data.len()` writable bytes disjoint from `data`.
    unsafe {
        core::ptr::copy_nonoverlapping(data.as_ptr(), ptr.cast::<u8>(), data.len());
        libc::munmap(ptr, data.len());
    }
    true
}
