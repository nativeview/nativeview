use std::sync::Arc;

use crate::*;

#[test]
fn byte_transport_sync_async_blanket_impls_and_error_formatting() {
    struct EchoTransport;
    impl ByteTransport for EchoTransport {
        fn call_sync(
            &self,
            service_id: u32,
            method_id: u32,
            req: &[u8],
            on_reply: &mut dyn FnMut(&[u8]),
        ) -> Result<(), TransportError> {
            match (service_id, method_id) {
                (1, 1) => {
                    on_reply(req);
                    Ok(())
                }
                (1, 2) => Ok(()),
                (1, 3) => Err(TransportError::PermissionDenied),
                (1, 4) => {
                    on_reply(req);
                    on_reply(req);
                    Ok(())
                }
                _ => Err(TransportError::Unsupported),
            }
        }

        fn call_async(
            &self,
            service_id: u32,
            method_id: u32,
            req: &[u8],
            on_done: TransportDoneFn,
        ) {
            if service_id == 1 && method_id == 1 {
                on_done(Ok(req));
            } else {
                on_done(Err(TransportError::Status(-7)));
            }
        }
    }

    fn exercise_blanket_impl<B: ByteTransport>(t: &B) {
        // Exercises FnOnce capturing owned non-Copy state.
        let owned_prefix = String::from("val:");
        let labeled = call_sync_decode(t, 1, 1, &777u32.to_le_bytes(), move |reply| {
            let mut r = ByteReader::new(reply);
            let n = r.read_u32()?;
            r.finish()?;
            Ok(format!("{owned_prefix}{n}"))
        })
        .unwrap();
        assert_eq!(labeled, "val:777");

        // Empty sync reply (no on_reply call) decodes &[] cleanly.
        let empty = call_sync_decode(t, 1, 2, &[], |reply| Ok(reply.len())).unwrap();
        assert_eq!(empty, 0);

        // Transport error propagates cleanly.
        assert_eq!(
            call_sync_decode(t, 1, 3, &[], |_| Ok(())),
            Err(TransportError::PermissionDenied)
        );

        // Decode error propagates as TransportError::Codec.
        let decode_err = call_sync_decode(t, 1, 1, &[1, 2], |reply| {
            let mut r = ByteReader::new(reply);
            let n = r.read_u32()?;
            Ok(n)
        });
        assert!(matches!(
            decode_err,
            Err(TransportError::Codec(CodecError::Truncated {
                needed: 4,
                remaining: 2
            }))
        ));

        // Duplicate on_reply invocation MUST be rejected explicitly.
        let dup_err = call_sync_decode(t, 1, 4, &777u32.to_le_bytes(), |reply| {
            let mut r = ByteReader::new(reply);
            let n = r.read_u32()?;
            Ok(n)
        });
        assert!(matches!(dup_err, Err(TransportError::Internal(_))));

        // Async delivery through the same blanket impl.
        let (tx, rx) = std::sync::mpsc::channel();
        t.call_async(
            1,
            1,
            b"async-ok",
            Box::new(move |res| {
                tx.send(res.map(|b| b.to_vec())).unwrap();
            }),
        );
        assert_eq!(rx.recv().ok(), Some(Ok(b"async-ok".to_vec())));

        let (tx_err, rx_err) = std::sync::mpsc::channel();
        t.call_async(
            9,
            9,
            &[],
            Box::new(move |res| {
                tx_err.send(res.map(|b| b.to_vec())).unwrap();
            }),
        );
        assert_eq!(rx_err.recv().ok(), Some(Err(TransportError::Status(-7))));
    }

    let direct = EchoTransport;
    let direct_ref: &EchoTransport = &direct;
    let arc: Arc<EchoTransport> = Arc::new(EchoTransport);
    let boxed: Box<EchoTransport> = Box::new(EchoTransport);
    let arc_dyn: Arc<dyn ByteTransport> = Arc::new(EchoTransport);
    let boxed_dyn: Box<dyn ByteTransport> = Box::new(EchoTransport);

    // Genuinely exercises `impl ByteTransport for &T`, `Box<T>`, `Arc<T>` (both sized & dyn).
    exercise_blanket_impl(&direct);
    exercise_blanket_impl(&direct_ref);
    exercise_blanket_impl(&arc);
    exercise_blanket_impl(&boxed);
    exercise_blanket_impl(&arc_dyn);
    exercise_blanket_impl(&boxed_dyn);

    // TransportError Display + std::error::Error::source coverage.
    let codec_err = TransportError::from(CodecError::BadMagic);
    assert!(std::error::Error::source(&codec_err).is_some());
    assert!(codec_err.to_string().contains("magic"));
    let io_err = TransportError::from(std::io::Error::new(std::io::ErrorKind::NotFound, "gone"));
    assert!(matches!(io_err, TransportError::Io(_)));
    assert!(TransportError::BufferOverflow {
        needed: 64,
        capacity: 16
    }
    .to_string()
    .contains("64B"));
    assert!(TransportError::Status(-4).to_string().contains("-4"));
}
