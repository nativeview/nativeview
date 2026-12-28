//! What connected hosts report: that they are there, what they show, and what they could not show.

use std::time::Instant;

use super::super::session::{DevEvent, now_unix_ms};
use super::super::settle::is_native_ws_host_kind;
use super::super::ws::WsHubEvent;
use super::{DevCoordinator, PairHostEntry, WatchTrigger, WsHostEntry};
use crate::pair::PairDaemonEvent;

impl DevCoordinator {
    pub(crate) fn on_ws_event(&self, ev: WsHubEvent) {
        let log_ev = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            match ev {
                WsHubEvent::Connected { peer_id } => {
                    let init_gen = st.last_cycle.as_ref().map_or(0, |c| c.generation);
                    st.ws_hosts.insert(
                        peer_id,
                        WsHostEntry {
                            client_kind: "ws".to_owned(),
                            bundle_hash: String::new(),
                            last_acked_gen: init_gen,
                            last_ack_ok: true,
                            last_ack_ms: 0,
                            last_ack_detail: None,
                        },
                    );
                    Some(DevEvent::HostConnection {
                        ts_ms: now_unix_ms(),
                        host_kind: "ws".to_owned(),
                        host_id: format!("ws-{peer_id}"),
                        connected: true,
                    })
                }
                WsHubEvent::Hello {
                    peer_id,
                    client_kind,
                    bundle_hash,
                    reloaded_generation,
                } => {
                    if client_kind == "devtools" {
                        st.ws_hosts.remove(&peer_id);
                        st.devtools_peers.insert(peer_id);
                        None
                    } else {
                        let mut acked_gen = reloaded_generation;
                        let cycle_info = st
                            .last_cycle
                            .as_ref()
                            .map(|c| (c.seq, c.generation, c.web_bundle_hash.clone()));
                        if let Some((_, cur_gen, ref web_hash)) = cycle_info {
                            let hash_matches = !bundle_hash.is_empty()
                                && web_hash.as_deref() == Some(bundle_hash.as_str());
                            if hash_matches && acked_gen < cur_gen {
                                acked_gen = cur_gen;
                            }
                            if !is_native_ws_host_kind(&client_kind) {
                                let mut satisfied = Vec::new();
                                for (&g, (cnt, _)) in st.pending_web_reloads.iter_mut() {
                                    if acked_gen >= g {
                                        *cnt = cnt.saturating_sub(1);
                                        if *cnt == 0 {
                                            satisfied.push(g);
                                        }
                                    }
                                }
                                for g in satisfied {
                                    st.pending_web_reloads.remove(&g);
                                }
                                if reloaded_generation == 0
                                    && st.pending_web_reloads.is_empty()
                                    && (hash_matches || web_hash.is_none())
                                {
                                    acked_gen = acked_gen.max(cur_gen);
                                }
                            } else if reloaded_generation == 0 {
                                acked_gen = acked_gen.max(cur_gen);
                            }
                        }
                        let entry = st.ws_hosts.entry(peer_id).or_insert_with(|| WsHostEntry {
                            client_kind: client_kind.clone(),
                            bundle_hash: bundle_hash.clone(),
                            last_acked_gen: acked_gen,
                            last_ack_ok: true,
                            last_ack_ms: 0,
                            last_ack_detail: None,
                        });
                        entry.client_kind = client_kind.clone();
                        entry.bundle_hash = bundle_hash;
                        if acked_gen >= entry.last_acked_gen {
                            entry.last_acked_gen = acked_gen;
                            entry.last_ack_ok = true;
                            entry.last_ack_detail = None;
                        }
                        (acked_gen > 0).then(|| DevEvent::HostAck {
                            ts_ms: now_unix_ms(),
                            seq: cycle_info.map_or(0, |(s, _, _)| s),
                            generation: acked_gen,
                            host_kind: client_kind,
                            host_id: format!("ws-{peer_id}"),
                            ok: true,
                            applied: true,
                            applied_ms: 0,
                            detail: None,
                        })
                    }
                }
                WsHubEvent::ReloadAck {
                    peer_id,
                    generation,
                    ok,
                    applied,
                    applied_ms,
                    detail,
                } => {
                    let eff_gen = if generation == 0 {
                        st.last_cycle.as_ref().map_or(0, |c| c.generation)
                    } else {
                        generation
                    };
                    let host_kind = if let Some(entry) = st.ws_hosts.get_mut(&peer_id) {
                        if eff_gen >= entry.last_acked_gen {
                            entry.last_acked_gen = eff_gen;
                            entry.last_ack_ok = ok;
                            entry.last_ack_ms = applied_ms;
                            entry.last_ack_detail = (!detail.is_empty()).then_some(detail.clone());
                        }
                        entry.client_kind.clone()
                    } else {
                        "ws".to_owned()
                    };
                    Some(DevEvent::HostAck {
                        ts_ms: now_unix_ms(),
                        seq: st.last_cycle.as_ref().map_or(0, |c| c.seq),
                        generation: eff_gen,
                        host_kind,
                        host_id: format!("ws-{peer_id}"),
                        ok,
                        applied,
                        applied_ms,
                        detail: (!detail.is_empty()).then_some(detail),
                    })
                }
                WsHubEvent::DebugRequest {
                    peer_id,
                    req_id,
                    payload,
                    is_local,
                } => {
                    if st.devtools_peers.contains(&peer_id) {
                        let target = crate::debug::rpc::select_ws_peer(&st, None);
                        self.debug_rpc.answer_devtools_peer(
                            self.trigger_tx.clone(),
                            peer_id,
                            target,
                            req_id,
                            payload,
                            is_local,
                        );
                    } else {
                        self.debug_rpc.answer_host(
                            self.trigger_tx.clone(),
                            peer_id,
                            req_id,
                            payload,
                            is_local,
                        );
                    }
                    None
                }
                WsHubEvent::NeedsBuild { refused, why } => {
                    let _ = self
                        .trigger_tx
                        .send(WatchTrigger::HostNeedsBuild { refused, why });
                    None
                }
                WsHubEvent::DebugResponse { req_id, payload } => {
                    self.debug_rpc.deliver_response(req_id, payload);
                    None
                }
                WsHubEvent::Disconnected { peer_id } => {
                    self.debug_rpc.host_left(peer_id, &self.trigger_tx);
                    if st.devtools_peers.remove(&peer_id) {
                        return;
                    }
                    st.ws_hosts.remove(&peer_id).map(|removed| {
                        let cycle_info = st.last_cycle.as_ref().map(|c| (c.ok, c.generation, c.tier == "tier2"));
                        if let Some((true, cur_gen, is_tier2)) = cycle_info
                            && removed.last_acked_gen < cur_gen
                        {
                            if !is_native_ws_host_kind(&removed.client_kind) && is_tier2 {
                                let entry = st.pending_web_reloads.entry(cur_gen).or_insert((0, Instant::now()));
                                entry.0 += 1;
                            } else {
                                st.host_disconnect_err = Some((
                                    cur_gen,
                                    format!("{} host (ws-{peer_id}) disconnected before acking generation {cur_gen}", removed.client_kind),
                                ));
                            }
                        }
                        DevEvent::HostConnection {
                            ts_ms: now_unix_ms(),
                            host_kind: removed.client_kind,
                            host_id: format!("ws-{peer_id}"),
                            connected: false,
                        }
                    })
                }
            }
        };
        if let Some(ev) = log_ev {
            self.files.append_event(&ev);
        }
        self.cv.notify_all();
    }

    pub(crate) fn on_pair_event(&self, ev: PairDaemonEvent) {
        let log_ev = {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            match ev {
                PairDaemonEvent::PeerConnected { session_id } => {
                    st.pair_hosts.insert(
                        session_id,
                        PairHostEntry { last_acked_seq: 0, last_ack_status: 0, last_acked_gen: 0, last_ack_ms: 0 },
                    );
                    Some(DevEvent::HostConnection {
                        ts_ms: now_unix_ms(),
                        host_kind: "pair".to_owned(),
                        host_id: format!("pair-{session_id}"),
                        connected: true,
                    })
                }
                PairDaemonEvent::PeerDisconnected { session_id } => {
                    st.pair_hosts.remove(&session_id).map(|removed| {
                        if let Some(ref cycle) = st.last_cycle
                            && cycle.ok
                            && (!cycle.pair_done
                                || cycle.pair_target_wire_seq.is_some_and(|t| removed.last_acked_seq < t))
                        {
                            let detail = match cycle.pair_target_wire_seq {
                                Some(t) => format!("paired peer-{session_id} disconnected before acking wire seq {t}"),
                                None => format!("paired peer-{session_id} disconnected during generation {}", cycle.generation),
                            };
                            st.host_disconnect_err = Some((cycle.generation, detail));
                        }
                        DevEvent::HostConnection {
                            ts_ms: now_unix_ms(),
                            host_kind: "pair".to_owned(),
                            host_id: format!("pair-{session_id}"),
                            connected: false,
                        }
                    })
                }
                PairDaemonEvent::ReloadApplied { generation, wire_seq } => {
                    if let Some(ref mut cycle) = st.last_cycle
                        && cycle.generation == generation
                    {
                        cycle.pair_done = true;
                        cycle.pair_target_wire_seq = wire_seq;
                    }
                    None
                }
                PairDaemonEvent::NeedsBuild { refused, why } => {
                    let _ = self.trigger_tx.send(WatchTrigger::HostNeedsBuild { refused, why });
                    None
                }
                PairDaemonEvent::ReloadFailed { generation, error } => {
                    let seq = st.last_cycle.as_ref().map_or(0, |c| c.seq);
                    if let Some(ref mut cycle) = st.last_cycle
                        && cycle.generation == generation
                    {
                        cycle.pair_done = true;
                        cycle.pair_error = Some(error.clone());
                    }
                    Some(DevEvent::HostAck {
                        ts_ms: now_unix_ms(),
                        seq,
                        generation,
                        host_kind: "pair".to_owned(),
                        host_id: "pair-server".to_owned(),
                        ok: false,
                        applied: false,
                        applied_ms: 0,
                        detail: Some(error),
                    })
                }
                PairDaemonEvent::PeerFrameAck { session_id, acked_seq, status } => {
                    let cycle_meta = st.last_cycle.as_ref().map(|c| {
                        (c.seq, c.generation, c.pair_target_wire_seq, c.built_at.elapsed().as_millis() as u64)
                    });
                    let entry = st.pair_hosts.entry(session_id).or_insert(PairHostEntry {
                        last_acked_seq: 0,
                        last_ack_status: 0,
                        last_acked_gen: 0,
                        last_ack_ms: 0,
                    });
                    let prev_seq = entry.last_acked_seq;
                    if acked_seq >= entry.last_acked_seq {
                        entry.last_acked_seq = acked_seq;
                        entry.last_ack_status = status;
                    }
                    let ok = status == nativeview_wire::FRAME_ACK_STATUS_APPLIED;
                    let (seq, generation, target_seq, applied_ms) = cycle_meta.unwrap_or((0, 0, None, 0));
                    let newly_satisfied = target_seq.is_some_and(|t| acked_seq >= t && prev_seq < t);
                    if newly_satisfied {
                        entry.last_acked_gen = generation;
                        entry.last_ack_ms = applied_ms;
                    }
                    (!ok || newly_satisfied).then(|| DevEvent::HostAck {
                        ts_ms: now_unix_ms(),
                        seq,
                        generation,
                        host_kind: "pair".to_owned(),
                        host_id: format!("pair-{session_id}"),
                        ok,
                        applied: ok,
                        applied_ms,
                        detail: (!ok).then(|| format!("paired client decode error on wire seq {acked_seq}")),
                    })
                }
            }
        };
        if let Some(ev) = log_ev {
            self.files.append_event(&ev);
        }
        self.cv.notify_all();
    }
}
