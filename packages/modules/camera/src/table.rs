//! `#[derive(NveTable)]` schema for [`CameraPreviewTable`] (`nve.camera.preview`) — zero
//! dependency on `nve-tables` or backends.

use nve_abi::EventEnum;
use nve_codec::ByteReader;
use nve_store::{NodeId, NveTable, Str, Transaction, WordEnum};

use crate::types::CameraFacing;

/// Typed events emitted back from camera preview hosts.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum)]
pub enum CameraPreviewEvent {
    Ready = 0,
    Frame = 1,
    PhotoCaptured = 2,
    Error = 3,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum CameraTorch {
    #[default]
    Off = 0,
    On = 1,
    Auto = 2,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum CameraStabilization {
    #[default]
    Off = 0,
    Standard = 1,
    Cinematic = 2,
}

/// Camera preview surface table (`nve.camera.preview`).
#[derive(NveTable)]
#[nve_table(
    name = "nve.camera.preview",
    storage = "sparse",
    flags = "publish",
    events = CameraPreviewEvent
)]
pub struct CameraPreviewTable {
    #[effect(realize)]
    pub device_id: Str,
    #[effect(realize, paint)]
    #[default(CameraFacing::Back)]
    pub facing: CameraFacing,
    #[effect(realize, paint)]
    pub torch: CameraTorch,
    #[effect(realize, paint)]
    pub stabilization: CameraStabilization,
    #[effect(realize, paint)]
    pub hdr: bool,
    #[effect(realize, paint)]
    pub enable_frame_processor: bool,
    #[effect(realize, paint)]
    pub audio: bool,
    #[effect(realize, paint)]
    #[default(true)]
    pub active: bool,
    #[effect(realize, paint)]
    #[default(30u16)]
    pub fps: u16,
    #[effect(paint)]
    #[default(1.0)]
    pub zoom: f32,
}

/// Typed imperative commands dispatched on [`CameraPreviewTable`].
#[derive(Debug, Clone, PartialEq)]
pub enum CameraPreviewCommand {
    SwitchFacing(CameraFacing),
    SetTorch(CameraTorch),
    SetZoom(f32),
    FocusPoint { x: f32, y: f32 },
    CapturePhoto { quality: u8, flash: u8 },
    StartRecording { output_path: String },
    StopRecording,
}

impl CameraPreviewCommand {
    pub const OP_SWITCH_FACING: u32 = 1;
    pub const OP_SET_TORCH: u32 = 2;
    pub const OP_SET_ZOOM: u32 = 3;
    pub const OP_FOCUS_POINT: u32 = 4;
    pub const OP_CAPTURE_PHOTO: u32 = 5;
    pub const OP_START_RECORDING: u32 = 6;
    pub const OP_STOP_RECORDING: u32 = 7;

    pub fn dispatch(&self, tx: &mut Transaction<'_>, node: NodeId) {
        match self {
            Self::SwitchFacing(facing) => {
                tx.command::<CameraPreviewTable>(node, Self::OP_SWITCH_FACING, &[*facing as u8]);
            }
            Self::SetTorch(torch) => {
                tx.command::<CameraPreviewTable>(node, Self::OP_SET_TORCH, &[*torch as u8]);
            }
            Self::SetZoom(zoom) => {
                tx.command::<CameraPreviewTable>(node, Self::OP_SET_ZOOM, &zoom.to_le_bytes());
            }
            Self::FocusPoint { x, y } => {
                let mut buf = [0u8; 8];
                buf[..4].copy_from_slice(&x.to_le_bytes());
                buf[4..].copy_from_slice(&y.to_le_bytes());
                tx.command::<CameraPreviewTable>(node, Self::OP_FOCUS_POINT, &buf);
            }
            Self::CapturePhoto { quality, flash } => {
                tx.command::<CameraPreviewTable>(node, Self::OP_CAPTURE_PHOTO, &[*quality, *flash]);
            }
            Self::StartRecording { output_path } => {
                tx.command::<CameraPreviewTable>(
                    node,
                    Self::OP_START_RECORDING,
                    output_path.as_bytes(),
                );
            }
            Self::StopRecording => {
                tx.command::<CameraPreviewTable>(node, Self::OP_STOP_RECORDING, &[]);
            }
        }
    }

