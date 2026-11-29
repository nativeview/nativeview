use super::super::batch_call::{run_direct_batch_ffi, set_current_batch_op};
use super::super::batch_replies::{BatchReplyTable, BatchReplyWriter};
use super::*;
use nve_codec::{ByteWriter, StackWriter, DEFAULT_MAX_BYTES};

fn dec_u32(r: &mut ByteReader<'_>) -> Result<u32, CodecError> {
    r.read_u32()
}

fn dec_string(r: &mut ByteReader<'_>) -> Result<String, CodecError> {
    r.read_string(DEFAULT_MAX_BYTES)
}

#[test]
fn header_roundtrip_and_rejection_cases() {
    let mut stack = [0u8; 32];
    let mut w = StackWriter::new(&mut stack);
    write_batch_header(&mut w, 2, 0x1122_3344_5566_7788).unwrap();
    w.put_u16(1).unwrap();
    w.put_u16(2).unwrap();

    let (count, mut r) = read_batch_header(w.as_slice(), 0x1122_3344_5566_7788).unwrap();
    assert_eq!(count, 2);
    assert_eq!(r.read_u16().unwrap(), 1);
    assert_eq!(r.read_u16().unwrap(), 2);
    r.finish().unwrap();

    // Empty slice normalizes to 0 ops
    let (z, zr) = read_batch_header(&[], 0x1122_3344_5566_7788).unwrap();
    assert_eq!(z, 0);
    assert_eq!(zr.remaining(), 0);

    // Truncated header
    assert_eq!(
        read_batch_header(&[1u8; 15], 0x1122_3344_5566_7788).unwrap_err(),
        NveModStatus::Codec
    );

    // Wrong schema hash -> SchemaMismatch
    assert_eq!(
        read_batch_header(w.as_slice(), 0x1122_3344_5566_7789).unwrap_err(),
        NveModStatus::SchemaMismatch
    );

    // Bad version / flags / reserved -> Codec
    for idx in [0usize, 1, 2, 3] {
        let mut mutated = w.as_slice().to_vec();
        mutated[idx] ^= 1;
        assert_eq!(
            read_batch_header(&mutated, 0x1122_3344_5566_7788).unwrap_err(),
            NveModStatus::Codec
        );
    }

    // Lying op_count (op_count * 2 > remaining) -> Codec
    let mut lying = w.as_slice().to_vec();
    lying[4..8].copy_from_slice(&3u32.to_le_bytes());
    assert_eq!(
        read_batch_header(&lying, 0x1122_3344_5566_7788).unwrap_err(),
        NveModStatus::Codec
    );

    // 0 ops with trailing bytes -> Codec
    let mut zero_trailing = w.as_slice().to_vec();
    zero_trailing[4..8].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        read_batch_header(&zero_trailing, 0x1122_3344_5566_7788).unwrap_err(),
        NveModStatus::Codec
    );
}

#[test]
fn reply_writer_and_table_inline_spill_and_adversarial_rejection() {
    // 1. Inline fast path
    let mut stack = [0u8; 256];
    let mut rw = BatchReplyWriter::new(&mut stack);
    rw.write_reply(1, |w| w.put_u32(42)).unwrap();
    rw.write_reply(2, |w| w.put_str("hello")).unwrap();
    let bytes = rw.finish().unwrap();

    let batch_gen = next_batch_gen();
    let other_gen = next_batch_gen();
    assert_ne!(batch_gen, 0);
    assert_ne!(batch_gen, other_gen);

    let table = BatchReplyTable::parse(bytes, batch_gen, 2).unwrap();
    let t0 = BatchReplyToken::new(0, batch_gen, 1, dec_u32);
    let t1 = BatchReplyToken::new(1, batch_gen, 2, dec_string);
    let t_stale = BatchReplyToken::new(0, other_gen, 1, dec_u32);
    let t_bad_op = BatchReplyToken::new(0, batch_gen, 99, dec_u32);

    assert_eq!(table.read(t0), Ok(42));
    assert_eq!(table.read(t1), Ok("hello".to_owned()));
    assert_eq!(table.read(t_stale), Err(BatchReadError::WrongBatch));
    assert_eq!(table.read(t_bad_op), Err(BatchReadError::Codec));

    // Expected reply count mismatch rejected
    assert_eq!(
        BatchReplyTable::parse(bytes, batch_gen, 1).unwrap_err(),
        NveModStatus::Codec
    );
    assert_eq!(
        BatchReplyTable::parse(bytes, batch_gen, 3).unwrap_err(),
        NveModStatus::Codec
    );

    // Owned roundtrip
    let owned = table.to_owned();
    assert_eq!(owned.read(t0), Ok(42));
    assert_eq!(owned.read(t1), Ok("hello".to_owned()));

    // 2. Offset spill (> 64 replies)
    let mut spill_stack = [0u8; 64];
    let mut rw2 = BatchReplyWriter::new(&mut spill_stack);
    for i in 0..80u32 {
        rw2.write_reply(1, |w| w.put_u32(i * 10)).unwrap();
    }
    let spill_bytes = rw2.finish().unwrap();
    let t_spill = BatchReplyTable::parse(spill_bytes, batch_gen, 80).unwrap();
    for i in 0..80u32 {
        let tok = BatchReplyToken::new(i, batch_gen, 1, dec_u32);
        assert_eq!(t_spill.read(tok), Ok(i * 10));
    }

    // 3. Adversarial trailer corruptions (bad off[0], non-monotonic, lying count, huge count)
    let mut bad = bytes.to_vec();
    let bad_len = bad.len();
    bad[bad_len - 4..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        BatchReplyTable::parse(&bad, batch_gen, u32::MAX).unwrap_err(),
        NveModStatus::Codec
    );

    let mut non_mono = ByteWriter::new();
    non_mono.write_u16(1);
    non_mono.write_u16(2);
    non_mono.write_u32(0); // off[0]
    non_mono.write_u32(1); // off[1] < off[0] + 2 -> invalid!
    non_mono.write_u32(4); // end_off
    non_mono.write_u32(2); // reply_count
    assert_eq!(
        BatchReplyTable::parse(non_mono.as_slice(), batch_gen, 2).unwrap_err(),
        NveModStatus::Codec
    );
}

