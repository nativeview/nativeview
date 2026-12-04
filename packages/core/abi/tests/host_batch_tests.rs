//! Regression tests for `nativeview-abi` host event batch sizing and const enum decoding (P2#1).

use nativeview_abi::{
    host_batch_padded_record_len, NvHostEventKind, NV_HOST_RECORD_HEADER_LEN,
};

#[test]
fn host_batch_padded_record_len_is_checked_against_overflow() {
    assert_eq!(host_batch_padded_record_len(0), Some(NV_HOST_RECORD_HEADER_LEN));
    assert_eq!(host_batch_padded_record_len(1), Some(NV_HOST_RECORD_HEADER_LEN + 8));
    assert_eq!(host_batch_padded_record_len(8), Some(NV_HOST_RECORD_HEADER_LEN + 8));
    assert_eq!(host_batch_padded_record_len(9), Some(NV_HOST_RECORD_HEADER_LEN + 16));
    assert_eq!(host_batch_padded_record_len(usize::MAX), None);
    assert_eq!(host_batch_padded_record_len(usize::MAX - 7), None);
    assert_eq!(host_batch_padded_record_len(usize::MAX - NV_HOST_RECORD_HEADER_LEN), None);
}

#[test]
fn host_event_kind_try_from_u8_is_const_and_matches_from_repr() {
    const K0: Option<NvHostEventKind> = NvHostEventKind::try_from_u8(0);
    const K1: Option<NvHostEventKind> = NvHostEventKind::try_from_u8(1);
    const K2: Option<NvHostEventKind> = NvHostEventKind::try_from_u8(2);
    const K3: Option<NvHostEventKind> = NvHostEventKind::try_from_u8(3);
    const K4: Option<NvHostEventKind> = NvHostEventKind::try_from_u8(4);
    assert_eq!(K0, None);
    assert_eq!(K1, Some(NvHostEventKind::Response));
    assert_eq!(K2, Some(NvHostEventKind::Push));
    assert_eq!(K3, Some(NvHostEventKind::Channel));
    assert_eq!(K4, None);
    for raw in 0..=u8::MAX {
        assert_eq!(NvHostEventKind::try_from_u8(raw), NvHostEventKind::from_repr(raw));
    }
}
