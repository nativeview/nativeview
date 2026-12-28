//! Binary `NV_DEVTOOLS` framing helpers for Slice 3 responses (`ReactivityGraph`, `A11yAudit`,
//! and `Timeline`) plus roundtrip tests.

use nativeview_abi::NodeId;
use nativeview_codec::{ByteReader, ByteWriter, CodecError, DEFAULT_MAX_BYTES};

use super::{DevToolsDecodeError, MAX_LIST, read_rect, write_rect};
use crate::devtools::diagnostics::{
    A11yAuditSnapshot, A11yIssueWire, A11yNodeWire, A11ySeverity, ActiveAnimationInfo,
    FlushDurationUs, FlushTraceWire, ReactiveDepRefWire, ReactiveEffectWire, ReactiveGraphWire,
    ReactiveMemoWire, ReactiveSignalWire, ReactiveSubRefWire, TimeControlState, TimelineMs,
    TimelineSnapshot,
};

pub(super) fn write_flush_trace(w: &mut ByteWriter, f: &FlushTraceWire) -> Result<(), CodecError> {
    w.write_u64(f.seq);
    w.write_u16(f.passes);
    w.write_u32(f.effects_run);
    w.write_bool(f.cycle_detected);
    w.write_u32(f.duration_us.raw());
    w.write_len_max(f.triggered_by.len(), MAX_LIST)?;
    for d in &f.triggered_by {
        w.write_u8(d.kind);
        w.write_u32(d.index);
    }
    w.write_len_max(f.ran_effects.len(), MAX_LIST)?;
    for &eid in &f.ran_effects {
        w.write_u32(eid);
    }
    Ok(())
}

pub(super) fn read_flush_trace(
    r: &mut ByteReader<'_>,
) -> Result<FlushTraceWire, DevToolsDecodeError> {
    let seq = r.read_u64()?;
    let passes = r.read_u16()?;
    let effects_run = r.read_u32()?;
    let cycle_detected = r.read_bool()?;
    let duration_us = FlushDurationUs(r.read_u32()?);
    let triggered_by = r.read_vec(MAX_LIST, 5, |r| {
        Ok(ReactiveDepRefWire {
            kind: r.read_u8()?,
            index: r.read_u32()?,
        })
    })?;
    let ran_effects = r.read_vec(MAX_LIST, 4, ByteReader::read_u32)?;
    Ok(FlushTraceWire {
        seq,
        passes,
        effects_run,
        cycle_detected,
        duration_us,
        triggered_by,
        ran_effects,
    })
}

pub(in crate::devtools) fn write_reactivity_graph(
    w: &mut ByteWriter,
    g: &ReactiveGraphWire,
) -> Result<(), CodecError> {
    w.write_len_max(g.signals.len(), MAX_LIST)?;
    for s in &g.signals {
        w.write_u8(s.kind);
        w.write_u32(s.index);
        w.write_u64(s.version);
        w.write_u32(s.owner_scope);
        w.write_len_max(s.subscribers.len(), MAX_LIST)?;
        for sub in &s.subscribers {
            w.write_bool(sub.is_memo);
            w.write_u32(sub.index);
        }
    }
    w.write_len_max(g.memos.len(), MAX_LIST)?;
    for m in &g.memos {
        w.write_u32(m.index);
        w.write_u8(m.state);
        w.write_u64(m.version);
        w.write_u32(m.owner_scope);
        w.write_len_max(m.deps.len(), MAX_LIST)?;
        for d in &m.deps {
            w.write_u8(d.kind);
            w.write_u32(d.index);
        }
        w.write_len_max(m.subscribers.len(), MAX_LIST)?;
        for sub in &m.subscribers {
            w.write_bool(sub.is_memo);
            w.write_u32(sub.index);
        }
    }
    w.write_len_max(g.effects.len(), MAX_LIST)?;
    for e in &g.effects {
        w.write_u32(e.index);
        w.write_u32(e.owner_scope);
        w.write_u32(e.scope_depth);
        w.write_bool(e.dirty);
        w.write_u32(e.run_count);
        w.write_opt(e.target_node, |w, id| {
            w.write_u32(id);
            Ok(())
        })?;
        w.write_len_max(e.deps.len(), MAX_LIST)?;
        for d in &e.deps {
            w.write_u8(d.kind);
            w.write_u32(d.index);
        }
    }
    w.write_len_max(g.flushes.len(), MAX_LIST)?;
    for f in &g.flushes {
        write_flush_trace(w, f)?;
    }
    w.write_u64(g.total_flushes);
    Ok(())
}

