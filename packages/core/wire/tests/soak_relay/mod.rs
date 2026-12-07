//! Reusable local UDP & TCP fault-injection relays for `nativeview-wire` soak tests.
//!
//! Zero external deps; deterministic PRNG backed strictly by `xxh64`.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use nativeview_abi::Xxh64Hasher;
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::task::{AbortHandle, JoinSet};

/// Deterministic PRNG backed purely by `xxh64` (zero external deps).
struct Xxh64Prng {
    seed: u64,
    counter: AtomicU64,
}

impl Xxh64Prng {
    fn new(seed: u64) -> Self {
        Self {
            seed,
            counter: AtomicU64::new(1),
        }
    }

    fn next_u64(&self) -> u64 {
        let idx = self.counter.fetch_add(1, Ordering::Relaxed);
        let mut h = Xxh64Hasher::new(self.seed);
        h.update_u64(idx);
        h.digest()
    }

    fn next_bps(&self) -> u32 {
        (self.next_u64() % 10_000) as u32
    }

    fn next_range_ms(&self, min_ms: u32, max_ms: u32) -> u64 {
        if max_ms <= min_ms {
            return u64::from(min_ms);
        }
        let span = u64::from(max_ms - min_ms + 1);
        u64::from(min_ms) + (self.next_u64() % span)
    }
}

#[derive(Clone, Copy)]
pub struct UdpFaultConfig {
    pub seed: u64,
    pub c2s_drop_bps: u32,
    pub s2c_drop_bps: u32,
    pub burst_every_n: u32,
    pub burst_len: u32,
    pub min_jitter_ms: u32,
    pub max_jitter_ms: u32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RelayStats {
    pub c2s_forwarded: u64,
    pub c2s_dropped: u64,
    pub s2c_forwarded: u64,
    pub s2c_dropped: u64,
    pub burst_drops: u64,
    pub reordered_packets: u64,
    pub nat_rebinds: u64,
}

struct RelayControl {
    c2s_prng: Xxh64Prng,
    s2c_prng: Xxh64Prng,
    blackhole: AtomicBool,
    c2s_drop_bps: AtomicU32,
    s2c_drop_bps: AtomicU32,
    burst_every_n: AtomicU32,
    burst_len: AtomicU32,
    min_jitter_ms: AtomicU32,
    max_jitter_ms: AtomicU32,
    c2s_seen: AtomicU64,
    s2c_seen: AtomicU64,
    c2s_burst_rem: AtomicU32,
    s2c_burst_rem: AtomicU32,
    c2s_forwarded: AtomicU64,
    c2s_dropped: AtomicU64,
    s2c_forwarded: AtomicU64,
    s2c_dropped: AtomicU64,
    burst_drops: AtomicU64,
    reordered_packets: AtomicU64,
    nat_rebinds: AtomicU64,
    c2s_max_sent_seq: AtomicU64,
    s2c_max_sent_seq: AtomicU64,
}

impl RelayControl {
    fn new(cfg: UdpFaultConfig) -> Self {
        Self {
            c2s_prng: Xxh64Prng::new(cfg.seed),
            s2c_prng: Xxh64Prng::new(cfg.seed ^ 0x9E37_79B9_7F4A_7C15),
            blackhole: AtomicBool::new(false),
            c2s_drop_bps: AtomicU32::new(cfg.c2s_drop_bps),
            s2c_drop_bps: AtomicU32::new(cfg.s2c_drop_bps),
            burst_every_n: AtomicU32::new(cfg.burst_every_n),
            burst_len: AtomicU32::new(cfg.burst_len),
            min_jitter_ms: AtomicU32::new(cfg.min_jitter_ms),
            max_jitter_ms: AtomicU32::new(cfg.max_jitter_ms),
            c2s_seen: AtomicU64::new(0),
            s2c_seen: AtomicU64::new(0),
            c2s_burst_rem: AtomicU32::new(0),
            s2c_burst_rem: AtomicU32::new(0),
            c2s_forwarded: AtomicU64::new(0),
            c2s_dropped: AtomicU64::new(0),
            s2c_forwarded: AtomicU64::new(0),
            s2c_dropped: AtomicU64::new(0),
            burst_drops: AtomicU64::new(0),
            reordered_packets: AtomicU64::new(0),
            nat_rebinds: AtomicU64::new(0),
            c2s_max_sent_seq: AtomicU64::new(0),
            s2c_max_sent_seq: AtomicU64::new(0),
        }
    }

