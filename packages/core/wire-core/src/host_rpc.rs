//! Canonical little-endian binary sub-protocol for forwarding remote host capability calls
//! (`ByteTransport`) and host push events (`DirectEventHub`) over `NvWireKind::Rpc` (`16`) and
//! `NvWireKind::Push` (`17`) frames during `nv pair` sessions.
//!
//! Zero `unsafe`, 100% `wasm32`-clean, and DoS-hardened with bounded payload lengths and trailing
//! byte rejection.

use nativeview_codec::{ByteReader, ByteWriter, NvCodec, NvDecode, NvEncode};

use crate::frame::{
    NvWireError, NvWireFrame, NvWireKind, DEFAULT_MAX_WIRE_FRAME_BYTES, MAX_WIRE_FRAME_BYTES,
};

/// Default maximum payload length carried inside a single [`HostRpcMsg`] (`DEFAULT_MAX_WIRE_FRAME_BYTES - 64`).
pub const MAX_HOST_RPC_PAYLOAD_BYTES: usize = DEFAULT_MAX_WIRE_FRAME_BYTES - 64;

/// Absolute maximum payload length accepted for a [`HostRpcMsg`] (`MAX_WIRE_FRAME_BYTES - 64`).
pub const ABSOLUTE_MAX_HOST_RPC_PAYLOAD_BYTES: usize = MAX_WIRE_FRAME_BYTES - 64;

/// 1-byte sub-protocol discriminator inside `NvWireKind::Rpc` / `NvWireKind::Push` payloads.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, NvCodec)]
pub enum HostRpcTag {
    /// Dev machine -> paired device: invoke `(service_id, method_id)` with `req` bytes.
    CallReq = 1,
    /// Paired device -> dev machine: complete `call_id` with `NvModStatus` (`i32`) + reply bytes.
    CallResp = 2,
    /// Dev machine -> paired device: cancel an in-flight async `call_id`.
    CallCancel = 3,
    /// Paired device -> dev machine: forward a host push event (`DirectEventHub`).
    EventPush = 4,
}

/// Decoded remote host-capability RPC / event message transported inside `NvWireFrame`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostRpcMsg {
    /// Tag `1`: `[1u8][call_id: u64 LE][service_id: u32 LE][method_id: u32 LE][req_len: u32 LE][req]`
    CallReq {
        /// Caller-assigned correlation identifier for matching the response or cancellation.
        call_id: u64,
        /// Target host capability service identifier.
        service_id: u32,
        /// Method identifier within `service_id`.
        method_id: u32,
        /// Encoded binary request payload.
        req: Vec<u8>,
    },
    /// Tag `2`: `[2u8][call_id: u64 LE][status: i32 LE][resp_len: u32 LE][payload]`
    CallResp {
        /// Correlation identifier matching the original [`Self::CallReq`].
        call_id: u64,
        /// Host `NvModStatus` result code (`0` for success).
        status: i32,
        /// Encoded binary response payload.
        payload: Vec<u8>,
    },
    /// Tag `3`: `[3u8][call_id: u64 LE]`
    CallCancel {
        /// Correlation identifier of the in-flight request to cancel.
        call_id: u64,
    },
    /// Tag `4`: `[4u8][service_id: u32 LE][event_id: u32 LE][flags: u32 LE][payload_len: u32 LE][payload]`
    EventPush {
        /// Originating host capability service identifier.
        service_id: u32,
        /// Event identifier within `service_id`.
        event_id: u32,
        /// Event flags bitmask.
        flags: u32,
        /// Encoded binary event payload.
        payload: Vec<u8>,
    },
}

impl HostRpcMsg {
    /// Returns the `NvWireKind` carrying this message (`Push` for `EventPush`, `Rpc` otherwise).
    #[must_use]
    #[inline]
    pub const fn wire_kind(&self) -> NvWireKind {
        if matches!(self, Self::EventPush { .. }) {
            NvWireKind::Push
        } else {
            NvWireKind::Rpc
        }
    }
}

