//! Deterministic offline PCM waveform peak extraction, RMS metering, WAV slice decoding,
//! and zero-copy foreign buffer handoff.

use std::ffi::c_void;
use std::ops::Deref;
use std::ptr::NonNull;
use std::slice;

use nativeview_abi::DurationMs;

/// One waveform visualization bucket covering a contiguous range of audio frames.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WaveformPeak {
    /// Minimum signed sample in the bucket (`-1.0..=1.0`).
    pub min: f32,
    /// Maximum signed sample in the bucket (`-1.0..=1.0`).
    pub max: f32,
    /// Root-mean-square energy of the bucket (`0.0..=1.0`).
    pub rms: f32,
}

/// Sample encoding inside a WAV `data` chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcmEncoding {
    /// 16-bit signed little-endian linear PCM (`wFormatTag == 1`).
    I16Le,
    /// 32-bit IEEE 754 little-endian floating-point PCM (`wFormatTag == 3`).
    F32Le,
}

/// Zero-copy view of a validated RIFF/WAVE PCM buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WavView<'a> {
    pub encoding: PcmEncoding,
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub frame_count: usize,
    pub duration_ms: DurationMs,
    /// Borrowed slice pointing directly into the caller's input WAV buffer (zero copies).
    pub pcm_bytes: &'a [u8],
}

/// Errors produced by deterministic WAV parsing or waveform extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveformError {
    InvalidHeader,
    UnsupportedFormat,
    InvalidChannels,
    TruncatedData,
}

/// Release callback used by native hosts to hand off PCM buffers without copying.
pub type PcmReleaseFn = unsafe extern "C" fn(ptr: *mut u8, len: usize, ctx: *mut c_void);

/// Zero-copy owned PCM byte buffer handed across an FFI boundary.
///
/// Backed either by a Rust `Box<[u8]>` or by an external host allocation released through a
/// caller-supplied `extern "C"` destructor (zero allocate-and-copy on handoff).
pub struct OwnedPcmBuffer {
    ptr: NonNull<u8>,
    len: usize,
    release: Option<(PcmReleaseFn, *mut c_void)>,
    _rust_backing: Option<Box<[u8]>>,
}

// SAFETY: `OwnedPcmBuffer` holds exclusive ownership of its byte buffer and invokes the
// caller-supplied release callback once on drop.
unsafe impl Send for OwnedPcmBuffer {}
// SAFETY: Shared references only expose immutable `&[u8]` reads.
unsafe impl Sync for OwnedPcmBuffer {}

impl OwnedPcmBuffer {
    /// Wraps an existing `Vec<u8>` without copying its bytes.
    #[must_use]
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        let mut boxed = bytes.into_boxed_slice();
        let len = boxed.len();
        let ptr = NonNull::new(boxed.as_mut_ptr()).unwrap_or(NonNull::dangling());
        Self {
            ptr,
            len,
            release: None,
            _rust_backing: Some(boxed),
        }
    }

    /// Takes ownership of an externally allocated PCM buffer without copying.
    ///
    /// # Safety
    /// - When `len > 0`, `ptr` must be valid for reads of `len` bytes until `release` runs.
    /// - `release(ptr, len, ctx)` must be safe to call once from any thread when dropped.
    #[must_use]
    pub unsafe fn from_external(
        ptr: *mut u8,
        len: usize,
        release: PcmReleaseFn,
        ctx: *mut c_void,
    ) -> Self {
        let non_null = NonNull::new(ptr).unwrap_or(NonNull::dangling());
        Self {
            ptr: non_null,
            len: if ptr.is_null() { 0 } else { len },
            release: if ptr.is_null() {
                None
            } else {
                Some((release, ctx))
            },
            _rust_backing: None,
        }
    }

    /// Borrows the underlying byte slice with zero allocation.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        if self.len == 0 {
            return &[];
        }
        // SAFETY: `ptr` is valid for `len` bytes for the lifetime of `self`.
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl Deref for OwnedPcmBuffer {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        self.as_bytes()
    }
}

impl Drop for OwnedPcmBuffer {
    fn drop(&mut self) {
        if let Some((release, ctx)) = self.release.take() {
            // SAFETY: Guaranteed by `from_external` contract; called exactly once on drop.
            unsafe { release(self.ptr.as_ptr(), self.len, ctx) };
        }
    }
}

