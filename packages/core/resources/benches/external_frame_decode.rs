//! Criterion benchmarks for zero-alloc CPU frame decoding (`NV12`, 10-bit `P010` SDR & PQ HDR,
//! and tri-planar `YUV420_888`) in `nativeview_resources::external_frame::with_decoded_cpu_frame`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_resources::external_frame::{
    with_decoded_cpu_frame, CpuFrameDesc, ExternalFrameLease, FrameColorRange, FrameColorSpace,
    FrameSourceId,
    FramePixelFormat, FrameTransfer, NvFramePlane, NV_VIDEO_FRAME_MAX_PLANES,
};

fn make_p010_frame(w: u32, h: u32, transfer: FrameTransfer) -> ExternalFrameLease {
    let y_stride = w * 2;
    let uv_stride = w.div_ceil(2) * 4;
    let y_len = (y_stride * h) as usize;
    let uv_len = (uv_stride * h.div_ceil(2)) as usize;
    let mut buf = vec![0u8; y_len + uv_len];
    for i in (0..y_len).step_by(2) {
        let s = (512u16 << 6).to_le_bytes();
        buf[i] = s[0];
        buf[i + 1] = s[1];
    }
    for i in (y_len..y_len + uv_len).step_by(2) {
        let s = (512u16 << 6).to_le_bytes();
        buf[i] = s[0];
        buf[i + 1] = s[1];
    }
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane { offset: 0, stride_bytes: y_stride, pixel_stride: 2, _pad: 0 };
    planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: uv_stride, pixel_stride: 4, _pad: 0 };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::P010,
            color_space: FrameColorSpace::Bt2020,
            transfer,
            color_range: FrameColorRange::Video,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(1),
            timestamp_ns: 0,
            frame_seq: 1,
            planes,
        },
        buf.into_boxed_slice(),
    )
    .expect("valid P010 benchmark lease")
}

fn make_yuv420_frame(w: u32, h: u32, chroma_pixel_stride: u16) -> ExternalFrameLease {
    let cw = w.div_ceil(2);
    let ch = h.div_ceil(2);
    let y_len = (w * h) as usize;
    let c_stride = (cw - 1) * u32::from(chroma_pixel_stride) + 1;
    let c_len = (c_stride * ch) as usize;
    let buf = vec![128u8; y_len + 2 * c_len];
    let mut planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    planes[0] = NvFramePlane { offset: 0, stride_bytes: w, pixel_stride: 1, _pad: 0 };
    planes[1] = NvFramePlane {
        offset: y_len as u32,
        stride_bytes: c_stride,
        pixel_stride: chroma_pixel_stride,
        _pad: 0,
    };
    planes[2] = NvFramePlane {
        offset: (y_len + c_len) as u32,
        stride_bytes: c_stride,
        pixel_stride: chroma_pixel_stride,
        _pad: 0,
    };
    ExternalFrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: w,
            height: h,
            pixel_format: FramePixelFormat::Yuv420_888,
            color_space: FrameColorSpace::Rec709,
            transfer: FrameTransfer::Srgb,
            color_range: FrameColorRange::Video,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(2),
            timestamp_ns: 0,
            frame_seq: 1,
            planes,
        },
        buf.into_boxed_slice(),
    )
    .expect("valid YUV420_888 benchmark lease")
}

fn bench_cpu_decode(c: &mut Criterion) {
    let (w, h) = (640u32, 360u32);
    let p010_sdr = make_p010_frame(w, h, FrameTransfer::Srgb);
    let p010_pq = make_p010_frame(w, h, FrameTransfer::Pq);
    let yuv_planar = make_yuv420_frame(w, h, 1);
    let yuv_semi = make_yuv420_frame(w, h, 2);
    let mut scratch = Vec::with_capacity((w * h * 4) as usize);

    c.bench_function("cpu_decode_p010_640x360_bt2020_sdr", |b| {
        b.iter(|| {
            let n = with_decoded_cpu_frame(black_box(&p010_sdr), &mut scratch, |f| Some(f.bytes.len()));
            black_box(n)
        });
    });

    c.bench_function("cpu_decode_p010_640x360_bt2020_pq", |b| {
        b.iter(|| {
            let n = with_decoded_cpu_frame(black_box(&p010_pq), &mut scratch, |f| Some(f.bytes.len()));
            black_box(n)
        });
    });

    c.bench_function("cpu_decode_yuv420_888_640x360_planar", |b| {
        b.iter(|| {
            let n = with_decoded_cpu_frame(black_box(&yuv_planar), &mut scratch, |f| Some(f.bytes.len()));
            black_box(n)
        });
    });

    c.bench_function("cpu_decode_yuv420_888_640x360_semi_planar", |b| {
        b.iter(|| {
            let n = with_decoded_cpu_frame(black_box(&yuv_semi), &mut scratch, |f| Some(f.bytes.len()));
            black_box(n)
        });
    });
}

criterion_group!(benches, bench_cpu_decode);
criterion_main!(benches);