    fn decide(&self, c2s: bool) -> Option<(u64, u64)> {
        let (prng, seen, drop_bps, burst_rem, dropped_ctr) = if c2s {
            (
                &self.c2s_prng,
                &self.c2s_seen,
                &self.c2s_drop_bps,
                &self.c2s_burst_rem,
                &self.c2s_dropped,
            )
        } else {
            (
                &self.s2c_prng,
                &self.s2c_seen,
                &self.s2c_drop_bps,
                &self.s2c_burst_rem,
                &self.s2c_dropped,
            )
        };
        if self.blackhole.load(Ordering::Acquire) {
            dropped_ctr.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let seq = seen.fetch_add(1, Ordering::Relaxed) + 1;
        let rem = burst_rem.load(Ordering::Relaxed);
        if rem > 0 {
            burst_rem.fetch_sub(1, Ordering::Relaxed);
            dropped_ctr.fetch_add(1, Ordering::Relaxed);
            self.burst_drops.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let every = u64::from(self.burst_every_n.load(Ordering::Relaxed));
        let blen = self.burst_len.load(Ordering::Relaxed);
        if every > 0 && blen > 0 && seq % every == 0 {
            burst_rem.store(blen.saturating_sub(1), Ordering::Relaxed);
            dropped_ctr.fetch_add(1, Ordering::Relaxed);
            self.burst_drops.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let bps = drop_bps.load(Ordering::Relaxed);
        if bps > 0 && prng.next_bps() < bps {
            dropped_ctr.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let delay = prng.next_range_ms(
            self.min_jitter_ms.load(Ordering::Relaxed),
            self.max_jitter_ms.load(Ordering::Relaxed),
        );
        Some((seq, delay))
    }

    fn record_sent(&self, c2s: bool, seq: u64) {
        let (fwd, max_seq) = if c2s {
            (&self.c2s_forwarded, &self.c2s_max_sent_seq)
        } else {
            (&self.s2c_forwarded, &self.s2c_max_sent_seq)
        };
        fwd.fetch_add(1, Ordering::Relaxed);
        let prev = max_seq.fetch_max(seq, Ordering::Relaxed);
        if seq < prev {
            self.reordered_packets.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn snapshot(&self) -> RelayStats {
        RelayStats {
            c2s_forwarded: self.c2s_forwarded.load(Ordering::Relaxed),
            c2s_dropped: self.c2s_dropped.load(Ordering::Relaxed),
            s2c_forwarded: self.s2c_forwarded.load(Ordering::Relaxed),
            s2c_dropped: self.s2c_dropped.load(Ordering::Relaxed),
            burst_drops: self.burst_drops.load(Ordering::Relaxed),
            reordered_packets: self.reordered_packets.load(Ordering::Relaxed),
            nat_rebinds: self.nat_rebinds.load(Ordering::Relaxed),
        }
    }
}

/// Real local `tokio::net::UdpSocket` fault-injection proxy with loss, burst drops,
/// out-of-order jitter, hard blackhole toggle, and live NAT source-port rebinding.
pub struct UdpFaultRelay {
    listen_addr: SocketAddr,
    client_sock: Arc<UdpSocket>,
    upstream_sock: Arc<RwLock<Arc<UdpSocket>>>,
    client_addr: Arc<Mutex<Option<SocketAddr>>>,
    control: Arc<RelayControl>,
    delayed_tasks: Arc<Mutex<JoinSet<()>>>,
    c2s_task: AbortHandle,
    s2c_task: Mutex<AbortHandle>,
}

impl UdpFaultRelay {
    pub async fn start(server_addr: SocketAddr, cfg: UdpFaultConfig) -> Self {
        let client_sock = Arc::new(UdpSocket::bind("127.0.0.1:0").await.expect("bind relay client"));
        let listen_addr = client_sock.local_addr().expect("relay listen addr");
        let upstream_init = Arc::new(UdpSocket::bind("127.0.0.1:0").await.expect("bind upstream"));
        let upstream_sock = Arc::new(RwLock::new(Arc::clone(&upstream_init)));
        let client_addr: Arc<Mutex<Option<SocketAddr>>> = Arc::new(Mutex::new(None));
        let control = Arc::new(RelayControl::new(cfg));
        let delayed_tasks: Arc<Mutex<JoinSet<()>>> = Arc::new(Mutex::new(JoinSet::new()));

        let c2s_task = Self::spawn_c2s(
            Arc::clone(&client_sock),
            Arc::clone(&upstream_sock),
            Arc::clone(&client_addr),
            server_addr,
            Arc::clone(&control),
            Arc::clone(&delayed_tasks),
        );
        let s2c_task = Self::spawn_s2c(
            upstream_init,
            Arc::clone(&client_sock),
            Arc::clone(&client_addr),
            Arc::clone(&control),
            Arc::clone(&delayed_tasks),
        );

        Self {
            listen_addr,
            client_sock,
            upstream_sock,
            client_addr,
            control,
            delayed_tasks,
            c2s_task,
            s2c_task: Mutex::new(s2c_task),
        }
    }

    fn spawn_c2s(
        client_sock: Arc<UdpSocket>,
        upstream_sock: Arc<RwLock<Arc<UdpSocket>>>,
        client_addr: Arc<Mutex<Option<SocketAddr>>>,
        server_addr: SocketAddr,
        control: Arc<RelayControl>,
        delayed_tasks: Arc<Mutex<JoinSet<()>>>,
    ) -> AbortHandle {
        tokio::spawn(async move {
            let mut buf = vec![0u8; 65_536];
            while let Ok((n, src)) = client_sock.recv_from(&mut buf).await {
                let Some((seq, delay_ms)) = control.decide(true) else {
                    continue;
                };
                *client_addr.lock().unwrap_or_else(|e| e.into_inner()) = Some(src);
                let pkt = buf[..n].to_vec();
                let up_rw = Arc::clone(&upstream_sock);
                let ctrl = Arc::clone(&control);
                if delay_ms == 0 {
                    let up = Arc::clone(&up_rw.read().unwrap_or_else(|e| e.into_inner()));
                    if up.send_to(&pkt, server_addr).await.is_ok() {
                        ctrl.record_sent(true, seq);
                    }
                } else {
                    let mut set = delayed_tasks.lock().unwrap_or_else(|e| e.into_inner());
                    while set.try_join_next().is_some() {}
                    set.spawn(async move {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        if ctrl.blackhole.load(Ordering::Acquire) {
                            ctrl.c2s_dropped.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        let up = Arc::clone(&up_rw.read().unwrap_or_else(|e| e.into_inner()));
                        if up.send_to(&pkt, server_addr).await.is_ok() {
                            ctrl.record_sent(true, seq);
                        }
                    });
                }
            }
        })
        .abort_handle()
    }

    fn spawn_s2c(
        upstream: Arc<UdpSocket>,
        client_sock: Arc<UdpSocket>,
        client_addr: Arc<Mutex<Option<SocketAddr>>>,
        control: Arc<RelayControl>,
        delayed_tasks: Arc<Mutex<JoinSet<()>>>,
    ) -> AbortHandle {
        tokio::spawn(async move {
            let mut buf = vec![0u8; 65_536];
            while let Ok((n, _src)) = upstream.recv_from(&mut buf).await {
                let Some((seq, delay_ms)) = control.decide(false) else {
                    continue;
                };
                let Some(dst) = *client_addr.lock().unwrap_or_else(|e| e.into_inner()) else {
                    continue;
                };
                let pkt = buf[..n].to_vec();
                let cs = Arc::clone(&client_sock);
                let ctrl = Arc::clone(&control);
                if delay_ms == 0 {
                    if cs.send_to(&pkt, dst).await.is_ok() {
                        ctrl.record_sent(false, seq);
                    }
                } else {
                    let mut set = delayed_tasks.lock().unwrap_or_else(|e| e.into_inner());
                    while set.try_join_next().is_some() {}
                    set.spawn(async move {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        if ctrl.blackhole.load(Ordering::Acquire) {
                            ctrl.s2c_dropped.fetch_add(1, Ordering::Relaxed);
                            return;
                        }
                        if cs.send_to(&pkt, dst).await.is_ok() {
                            ctrl.record_sent(false, seq);
                        }
                    });
                }
            }
        })
        .abort_handle()
    }

    pub fn listen_addr(&self) -> SocketAddr {
        self.listen_addr
    }

    pub fn upstream_addr(&self) -> SocketAddr {
        self.upstream_sock
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .local_addr()
            .expect("upstream local addr")
    }

    /// Re-binds the server-facing UDP socket to a brand-new ephemeral port and drops the old
    /// NAT mapping immediately, forcing real RFC 9000 QUIC client-address migration.
    pub async fn trigger_nat_rebind(&self) -> SocketAddr {
        let fresh = Arc::new(UdpSocket::bind("127.0.0.1:0").await.expect("rebind upstream"));
        let new_addr = fresh.local_addr().expect("fresh upstream addr");
        let new_s2c = Self::spawn_s2c(
            Arc::clone(&fresh),
            Arc::clone(&self.client_sock),
            Arc::clone(&self.client_addr),
            Arc::clone(&self.control),
            Arc::clone(&self.delayed_tasks),
        );
        {
            let mut guard = self.upstream_sock.write().unwrap_or_else(|e| e.into_inner());
            *guard = fresh;
        }
        let mut s2c_guard = self.s2c_task.lock().unwrap_or_else(|e| e.into_inner());
        s2c_guard.abort();
        *s2c_guard = new_s2c;
        self.control.nat_rebinds.fetch_add(1, Ordering::Relaxed);
        new_addr
    }

    /// Actively severs all live TCP relay connections and rejects new accepts while `enabled`.
    /// (Models an active link cut / proxy teardown rather than a silent half-open TCP stall.)
    pub fn set_blackhole(&self, enabled: bool) {
        self.control.blackhole.store(enabled, Ordering::Release);
    }

    pub fn stats(&self) -> RelayStats {
        self.control.snapshot()
    }
}

impl Drop for UdpFaultRelay {
    fn drop(&mut self) {
        self.c2s_task.abort();
        self.s2c_task.lock().unwrap_or_else(|e| e.into_inner()).abort();
        self.delayed_tasks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .abort_all();
    }
}

/// Real local TCP proxy for WSS reconnect active-cut / outage testing.
pub struct TcpFaultRelay {
    listen_addr: SocketAddr,
    blackhole: Arc<AtomicBool>,
    active_conns: Arc<Mutex<Vec<AbortHandle>>>,
    accept_task: AbortHandle,
}

impl TcpFaultRelay {
    pub async fn start(upstream_addr: SocketAddr) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind tcp relay");
        let listen_addr = listener.local_addr().expect("tcp relay addr");
        let blackhole = Arc::new(AtomicBool::new(false));
        let active_conns: Arc<Mutex<Vec<AbortHandle>>> = Arc::new(Mutex::new(Vec::new()));

        let bh = Arc::clone(&blackhole);
        let conns = Arc::clone(&active_conns);
        let accept_task = tokio::spawn(async move {
            while let Ok((mut client_stream, _)) = listener.accept().await {
                if bh.load(Ordering::Acquire) {
                    drop(client_stream);
                    continue;
                }
                let Ok(mut server_stream) = TcpStream::connect(upstream_addr).await else {
                    continue;
                };
                let _ = client_stream.set_nodelay(true);
                let _ = server_stream.set_nodelay(true);
                let handle = tokio::spawn(async move {
                    let _ = copy_bidirectional(&mut client_stream, &mut server_stream).await;
                })
                .abort_handle();
                let mut guard = conns.lock().unwrap_or_else(|e| e.into_inner());
                guard.retain(|h| !h.is_finished());
                guard.push(handle);
            }
        })
        .abort_handle();

        Self {
            listen_addr,
            blackhole,
            active_conns,
            accept_task,
        }
    }

    pub fn listen_addr(&self) -> SocketAddr {
        self.listen_addr
    }

    /// Actively severs all live TCP relay connections and rejects new accepts while `enabled`.
    /// (Models an active link cut / proxy teardown rather than a silent half-open TCP stall.)
    pub fn set_blackhole(&self, enabled: bool) {
        self.blackhole.store(enabled, Ordering::Release);
        if enabled {
            let mut guard = self.active_conns.lock().unwrap_or_else(|e| e.into_inner());
            for h in guard.drain(..) {
                h.abort();
            }
        }
    }
}

impl Drop for TcpFaultRelay {
    fn drop(&mut self) {
        self.accept_task.abort();
        let mut guard = self.active_conns.lock().unwrap_or_else(|e| e.into_inner());
        for h in guard.drain(..) {
            h.abort();
        }
    }
}