#[inline]
fn sanitize_sample(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

#[inline]
fn i16_to_f32(sample: i16) -> f32 {
    (f32::from(sample) / 32_768.0).clamp(-1.0, 1.0)
}

/// Computes `(rms, peak, clipped)` over interleaved `f32` PCM samples with zero allocations.
#[must_use]
pub fn compute_rms_peak_f32(samples: &[f32]) -> (f32, f32, bool) {
    if samples.is_empty() {
        return (0.0, 0.0, false);
    }
    let mut sum_sq: f64 = 0.0;
    let mut peak: f32 = 0.0;
    let mut clipped = false;
    for &raw in samples {
        let s = sanitize_sample(raw);
        let abs = s.abs();
        if abs >= 0.999 {
            clipped = true;
        }
        if abs > peak {
            peak = abs;
        }
        sum_sq += f64::from(s) * f64::from(s);
    }
    let rms = ((sum_sq / (samples.len() as f64)).sqrt() as f32).clamp(0.0, 1.0);
    (rms, peak.clamp(0.0, 1.0), clipped)
}

/// Computes `(rms, peak, clipped)` over interleaved `i16` PCM samples with zero allocations.
#[must_use]
pub fn compute_rms_peak_i16(samples: &[i16]) -> (f32, f32, bool) {
    if samples.is_empty() {
        return (0.0, 0.0, false);
    }
    let mut sum_sq: f64 = 0.0;
    let mut peak: f32 = 0.0;
    let mut clipped = false;
    for &sample in samples {
        if sample == i16::MAX || sample == i16::MIN {
            clipped = true;
        }
        let s = i16_to_f32(sample);
        let abs = s.abs();
        if abs > peak {
            peak = abs;
        }
        sum_sq += f64::from(s) * f64::from(s);
    }
    let rms = ((sum_sq / (samples.len() as f64)).sqrt() as f32).clamp(0.0, 1.0);
    (rms, peak.clamp(0.0, 1.0), clipped)
}

/// Computes `(rms, peak, clipped)` directly from little-endian 16-bit PCM bytes (zero allocations).
#[must_use]
pub fn compute_rms_peak_pcm16_le(bytes: &[u8]) -> (f32, f32, bool) {
    let count = bytes.len() / 2;
    if count == 0 {
        return (0.0, 0.0, false);
    }
    let mut sum_sq: f64 = 0.0;
    let mut peak: f32 = 0.0;
    let mut clipped = false;
    for chunk in bytes.as_chunks::<2>().0 {
        let sample = i16::from_le_bytes([chunk[0], chunk[1]]);
        if sample == i16::MAX || sample == i16::MIN {
            clipped = true;
        }
        let s = i16_to_f32(sample);
        let abs = s.abs();
        if abs > peak {
            peak = abs;
        }
        sum_sq += f64::from(s) * f64::from(s);
    }
    let rms = ((sum_sq / (count as f64)).sqrt() as f32).clamp(0.0, 1.0);
    (rms, peak.clamp(0.0, 1.0), clipped)
}

/// Extracts deterministic waveform peaks from interleaved `f32` PCM samples into `out` with zero
/// heap allocations. Multi-channel frames are averaged per frame before bucketing.
pub fn extract_peaks_f32_into(
    samples: &[f32],
    channels: usize,
    out: &mut [WaveformPeak],
) -> Result<usize, WaveformError> {
    if channels == 0 {
        return Err(WaveformError::InvalidChannels);
    }
    if out.is_empty() {
        return Ok(0);
    }
    let total_frames = samples.len() / channels;
    if total_frames == 0 {
        out.fill(WaveformPeak::default());
        return Ok(out.len());
    }
    let buckets = out.len();
    let inv_channels = 1.0 / (channels as f32);
    for (b, slot) in out.iter_mut().enumerate() {
        let start = (b * total_frames) / buckets;
        let end = (((b + 1) * total_frames) / buckets).max(start + 1).min(total_frames);
        let mut min_v: f32 = 1.0;
        let mut max_v: f32 = -1.0;
        let mut sum_sq: f64 = 0.0;
        let mut count: usize = 0;
        for frame in start..end {
            let base = frame * channels;
            let mut mono = 0.0_f32;
            for ch in 0..channels {
                if let Some(&v) = samples.get(base + ch) {
                    mono += sanitize_sample(v);
                }
            }
            mono = (mono * inv_channels).clamp(-1.0, 1.0);
            if mono < min_v {
                min_v = mono;
            }
            if mono > max_v {
                max_v = mono;
            }
            sum_sq += f64::from(mono) * f64::from(mono);
            count += 1;
        }
        *slot = if count == 0 {
            WaveformPeak::default()
        } else {
            WaveformPeak {
                min: min_v,
                max: max_v,
                rms: ((sum_sq / (count as f64)).sqrt() as f32).clamp(0.0, 1.0),
            }
        };
    }
    Ok(buckets)
}

/// Convenience allocating wrapper around [`extract_peaks_f32_into`].
pub fn extract_peaks_f32(
    samples: &[f32],
    channels: usize,
    buckets: usize,
) -> Result<Vec<WaveformPeak>, WaveformError> {
    let mut out = vec![WaveformPeak::default(); buckets];
    extract_peaks_f32_into(samples, channels, &mut out)?;
    Ok(out)
}

/// Extracts deterministic waveform peaks from interleaved `i16` PCM samples into `out` with zero
/// heap allocations.
pub fn extract_peaks_i16_into(
    samples: &[i16],
    channels: usize,
    out: &mut [WaveformPeak],
) -> Result<usize, WaveformError> {
    if channels == 0 {
        return Err(WaveformError::InvalidChannels);
    }
    if out.is_empty() {
        return Ok(0);
    }
    let total_frames = samples.len() / channels;
    if total_frames == 0 {
        out.fill(WaveformPeak::default());
        return Ok(out.len());
    }
    let buckets = out.len();
    let inv_channels = 1.0 / (channels as f32);
    for (b, slot) in out.iter_mut().enumerate() {
        let start = (b * total_frames) / buckets;
        let end = (((b + 1) * total_frames) / buckets).max(start + 1).min(total_frames);
        let mut min_v: f32 = 1.0;
        let mut max_v: f32 = -1.0;
        let mut sum_sq: f64 = 0.0;
        let mut count: usize = 0;
        for frame in start..end {
            let base = frame * channels;
            let mut mono = 0.0_f32;
            for ch in 0..channels {
                if let Some(&v) = samples.get(base + ch) {
                    mono += i16_to_f32(v);
                }
            }
            mono = (mono * inv_channels).clamp(-1.0, 1.0);
            if mono < min_v {
                min_v = mono;
            }
            if mono > max_v {
                max_v = mono;
            }
            sum_sq += f64::from(mono) * f64::from(mono);
            count += 1;
        }
        *slot = if count == 0 {
            WaveformPeak::default()
        } else {
            WaveformPeak {
                min: min_v,
                max: max_v,
                rms: ((sum_sq / (count as f64)).sqrt() as f32).clamp(0.0, 1.0),
            }
        };
    }
    Ok(buckets)
}

/// Convenience allocating wrapper around [`extract_peaks_i16_into`].
pub fn extract_peaks_i16(
    samples: &[i16],
    channels: usize,
    buckets: usize,
) -> Result<Vec<WaveformPeak>, WaveformError> {
    let mut out = vec![WaveformPeak::default(); buckets];
    extract_peaks_i16_into(samples, channels, &mut out)?;
    Ok(out)
}

/// Extracts deterministic waveform peaks directly from little-endian 16-bit PCM bytes into `out`
/// with zero heap allocations and zero intermediate sample copies.
pub fn extract_peaks_pcm16_le_into(
    bytes: &[u8],
    channels: usize,
    out: &mut [WaveformPeak],
) -> Result<usize, WaveformError> {
    if channels == 0 {
        return Err(WaveformError::InvalidChannels);
    }
    if out.is_empty() {
        return Ok(0);
    }
    let bytes_per_frame = channels.checked_mul(2).ok_or(WaveformError::InvalidChannels)?;
    let total_frames = bytes.len() / bytes_per_frame;
    if total_frames == 0 {
        out.fill(WaveformPeak::default());
        return Ok(out.len());
    }
    let buckets = out.len();
    let inv_channels = 1.0 / (channels as f32);
    for (b, slot) in out.iter_mut().enumerate() {
        let start = (b * total_frames) / buckets;
        let end = (((b + 1) * total_frames) / buckets).max(start + 1).min(total_frames);
        let mut min_v: f32 = 1.0;
        let mut max_v: f32 = -1.0;
        let mut sum_sq: f64 = 0.0;
        let mut count: usize = 0;
        for frame in start..end {
            let frame_off = frame * bytes_per_frame;
            let mut mono = 0.0_f32;
            for ch in 0..channels {
                let off = frame_off + ch * 2;
                if let Some(pair) = bytes.get(off..off + 2) {
                    mono += i16_to_f32(i16::from_le_bytes([pair[0], pair[1]]));
                }
            }
            mono = (mono * inv_channels).clamp(-1.0, 1.0);
            if mono < min_v {
                min_v = mono;
            }
            if mono > max_v {
                max_v = mono;
            }
            sum_sq += f64::from(mono) * f64::from(mono);
            count += 1;
        }
        *slot = if count == 0 {
            WaveformPeak::default()
        } else {
            WaveformPeak {
                min: min_v,
                max: max_v,
                rms: ((sum_sq / (count as f64)).sqrt() as f32).clamp(0.0, 1.0),
            }
        };
    }
    Ok(buckets)
}

#[inline]
fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let s = buf.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let s = buf.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Validates and borrows the PCM payload from a RIFF/WAVE container with zero allocations and
/// zero copies. Fuzz-safe against arbitrary truncated or malformed inputs.
pub fn decode_wav_slice(wav: &[u8]) -> Result<WavView<'_>, WaveformError> {
    if wav.len() < 44 || wav.get(0..4) != Some(b"RIFF") || wav.get(8..12) != Some(b"WAVE") {
        return Err(WaveformError::InvalidHeader);
    }
    let mut pos: usize = 12;
    let mut fmt_tag: Option<u16> = None;
    let mut channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut pcm_bytes: Option<&[u8]> = None;

    while let Some(chunk_hdr) = wav.get(pos..pos.saturating_add(8)) {
        if chunk_hdr.len() < 8 {
            break;
        }
        let chunk_id = &chunk_hdr[0..4];
        let chunk_len = u32::from_le_bytes([chunk_hdr[4], chunk_hdr[5], chunk_hdr[6], chunk_hdr[7]]) as usize;
        let data_start = pos.checked_add(8).ok_or(WaveformError::TruncatedData)?;
        let data_end = data_start.checked_add(chunk_len).ok_or(WaveformError::TruncatedData)?;
        let payload = wav.get(data_start..data_end).ok_or(WaveformError::TruncatedData)?;
        if chunk_id == b"fmt " {
            if payload.len() < 16 {
                return Err(WaveformError::InvalidHeader);
            }
            fmt_tag = read_u16_le(payload, 0);
            channels = read_u16_le(payload, 2).ok_or(WaveformError::InvalidHeader)?;
            sample_rate = read_u32_le(payload, 4).ok_or(WaveformError::InvalidHeader)?;
            bits_per_sample = read_u16_le(payload, 14).ok_or(WaveformError::InvalidHeader)?;
        } else if chunk_id == b"data" {
            pcm_bytes = Some(payload);
        }
        if fmt_tag.is_some() && pcm_bytes.is_some() {
            break;
        }
        // RIFF chunks are word-aligned (padded to even byte boundary).
        let padded = chunk_len.checked_add(chunk_len & 1).ok_or(WaveformError::TruncatedData)?;
        pos = data_start.checked_add(padded).ok_or(WaveformError::TruncatedData)?;
    }

    let encoding = match (fmt_tag, bits_per_sample) {
        (Some(1), 16) => PcmEncoding::I16Le,
        (Some(3), 32) => PcmEncoding::F32Le,
        (None, _) => return Err(WaveformError::InvalidHeader),
        _ => return Err(WaveformError::UnsupportedFormat),
    };
    if channels == 0 || sample_rate == 0 {
        return Err(WaveformError::InvalidHeader);
    }
    let data = pcm_bytes.ok_or(WaveformError::TruncatedData)?;
    let bytes_per_sample = usize::from(bits_per_sample / 8);
    let bytes_per_frame = usize::from(channels)
        .checked_mul(bytes_per_sample)
        .ok_or(WaveformError::InvalidHeader)?;
    if bytes_per_frame == 0 {
        return Err(WaveformError::InvalidHeader);
    }
    let frame_count = data.len() / bytes_per_frame;
    let duration_ms = ((frame_count as u64).saturating_mul(1000) / u64::from(sample_rate))
        .min(u64::from(u32::MAX)) as u32;

    Ok(WavView {
        encoding,
        sample_rate,
        channels,
        bits_per_sample,
        frame_count,
        duration_ms: DurationMs(duration_ms),
        pcm_bytes: data,
    })
}

/// Encodes interleaved 16-bit signed PCM samples into a canonical 44-byte-header RIFF/WAVE file.
#[must_use]
pub fn encode_wav_pcm16(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
    let ch = channels.max(1);
    let sr = sample_rate.max(1);
    let data_bytes = (samples.len().saturating_mul(2)).min(u32::MAX as usize) as u32;
    let byte_rate = sr.saturating_mul(u32::from(ch)).saturating_mul(2);
    let block_align = ch.saturating_mul(2);
    let riff_size = 36u32.saturating_add(data_bytes);

    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&ch.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}