    pub fn decode(op: u32, payload: &[u8]) -> Option<Self> {
        if op == Self::OP_START_RECORDING {
            return std::str::from_utf8(payload)
                .ok()
                .map(|s| Self::StartRecording {
                    output_path: s.to_owned(),
                });
        }
        let mut r = ByteReader::new(payload);
        let cmd = match op {
            Self::OP_SWITCH_FACING => {
                Self::SwitchFacing(CameraFacing::from_preview_u8(r.read_u8().ok()?)?)
            }
            Self::OP_SET_TORCH => {
                Self::SetTorch(CameraTorch::try_from_word(u32::from(r.read_u8().ok()?))?)
            }
            Self::OP_SET_ZOOM => {
                let z = r.read_f32_raw().ok()?;
                if !(z.is_finite() && z > 0.0) {
                    return None;
                }
                Self::SetZoom(z)
            }
            Self::OP_FOCUS_POINT => {
                let x = r.read_f32_raw().ok()?;
                let y = r.read_f32_raw().ok()?;
                if !(x.is_finite()
                    && y.is_finite()
                    && (0.0..=1.0).contains(&x)
                    && (0.0..=1.0).contains(&y))
                {
                    return None;
                }
                Self::FocusPoint { x, y }
            }
            Self::OP_CAPTURE_PHOTO => {
                let quality = r.read_u8().ok()?;
                let flash = r.read_u8().ok()?;
                if quality > 100 || flash > 2 {
                    return None;
                }
                Self::CapturePhoto { quality, flash }
            }
            Self::OP_STOP_RECORDING => Self::StopRecording,
            _ => return None,
        };
        r.finish().ok()?;
        Some(cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::{ChangeSet, NodeId, NodeStore};

    #[test]
    fn camera_preview_table_defaults_and_writes() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<CameraPreviewTable>(n)
            .device_id("cam-0")
            .facing(CameraFacing::Front)
            .torch(CameraTorch::On)
            .zoom(2.5)
            .fps(60);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let row = store.try_row::<CameraPreviewTable>(n).unwrap();
        assert_eq!(row.device_id(), "cam-0");
        assert_eq!(row.facing(), CameraFacing::Front);
        assert_eq!(row.torch(), CameraTorch::On);
        assert_eq!(row.zoom(), 2.5);
        assert_eq!(row.fps(), 60);
        assert!(row.active());
        assert_ne!(
            CameraPreviewTable::DESC.events_word,
            nve_abi::table::NO_VAL_WORD
        );
        assert_eq!(CameraPreviewEvent::Ready.event_id().raw(), 0);
        assert_eq!(CameraPreviewEvent::Frame.event_id().raw(), 1);
        assert_eq!(CameraPreviewEvent::PhotoCaptured.event_id().raw(), 2);
        assert_eq!(CameraPreviewEvent::Error.event_id().raw(), 3);
    }

    #[test]
    fn camera_preview_commands_roundtrip_and_validate() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let expected = [
            CameraPreviewCommand::SwitchFacing(CameraFacing::External),
            CameraPreviewCommand::SetTorch(CameraTorch::Auto),
            CameraPreviewCommand::SetZoom(3.25),
            CameraPreviewCommand::FocusPoint { x: 0.25, y: 0.75 },
            CameraPreviewCommand::CapturePhoto {
                quality: 85,
                flash: 2,
            },
            CameraPreviewCommand::StartRecording {
                output_path: "/tmp/cam.mp4".into(),
            },
            CameraPreviewCommand::StopRecording,
        ];
        for cmd in &expected {
            cmd.dispatch(&mut tx, n);
        }
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        assert_eq!(changes.commands.len(), expected.len());
        for (i, want) in expected.iter().enumerate() {
            let c = &changes.commands[i];
            assert_eq!(
                CameraPreviewCommand::decode(c.op, changes.command_payload(c)).as_ref(),
                Some(want)
            );
        }
        // Invalid payloads rejected.
        assert_eq!(
            CameraPreviewCommand::decode(CameraPreviewCommand::OP_SWITCH_FACING, &[0]),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(CameraPreviewCommand::OP_SET_TORCH, &[3]),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(
                CameraPreviewCommand::OP_SET_ZOOM,
                &0.0f32.to_le_bytes()
            ),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(
                CameraPreviewCommand::OP_SET_ZOOM,
                &f32::NAN.to_le_bytes()
            ),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(
                CameraPreviewCommand::OP_FOCUS_POINT,
                &[&1.5f32.to_le_bytes()[..], &0.5f32.to_le_bytes()[..]].concat()
            ),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(CameraPreviewCommand::OP_CAPTURE_PHOTO, &[101, 0]),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(CameraPreviewCommand::OP_CAPTURE_PHOTO, &[80, 3]),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(CameraPreviewCommand::OP_START_RECORDING, &[0xFF, 0xFE]),
            None
        );
        assert_eq!(
            CameraPreviewCommand::decode(CameraPreviewCommand::OP_STOP_RECORDING, &[1]),
            None
        );
        assert_eq!(CameraPreviewCommand::decode(99, &[]), None);
    }
}