pub(in crate::devtools) fn read_reactivity_graph(
    r: &mut ByteReader<'_>,
) -> Result<ReactiveGraphWire, DevToolsDecodeError> {
    let signals = r.read_vec(MAX_LIST, 17, |r| {
        let kind = r.read_u8()?;
        let index = r.read_u32()?;
        let version = r.read_u64()?;
        let owner_scope = r.read_u32()?;
        let subscribers = r.read_vec(MAX_LIST, 5, |r| {
            Ok(ReactiveSubRefWire {
                is_memo: r.read_bool()?,
                index: r.read_u32()?,
            })
        })?;
        Ok(ReactiveSignalWire {
            kind,
            index,
            version,
            owner_scope,
            subscribers,
        })
    })?;
    let memos = r.read_vec(MAX_LIST, 17, |r| {
        let index = r.read_u32()?;
        let state = r.read_u8()?;
        let version = r.read_u64()?;
        let owner_scope = r.read_u32()?;
        let deps = r.read_vec(MAX_LIST, 5, |r| {
            Ok(ReactiveDepRefWire {
                kind: r.read_u8()?,
                index: r.read_u32()?,
            })
        })?;
        let subscribers = r.read_vec(MAX_LIST, 5, |r| {
            Ok(ReactiveSubRefWire {
                is_memo: r.read_bool()?,
                index: r.read_u32()?,
            })
        })?;
        Ok(ReactiveMemoWire {
            index,
            state,
            version,
            owner_scope,
            deps,
            subscribers,
        })
    })?;
    let effects = r.read_vec(MAX_LIST, 18, |r| {
        let index = r.read_u32()?;
        let owner_scope = r.read_u32()?;
        let scope_depth = r.read_u32()?;
        let dirty = r.read_bool()?;
        let run_count = r.read_u32()?;
        let target_node = r.read_opt(ByteReader::read_u32)?;
        let deps = r.read_vec(MAX_LIST, 5, |r| {
            Ok(ReactiveDepRefWire {
                kind: r.read_u8()?,
                index: r.read_u32()?,
            })
        })?;
        Ok(ReactiveEffectWire {
            index,
            owner_scope,
            scope_depth,
            dirty,
            run_count,
            target_node,
            deps,
        })
    })?;
    let flen = r.read_u32()? as usize;
    if flen > MAX_LIST {
        return Err(CodecError::LenOverflow {
            len: flen,
            max: MAX_LIST,
        }
        .into());
    }
    let mut flushes = Vec::with_capacity(flen.min(64));
    for _ in 0..flen {
        flushes.push(read_flush_trace(r)?);
    }
    let total_flushes = r.read_u64()?;
    Ok(ReactiveGraphWire {
        signals,
        memos,
        effects,
        flushes,
        total_flushes,
    })
}

pub(super) fn write_a11y_audit(
    w: &mut ByteWriter,
    a: &A11yAuditSnapshot,
) -> Result<(), CodecError> {
    w.write_len_max(a.nodes.len(), MAX_LIST)?;
    for n in &a.nodes {
        w.write_u32(n.node_id.raw());
        w.write_u16(n.depth);
        w.write_str_max(&n.role, DEFAULT_MAX_BYTES)?;
        w.write_str_max(&n.name, DEFAULT_MAX_BYTES)?;
        w.write_bool(n.focusable);
        w.write_bool(n.disabled);
        w.write_opt(n.level, |w, l| {
            w.write_u8(l);
            Ok(())
        })?;
        w.write_len_max(n.states.len(), MAX_LIST)?;
        for s in &n.states {
            w.write_str_max(s, DEFAULT_MAX_BYTES)?;
        }
        w.write_opt(n.rect, |w, r| {
            write_rect(w, r);
            Ok(())
        })?;
    }
    w.write_len_max(a.issues.len(), MAX_LIST)?;
    for i in &a.issues {
        w.write_u32(i.node_id.raw());
        w.write_u8(i.severity as u8);
        w.write_str_max(&i.code, DEFAULT_MAX_BYTES)?;
        w.write_str_max(&i.message, DEFAULT_MAX_BYTES)?;
    }
    w.write_u32(a.error_count);
    w.write_u32(a.warning_count);
    Ok(())
}