fn check_payload_len(len: usize, max: usize) -> Result<u32, NvWireError> {
    let cap = max.min(ABSOLUTE_MAX_HOST_RPC_PAYLOAD_BYTES);
    if len > cap {
        return Err(NvWireError::FrameTooLarge { len, max: cap });
    }
    u32::try_from(len).map_err(|_| NvWireError::FrameTooLarge { len, max: cap })
}

/// Encodes one [`HostRpcMsg`] into its canonical little-endian binary payload.
pub fn encode_host_rpc_msg(msg: &HostRpcMsg) -> Result<Vec<u8>, NvWireError> {
    let mut w = ByteWriter::with_capacity(match msg {
        HostRpcMsg::CallReq { req, .. } => 21 + req.len(),
        HostRpcMsg::CallResp { payload, .. } => 17 + payload.len(),
        HostRpcMsg::CallCancel { .. } => 9,
        HostRpcMsg::EventPush { payload, .. } => 17 + payload.len(),
    });
    match msg {
        HostRpcMsg::CallReq {
            call_id,
            service_id,
            method_id,
            req,
        } => {
            let len = check_payload_len(req.len(), ABSOLUTE_MAX_HOST_RPC_PAYLOAD_BYTES)?;
            HostRpcTag::CallReq.encode(&mut w)?;
            w.write_u64(*call_id);
            w.write_u32(*service_id);
            w.write_u32(*method_id);
            w.write_u32(len);
            w.write_raw(req);
        }
        HostRpcMsg::CallResp {
            call_id,
            status,
            payload,
        } => {
            let len = check_payload_len(payload.len(), ABSOLUTE_MAX_HOST_RPC_PAYLOAD_BYTES)?;
            HostRpcTag::CallResp.encode(&mut w)?;
            w.write_u64(*call_id);
            w.write_i32(*status);
            w.write_u32(len);
            w.write_raw(payload);
        }
        HostRpcMsg::CallCancel { call_id } => {
            HostRpcTag::CallCancel.encode(&mut w)?;
            w.write_u64(*call_id);
        }
        HostRpcMsg::EventPush {
            service_id,
            event_id,
            flags,
            payload,
        } => {
            let len = check_payload_len(payload.len(), ABSOLUTE_MAX_HOST_RPC_PAYLOAD_BYTES)?;
            HostRpcTag::EventPush.encode(&mut w)?;
            w.write_u32(*service_id);
            w.write_u32(*event_id);
            w.write_u32(*flags);
            w.write_u32(len);
            w.write_raw(payload);
        }
    }
    Ok(w.into_bytes())
}

/// Encodes one [`HostRpcMsg`] directly into a complete wire-framed `NvWireFrame` v2 packet
/// (`NvWireKind::Push` for `EventPush`, `NvWireKind::Rpc` for call requests/replies/cancels).
pub fn encode_host_rpc_frame(msg: &HostRpcMsg, sequence: u32) -> Result<Vec<u8>, NvWireError> {
    let payload = encode_host_rpc_msg(msg)?;
    NvWireFrame::new(msg.wire_kind(), sequence, payload).encode()
}