#[test]
fn run_direct_batch_ffi_handles_unaligned_out_ptr_null_on_ok_and_mid_batch_panic() {
    // 1. Unaligned out_failed_op rejected without writing
    let unaligned = core::ptr::without_provenance_mut::<u32>(1);
    // SAFETY: `run_direct_batch_ffi` checks pointer alignment before ever writing `out_failed_op`.
    let rc =
        unsafe { run_direct_batch_ffi(true, core::ptr::null(), 0, unaligned, false, None, |_| 0) };
    assert_eq!(rc, NveModStatus::InvalidArg.as_i32());

    // 2. Null on_ok rejected BEFORE closure runs
    let mut failed_op = 77u32;
    let mut ran = false;
    // SAFETY: `failed_op` is a valid, aligned stack `u32`; `cmds_ptr` is null with len 0.
    let rc = unsafe {
        run_direct_batch_ffi(true, core::ptr::null(), 0, &mut failed_op, true, None, |_| {
            ran = true;
            0
        })
    };
    assert_eq!(rc, NveModStatus::InvalidArg.as_i32());
    assert_eq!(failed_op, NVE_DIRECT_BATCH_NO_OP_INDEX);
    assert!(!ran);

    // 3. Panic at op 3 reports failed_op == 3 + InternalError
    let mut failed_op = NVE_DIRECT_BATCH_NO_OP_INDEX;
    // SAFETY: `failed_op` is a valid, aligned stack `u32`; `cmds_ptr` is null with len 0.
    let rc = unsafe {
        run_direct_batch_ffi(
            true,
            core::ptr::null(),
            0,
            &mut failed_op,
            false,
            None,
            |_| {
                set_current_batch_op(3);
                panic!("boom at op 3");
            },
        )
    };
    assert_eq!(rc, NveModStatus::InternalError.as_i32());
    assert_eq!(failed_op, 3);
}

#[test]
fn reply_writer_latches_failed_on_write_and_finish_errors() {
    // 1. Failure inside `write_reply` latches `failed`: subsequent `write_reply` and `finish` fail.
    let mut stack = [0u8; 64];
    let mut rw = BatchReplyWriter::new(&mut stack);
    rw.write_reply(1, |w| w.put_u32(7)).unwrap();
    assert!(rw
        .write_reply(2, |w| {
            w.put_u32(99)?;
            Err(CodecError::BadBool(2))
        })
        .is_err());
    assert!(rw.write_reply(3, |w| w.put_u32(1)).is_err());
    assert!(rw.finish().is_err());
    assert!(rw.finish().is_err());

    // 2. Failure inside `finish` (payload fits <= 16 MiB, trailer pushes over 16 MiB) latches
    //    `failed` BEFORE `finished` so a second `finish()` still returns `Err`.
    let mut stack2 = [0u8; 64];
    let mut rw2 = BatchReplyWriter::new(&mut stack2);
    let near_cap = vec![0xAAu8; NVE_DIRECT_BATCH_MAX_BYTES - 2];
    rw2.write_reply(1, |w| w.put_raw(&near_cap)).unwrap();
    assert!(matches!(rw2.finish(), Err(CodecError::LenOverflow { .. })));
    assert!(rw2.finish().is_err());
    assert!(rw2.write_reply(2, |w| w.put_u32(1)).is_err());
}
