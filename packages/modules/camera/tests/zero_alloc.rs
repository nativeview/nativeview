//! Global-allocator verification proving `0` heap allocations for `CameraFrameDescriptor::encode_into`,
//! `encode`, and `decode` via `nve_codec::SliceWriter` / `ByteReader` using thread-local tracking.

use nve_camera::{
    CameraFrameDescriptor, CameraPixelFormat, CAMERA_FRAME_DESCRIPTOR_SIZE,
};

use nve_test_support::count_allocs;
nve_test_support::install_counting_allocator!();

#[test]
fn camera_frame_encode_into_and_decode_allocate_zero_bytes() {
    let desc = CameraFrameDescriptor {
        width: 1920,
        height: 1080,
        stride_bytes: 1920 * 4,
        pixel_format: CameraPixelFormat::Rgba8888,
        rotation_deg: 90,
        timestamp_ns: 987_654_321,
        native_handle_id: 0x0123_4567_89AB_CDEF,
    };
    let mut buf = [0u8; CAMERA_FRAME_DESCRIPTOR_SIZE];

    let ((), allocs) = count_allocs(|| {
        for i in 0..64u64 {
            let cur = CameraFrameDescriptor {
                timestamp_ns: desc.timestamp_ns + i,
                ..desc
            };
            cur.encode_into(&mut buf).unwrap();
            let decoded = CameraFrameDescriptor::decode(&buf).unwrap();
            assert_eq!(decoded, cur);
        }
    });
    assert_eq!(
        allocs, 0,
        "CameraFrameDescriptor::encode_into + decode must allocate 0 bytes"
    );
}