/// Decodes one [`HostRpcMsg`] from raw `NvWireKind::Rpc` / `NvWireKind::Push` payload bytes,
/// enforcing `max_payload_bytes` and zero trailing bytes.
pub fn decode_host_rpc_msg(
    bytes: &[u8],
    max_payload_bytes: usize,
) -> Result<HostRpcMsg, NvWireError> {
    let cap = max_payload_bytes.min(ABSOLUTE_MAX_HOST_RPC_PAYLOAD_BYTES);
    let mut r = ByteReader::new(bytes);
    let tag = HostRpcTag::decode(&mut r)?;
    let msg = match tag {
        HostRpcTag::CallReq => {
            let call_id = r.read_u64()?;
            let service_id = r.read_u32()?;
            let method_id = r.read_u32()?;
            let len = r.read_u32()? as usize;
            if len > cap {
                return Err(NvWireError::FrameTooLarge { len, max: cap });
            }
            let req = r.read_exact(len)?.to_vec();
            HostRpcMsg::CallReq {
                call_id,
                service_id,
                method_id,
                req,
            }
        }
        HostRpcTag::CallResp => {
            let call_id = r.read_u64()?;
            let status = r.read_i32()?;
            let len = r.read_u32()? as usize;
            if len > cap {
                return Err(NvWireError::FrameTooLarge { len, max: cap });
            }
            let payload = r.read_exact(len)?.to_vec();
            HostRpcMsg::CallResp {
                call_id,
                status,
                payload,
            }
        }
        HostRpcTag::CallCancel => {
            let call_id = r.read_u64()?;
            HostRpcMsg::CallCancel { call_id }
        }
        HostRpcTag::EventPush => {
            let service_id = r.read_u32()?;
            let event_id = r.read_u32()?;
            let flags = r.read_u32()?;
            let len = r.read_u32()? as usize;
            if len > cap {
                return Err(NvWireError::FrameTooLarge { len, max: cap });
            }
            let payload = r.read_exact(len)?.to_vec();
            HostRpcMsg::EventPush {
                service_id,
                event_id,
                flags,
                payload,
            }
        }
    };
    r.finish()?;
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_rpc_round_trip_all_variants_including_32kib_payload() {
        let big_payload = vec![0xA5u8; 32 * 1024];
        let cases = [
            HostRpcMsg::CallReq {
                call_id: 0x0102_0304_0506_0708,
                service_id: 0xAABB_CCDD,
                method_id: 7,
                req: big_payload.clone(),
            },
            HostRpcMsg::CallResp {
                call_id: 42,
                status: -3,
                payload: b"permission denied".to_vec(),
            },
            HostRpcMsg::CallCancel { call_id: 99 },
            HostRpcMsg::EventPush {
                service_id: 0x1122_3344,
                event_id: 2,
                flags: 1,
                payload: vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12],
            },
        ];
        for msg in cases {
            let encoded = encode_host_rpc_msg(&msg).expect("encode host rpc msg");
            let decoded =
                decode_host_rpc_msg(&encoded, MAX_HOST_RPC_PAYLOAD_BYTES).expect("decode msg");
            assert_eq!(decoded, msg);

            let wire = encode_host_rpc_frame(&msg, 7).expect("encode wire frame");
            let frame = NvWireFrame::decode(&wire, DEFAULT_MAX_WIRE_FRAME_BYTES)
                .expect("decode wire frame");
            assert_eq!(frame.kind, msg.wire_kind());
            assert_eq!(
                decode_host_rpc_msg(&frame.payload, MAX_HOST_RPC_PAYLOAD_BYTES).unwrap(),
                msg
            );
        }
    }

    #[test]
    fn host_rpc_rejects_malformed_truncated_oversized_and_trailing_inputs() {
        assert!(decode_host_rpc_msg(&[], MAX_HOST_RPC_PAYLOAD_BYTES).is_err());
        assert!(decode_host_rpc_msg(&[0], MAX_HOST_RPC_PAYLOAD_BYTES).is_err());
        assert!(decode_host_rpc_msg(&[99, 1, 2, 3], MAX_HOST_RPC_PAYLOAD_BYTES).is_err());

        // Truncated CallCancel (8 bytes instead of 9).
        assert!(decode_host_rpc_msg(&[3, 1, 2, 3, 4, 5, 6, 7], MAX_HOST_RPC_PAYLOAD_BYTES).is_err());

        // Trailing garbage on CallCancel.
        let mut cancel = encode_host_rpc_msg(&HostRpcMsg::CallCancel { call_id: 5 }).unwrap();
        cancel.push(0xFF);
        assert!(matches!(
            decode_host_rpc_msg(&cancel, MAX_HOST_RPC_PAYLOAD_BYTES),
            Err(NvWireError::TrailingBytes(1))
        ));

        // Oversized payload cap enforcement.
        let req = encode_host_rpc_msg(&HostRpcMsg::CallReq {
            call_id: 1,
            service_id: 2,
            method_id: 3,
            req: vec![0u8; 256],
        })
        .unwrap();
        assert!(matches!(
            decode_host_rpc_msg(&req, 64),
            Err(NvWireError::FrameTooLarge { len: 256, max: 64 })
        ));
    }
}