pub(super) fn read_a11y_audit(
    r: &mut ByteReader<'_>,
) -> Result<A11yAuditSnapshot, DevToolsDecodeError> {
    let nlen = r.read_u32()? as usize;
    if nlen > MAX_LIST {
        return Err(CodecError::LenOverflow {
            len: nlen,
            max: MAX_LIST,
        }
        .into());
    }
    let mut nodes = Vec::with_capacity(nlen.min(128));
    for _ in 0..nlen {
        let node_id = NodeId::from_raw_or_null(r.read_u32()?);
        let depth = r.read_u16()?;
        let role = r.read_string(DEFAULT_MAX_BYTES)?;
        let name = r.read_string(DEFAULT_MAX_BYTES)?;
        let focusable = r.read_bool()?;
        let disabled = r.read_bool()?;
        let level = r.read_opt(ByteReader::read_u8)?;
        let states = r.read_vec(MAX_LIST, 4, |r| r.read_string(DEFAULT_MAX_BYTES))?;
        let rect = if r.read_bool()? {
            Some(read_rect(r)?)
        } else {
            None
        };
        nodes.push(A11yNodeWire {
            node_id,
            depth,
            role,
            name,
            focusable,
            disabled,
            level,
            states,
            rect,
        });
    }
    let ilen = r.read_u32()? as usize;
    if ilen > MAX_LIST {
        return Err(CodecError::LenOverflow {
            len: ilen,
            max: MAX_LIST,
        }
        .into());
    }
    let mut issues = Vec::with_capacity(ilen.min(64));
    for _ in 0..ilen {
        let node_id = NodeId::from_raw_or_null(r.read_u32()?);
        let sev_raw = r.read_u8()?;
        let severity = A11ySeverity::try_from_u8(sev_raw)
            .ok_or(DevToolsDecodeError::UnknownVariant(sev_raw))?;
        let code = r.read_string(DEFAULT_MAX_BYTES)?;
        let message = r.read_string(DEFAULT_MAX_BYTES)?;
        issues.push(A11yIssueWire {
            node_id,
            severity,
            code,
            message,
        });
    }
    let error_count = r.read_u32()?;
    let warning_count = r.read_u32()?;
    Ok(A11yAuditSnapshot {
        nodes,
        issues,
        error_count,
        warning_count,
    })
}

pub(super) fn write_timeline(w: &mut ByteWriter, t: &TimelineSnapshot) -> Result<(), CodecError> {
    w.write_bool(t.time_control.paused);
    w.write_f32(t.time_control.time_scale);
    w.write_f64(t.time_control.elapsed_ms.raw());
    w.write_len_max(t.animations.len(), MAX_LIST)?;
    for a in &t.animations {
        w.write_u32(a.node_id.raw());
        w.write_str_max(&a.label, DEFAULT_MAX_BYTES)?;
        w.write_f32(a.progress);
        w.write_f32(a.current_value);
        w.write_f32(a.target_value);
        w.write_bool(a.settled);
    }
    w.write_len_max(t.flushes.len(), MAX_LIST)?;
    for f in &t.flushes {
        write_flush_trace(w, f)?;
    }
    Ok(())
}

