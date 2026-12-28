//! Zero-module-dependency paired-device host capability RPC & push-event driver.
//!
//! Consumes [`nativeview_wire::RpcLane`] on the `ReconnectingWireClient`'s single `current_thread`
//! Tokio runtime (zero extra threads) and drives one shared [`DirectWireDispatcher`]:
//! - Inbound `Tag=1` (`CallReq`) -> [`DirectWireDispatcher::call`] tagged `(epoch, call_id)`,
//!   replying `Tag=2` (`CallResp`).
//! - Inbound `Tag=3` (`CallCancel`) -> [`DirectWireDispatcher::cancel_call`]; disconnect / epoch
//!   change -> [`DirectWireDispatcher::cancel_group`]; shutdown -> [`DirectWireDispatcher::shutdown`].
//! - Outbound `Tag=4` (`EventPush`): [`DirectWireDispatcher::observe_events`] per connection epoch
//!   (replaying retained snapshots on connect), forwarded over `NvWireKind::Push`.

mod outbound;

use std::sync::Arc;

use nativeview_abi::{HostServiceId, InterfaceId, SurfaceToken};
use nativeview_wire::{
    HostRpcMsg, MAX_HOST_RPC_PAYLOAD_BYTES, NvWireKind, ReconnectingWireClient, RpcLaneEvent,
    decode_host_rpc_msg,
};

use self::outbound::OutboundFifo;
use crate::direct::{
    DirectCallId, DirectCallTag, DirectWireDispatchConfig, DirectWireDispatcher, DirectWireSink,
};

impl DirectWireSink for OutboundFifo {
    fn on_reply(&self, tag: DirectCallTag, status: i32, payload: &[u8]) {
        self.enqueue_call_resp(tag.group, tag.call_id.raw(), status, payload.to_vec());
    }

    fn on_event(
        &self,
        group: u64,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) {
        self.enqueue_event_push(group, service_id.0, event_id, flags, payload);
    }
}

/// Closes the outbound queue and shuts the dispatcher down, also when the driver task is aborted
/// at an `.await` point.
struct Teardown {
    dispatcher: Arc<DirectWireDispatcher>,
    outbound: Arc<OutboundFifo>,
}

impl Teardown {
    fn run(&self) {
        self.outbound.close();
        self.dispatcher.shutdown();
    }
}

impl Drop for Teardown {
    fn drop(&mut self) {
        self.run();
    }
}

fn on_frame(dispatcher: &DirectWireDispatcher, epoch: u64, payload: &[u8]) {
    let Ok(msg) = decode_host_rpc_msg(payload, MAX_HOST_RPC_PAYLOAD_BYTES) else {
        return;
    };
    match msg {
        HostRpcMsg::CallReq {
            call_id,
            service_id,
            method_id,
            req,
        } => dispatcher.call(
            DirectCallTag {
                group: epoch,
                call_id: DirectCallId(call_id),
            },
            InterfaceId(service_id),
            None,
            method_id,
            &req,
        ),
        HostRpcMsg::CallCancel { call_id } => {
            dispatcher.cancel_call(call_id);
        }
        HostRpcMsg::CallResp { .. } | HostRpcMsg::EventPush { .. } => {}
    }
}

/// RAII handle driving paired-device `Rpc | Push` forwarding for one [`ReconnectingWireClient`].
pub(crate) struct PairHostRpcBridge {
    teardown: Teardown,
    task: Option<tokio::task::JoinHandle<()>>,
    pump_task: Option<tokio::task::JoinHandle<()>>,
}

impl PairHostRpcBridge {
    /// Installs the lossless `Rpc | Push` host-service forwarder on `client` (if not already taken).
    pub(crate) fn attach(client: &ReconnectingWireClient, surface: SurfaceToken) -> Option<Self> {
        let mut lane = client.take_rpc_lane()?;
        let outbound = OutboundFifo::new();
        let dispatcher = Arc::new(DirectWireDispatcher::new(
            surface,
            Arc::clone(&outbound) as Arc<dyn DirectWireSink>,
            None,
            DirectWireDispatchConfig::new(MAX_HOST_RPC_PAYLOAD_BYTES),
        ));

        let pump_task = lane
            .runtime
            .spawn(Arc::clone(&outbound).pump(lane.sender.clone()));

        let cleanup = Teardown {
            dispatcher: Arc::clone(&dispatcher),
            outbound: Arc::clone(&outbound),
        };
        let task = lane.runtime.spawn(async move {
            let Teardown {
                dispatcher,
                outbound,
            } = &cleanup;
            let mut active_epoch: u64 = 0;
            while !dispatcher.is_stopped() {
                let Some(ev) = lane.events.recv().await else {
                    break;
                };
                if dispatcher.is_stopped() {
                    break;
                }
                match ev {
                    RpcLaneEvent::Connected { epoch } if epoch != active_epoch => {
                        if active_epoch != 0 {
                            outbound.drop_epoch(active_epoch);
                            dispatcher.cancel_group(active_epoch);
                        }
                        active_epoch = epoch;
                        dispatcher.observe_events(epoch);
                    }
                    RpcLaneEvent::Connected { .. } => {}
                    RpcLaneEvent::Disconnected { epoch } => {
                        dispatcher.stop_observing_events();
                        outbound.drop_epoch(epoch);
                        dispatcher.cancel_group(epoch);
                        if active_epoch == epoch {
                            active_epoch = 0;
                        }
                    }
                    RpcLaneEvent::Frame(frame) => {
                        if frame.kind == NvWireKind::Rpc && active_epoch != 0 {
                            on_frame(dispatcher, active_epoch, &frame.payload);
                        }
                    }
                }
            }
        });

        Some(Self {
            teardown: Teardown {
                dispatcher,
                outbound,
            },
            task: Some(task),
            pump_task: Some(pump_task),
        })
    }

    pub(crate) fn shutdown(&mut self) {
        self.teardown.run();
        if let Some(task) = self.task.take() {
            task.abort();
        }
        if let Some(pump) = self.pump_task.take() {
            pump.abort();
        }
    }
}

impl Drop for PairHostRpcBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}
