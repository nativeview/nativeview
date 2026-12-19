//! Zero-allocation steady-state wire dispatch & round-trip verification for `nativeview-media-fit`.

use nativeview_codec::{ByteReader, ByteSink, NvDecode, NvEncode, SliceWriter};
use nativeview_media_fit::direct::DirectMediaFitEngine;
use nativeview_media_fit::spec::wire::dispatch_media_fit_wire;
use nativeview_media_fit::spec::{
    Framing, ImageFit, ImagePlacement, ImageSampling, MatrixSamplingFlags, ObjectPosition,
    ResolvedSampling, ScaledDimensions, ViewBox, NV_MOD_MEDIA_FIT_METHOD_COMPUTE_MATRIX_SAMPLING_FLAGS,
    NV_MOD_MEDIA_FIT_METHOD_COMPUTE_PLACEMENT, NV_MOD_MEDIA_FIT_METHOD_COMPUTE_PLACEMENT_SCALED,
    NV_MOD_MEDIA_FIT_METHOD_COMPUTE_SCALED_DIMENSIONS, NV_MOD_MEDIA_FIT_METHOD_PARSE_IMAGE_FIT,
    NV_MOD_MEDIA_FIT_METHOD_PARSE_IMAGE_SAMPLING, NV_MOD_MEDIA_FIT_METHOD_RESOLVE_SAMPLING_MODE,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn stateless_wire_dispatch_roundtrips_all_methods_with_zero_heap_allocations() {
    let framing = Framing {
        fit: ImageFit::Cover,
        position: ObjectPosition { x: 0.5, y: 0.5 },
        view_box: ViewBox {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        },
    };

    // 1. Pre-encode compute_placement request into stack buffer.
    let mut req_buf = [0u8; 128];
    let req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        w.put_f32(0.0).unwrap();
        w.put_f32(0.0).unwrap();
        w.put_f32(100.0).unwrap();
        w.put_f32(100.0).unwrap();
        w.put_f32(200.0).unwrap();
        w.put_f32(100.0).unwrap();
        framing.encode(&mut w).unwrap();
        w.written().len()
    };

    // Positive control: prove CountingAlloc observes real allocations.
    let (_, probe_allocs) = count_allocs(|| {
        let v = vec![1u8; 64];
        std::hint::black_box(&v);
    });
    assert!(probe_allocs > 0, "CountingAlloc positive control must observe allocations");

    // Steady-state zero-alloc compute_placement wire dispatch x64.
    let mut got_placement = None;
    let (_, allocs) = count_allocs(|| {
        for _ in 0..64 {
            dispatch_media_fit_wire::<DirectMediaFitEngine>(
                NV_MOD_MEDIA_FIT_METHOD_COMPUTE_PLACEMENT,
                &req_buf[..req_len],
                |reply| {
                    let mut r = ByteReader::new(reply);
                    let decoded = Option::<ImagePlacement>::decode(&mut r).unwrap();
                    r.finish().unwrap();
                    got_placement = decoded;
                },
            )
            .unwrap();
        }
    });
    assert_eq!(allocs, 0, "compute_placement wire dispatch must allocate 0 bytes");
    let p = got_placement.expect("valid placement");
    assert_eq!((p.src_x, p.src_y, p.src_w, p.src_h), (50.0, 0.0, 100.0, 100.0));
    assert_eq!((p.dst_x, p.dst_y, p.dst_w, p.dst_h), (0.0, 0.0, 100.0, 100.0));

    // 2. compute_placement_scaled (zero-alloc)
    let scaled_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        w.put_f32(0.0).unwrap();
        w.put_f32(0.0).unwrap();
        w.put_f32(100.0).unwrap();
        w.put_f32(100.0).unwrap();
        w.put_u32(400).unwrap();
        w.put_u32(200).unwrap();
        w.put_u32(200).unwrap();
        w.put_u32(100).unwrap();
        framing.encode(&mut w).unwrap();
        w.written().len()
    };
    let mut got_scaled = None;
    let (_, allocs_scaled) = count_allocs(|| {
        dispatch_media_fit_wire::<DirectMediaFitEngine>(
            NV_MOD_MEDIA_FIT_METHOD_COMPUTE_PLACEMENT_SCALED,
            &req_buf[..scaled_req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_scaled = Option::<ImagePlacement>::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_scaled, 0);
    let ps = got_scaled.expect("valid scaled placement");
    assert_eq!((ps.src_x, ps.src_w, ps.src_h), (50.0, 100.0, 100.0));

    // 3. compute_scaled_dimensions (zero-alloc)
    let dim_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        w.put_u32(4000).unwrap();
        w.put_u32(2000).unwrap();
        w.put_u32(512).unwrap();
        w.written().len()
    };
    let mut got_dims = ScaledDimensions { width: 0, height: 0 };
    let (_, allocs_dims) = count_allocs(|| {
        dispatch_media_fit_wire::<DirectMediaFitEngine>(
            NV_MOD_MEDIA_FIT_METHOD_COMPUTE_SCALED_DIMENSIONS,
            &req_buf[..dim_req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_dims = ScaledDimensions::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_dims, 0);
    assert_eq!((got_dims.width, got_dims.height), (512, 256));

    // 4. resolve_sampling_mode (zero-alloc)
    let samp_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        ImageSampling::Auto.encode(&mut w).unwrap();
        w.put_bool(false).unwrap();
        w.put_bool(true).unwrap();
        w.written().len()
    };
    let mut got_samp = ResolvedSampling::Nearest;
    let (_, allocs_samp) = count_allocs(|| {
        dispatch_media_fit_wire::<DirectMediaFitEngine>(
            NV_MOD_MEDIA_FIT_METHOD_RESOLVE_SAMPLING_MODE,
            &req_buf[..samp_req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_samp = ResolvedSampling::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_samp, 0);
    assert_eq!(got_samp, ResolvedSampling::Trilinear);

    // 5. compute_matrix_sampling_flags (zero-alloc)
    let mat_req_len = {
        let mut w = SliceWriter::new(&mut req_buf);
        for v in [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 64.0, 64.0, 64.0, 64.0] {
            w.put_f32(v).unwrap();
        }
        w.put_bool(true).unwrap();
        w.written().len()
    };
    let mut got_flags = MatrixSamplingFlags {
        is_exact: false,
        is_minifying: true,
    };
    let (_, allocs_mat) = count_allocs(|| {
        dispatch_media_fit_wire::<DirectMediaFitEngine>(
            NV_MOD_MEDIA_FIT_METHOD_COMPUTE_MATRIX_SAMPLING_FLAGS,
            &req_buf[..mat_req_len],
            |reply| {
                let mut r = ByteReader::new(reply);
                got_flags = MatrixSamplingFlags::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_mat, 0);
    assert!(got_flags.is_exact && !got_flags.is_minifying);

    // 6. parse_image_fit & parse_image_sampling (single-String wire shape = raw UTF-8 bytes, zero-alloc)
    let fit_raw = b"  SCALE-DOWN ";
    let mut got_fit = None;
    let (_, allocs_fit) = count_allocs(|| {
        dispatch_media_fit_wire::<DirectMediaFitEngine>(
            NV_MOD_MEDIA_FIT_METHOD_PARSE_IMAGE_FIT,
            fit_raw,
            |reply| {
                let mut r = ByteReader::new(reply);
                got_fit = Option::<ImageFit>::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_fit, 0);
    assert_eq!(got_fit, Some(ImageFit::ScaleDown));

    let samp_raw = b"pixelated";
    let mut got_parsed_samp = None;
    let (_, allocs_psamp) = count_allocs(|| {
        dispatch_media_fit_wire::<DirectMediaFitEngine>(
            NV_MOD_MEDIA_FIT_METHOD_PARSE_IMAGE_SAMPLING,
            samp_raw,
            |reply| {
                let mut r = ByteReader::new(reply);
                got_parsed_samp = Option::<ImageSampling>::decode(&mut r).unwrap();
                r.finish().unwrap();
            },
        )
        .unwrap();
    });
    assert_eq!(allocs_psamp, 0);
    assert_eq!(got_parsed_samp, Some(ImageSampling::Nearest));

    // 7. Malformed wire rejection (truncated payload & unknown method)
    assert!(
        dispatch_media_fit_wire::<DirectMediaFitEngine>(
            NV_MOD_MEDIA_FIT_METHOD_COMPUTE_PLACEMENT,
            &[0u8; 4],
            |_| unreachable!(),
        )
        .is_err()
    );
    assert!(
        dispatch_media_fit_wire::<DirectMediaFitEngine>(9999, &[], |_| unreachable!()).is_err()
    );
}