pub(super) fn read_timeline(
    r: &mut ByteReader<'_>,
) -> Result<TimelineSnapshot, DevToolsDecodeError> {
    let time_control = TimeControlState {
        paused: r.read_bool()?,
        time_scale: r.read_f32()?,
        elapsed_ms: TimelineMs(r.read_f64()?),
    };
    let alen = r.read_u32()? as usize;
    if alen > MAX_LIST {
        return Err(CodecError::LenOverflow {
            len: alen,
            max: MAX_LIST,
        }
        .into());
    }
    let mut animations = Vec::with_capacity(alen.min(64));
    for _ in 0..alen {
        animations.push(ActiveAnimationInfo {
            node_id: NodeId::from_raw_or_null(r.read_u32()?),
            label: r.read_string(DEFAULT_MAX_BYTES)?,
            progress: r.read_f32()?,
            current_value: r.read_f32()?,
            target_value: r.read_f32()?,
            settled: r.read_bool()?,
        });
    }
    let flen = r.read_u32()? as usize;
    if flen > MAX_LIST {
        return Err(CodecError::LenOverflow {
            len: flen,
            max: MAX_LIST,
        }
        .into());
    }
    let mut flushes = Vec::with_capacity(flen.min(64));
    for _ in 0..flen {
        flushes.push(read_flush_trace(r)?);
    }
    Ok(TimelineSnapshot {
        time_control,
        animations,
        flushes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devtools::{DevToolsRequest, DevToolsResponse};

    #[test]
    fn slice3_requests_and_responses_roundtrip_binary() {
        let reqs = [
            DevToolsRequest::GetReactivityGraph,
            DevToolsRequest::GetA11yAudit,
            DevToolsRequest::GetTimeline,
            DevToolsRequest::SetTimeControl {
                paused: Some(true),
                time_scale: Some(0.25),
                step_ms: Some(16.67),
            },
        ];
        for req in reqs {
            let raw = req.to_bytes().expect("encode req");
            assert_eq!(DevToolsRequest::from_bytes(&raw).expect("decode req"), req);
        }

        let resps = [
            DevToolsResponse::ReactivityGraph(ReactiveGraphWire {
                signals: vec![ReactiveSignalWire {
                    kind: 0,
                    index: 1,
                    version: 3,
                    owner_scope: 0,
                    subscribers: vec![ReactiveSubRefWire {
                        is_memo: true,
                        index: 0,
                    }],
                }],
                memos: vec![ReactiveMemoWire {
                    index: 0,
                    state: 0,
                    version: 2,
                    owner_scope: 1,
                    deps: vec![ReactiveDepRefWire { kind: 0, index: 1 }],
                    subscribers: vec![ReactiveSubRefWire {
                        is_memo: false,
                        index: 2,
                    }],
                }],
                effects: vec![ReactiveEffectWire {
                    index: 2,
                    owner_scope: 1,
                    scope_depth: 1,
                    dirty: false,
                    run_count: 4,
                    target_node: Some(9),
                    deps: vec![ReactiveDepRefWire { kind: 3, index: 0 }],
                }],
                flushes: vec![FlushTraceWire {
                    seq: 1,
                    passes: 1,
                    effects_run: 1,
                    cycle_detected: false,
                    duration_us: FlushDurationUs(42),
                    triggered_by: vec![ReactiveDepRefWire { kind: 0, index: 1 }],
                    ran_effects: vec![2],
                }],
                total_flushes: 1,
            }),
            DevToolsResponse::A11yAudit(A11yAuditSnapshot {
                nodes: vec![A11yNodeWire {
                    node_id: NodeId::from_raw_or_null(3),
                    depth: 1,
                    role: "button".to_owned(),
                    name: "Save".to_owned(),
                    focusable: true,
                    disabled: false,
                    level: None,
                    states: vec!["pressed".to_owned()],
                    rect: None,
                }],
                issues: vec![A11yIssueWire {
                    node_id: NodeId::from_raw_or_null(4),
                    severity: A11ySeverity::Warning,
                    code: "SMALL_TOUCH_TARGET".to_owned(),
                    message: "target too small".to_owned(),
                }],
                error_count: 0,
                warning_count: 1,
            }),
            DevToolsResponse::Timeline(TimelineSnapshot {
                time_control: TimeControlState {
                    paused: true,
                    time_scale: 0.5,
                    elapsed_ms: TimelineMs(120.0),
                },
                animations: vec![ActiveAnimationInfo {
                    node_id: NodeId::from_raw_or_null(5),
                    label: "opacity".to_owned(),
                    progress: 0.4,
                    current_value: 0.4,
                    target_value: 1.0,
                    settled: false,
                }],
                flushes: Vec::new(),
            }),
        ];
        for resp in resps {
            let raw = resp.to_bytes().expect("encode resp");
            assert_eq!(
                DevToolsResponse::from_bytes(&raw).expect("decode resp"),
                resp
            );
        }
    }
}
