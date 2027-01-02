use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use super::*;

const FOREVER: Duration = Duration::from_secs(60);

fn connect(addrs: &[SocketAddr], timeout: Duration) -> io::Result<(TcpStream, SocketAddr)> {
    connect_any(addrs, timeout, Instant::now() + FOREVER, &AtomicBool::new(false))
}

fn open() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, addr)
}

fn closed() -> SocketAddr {
    open().1
}

/// A port that answers nobody: its queue is full, so the system drops what comes.
#[cfg(unix)]
struct Silent {
    listener: TcpListener,
    addr: SocketAddr,
    queue: Vec<TcpStream>,
}

#[cfg(unix)]
impl Silent {
    fn new() -> Self {
        let socket = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP)).unwrap();
        socket.bind(&"127.0.0.1:0".parse::<SocketAddr>().unwrap().into()).unwrap();
        socket.listen(1).unwrap();
        let listener = TcpListener::from(socket);
        let addr = listener.local_addr().unwrap();
        let mut queue = Vec::new();
        // One connection without an answer may only mean a busy machine.
        let mut unanswered = 0;
        while unanswered < 4 {
            match TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
                Ok(stream) => {
                    queue.push(stream);
                    unanswered = 0;
                }
                Err(_) => unanswered += 1,
            }
            assert!(queue.len() < 1000, "the queue never fills");
        }
        Self { listener, addr, queue }
    }
}

#[test]
fn the_connection_blocks_again_and_carries_bytes() {
    let (listener, addr) = open();
    let server = thread::spawn(move || {
        let mut stream = listener.accept().unwrap().0;
        thread::sleep(Duration::from_millis(100));
        stream.write_all(b"late").unwrap();
    });
    let (mut stream, connected_to) = connect(&[addr], FOREVER).unwrap();
    assert_eq!(connected_to, addr);
    let mut bytes = [0; 4];
    stream.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, b"late");
    server.join().unwrap();
}

#[test]
fn a_closed_port_is_an_error_at_once_and_the_next_address_is_tried() {
    let (_listener, addr) = open();
    assert_eq!(connect(&[closed(), closed(), addr], FOREVER).unwrap().1, addr);
    let error = connect(&[closed(), closed()], FOREVER).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::ConnectionRefused);
}

#[test]
fn a_host_without_addresses_is_an_error() {
    assert_eq!(connect(&[], FOREVER).unwrap_err().to_string(), "no resolved addresses");
}

#[cfg(unix)]
#[test]
fn an_address_that_does_not_answer_does_not_hold_up_the_next_one() {
    let silent = Silent::new();
    let (_listener, addr) = open();
    let started = Instant::now();
    assert_eq!(connect(&[silent.addr, addr], FOREVER).unwrap().1, addr);
    assert!(started.elapsed() >= ATTEMPT_DELAY, "the first address has its time");
    assert_eq!(connect(&[silent.addr, silent.addr, closed(), addr], FOREVER).unwrap().1, addr);
}

/// It used to start anew every 500 ms on Windows, so a server that takes longer was never reached.
#[cfg(unix)]
#[test]
fn an_answer_that_takes_longer_still_counts() {
    let Silent { listener, addr, queue } = Silent::new();
    let waiting = queue.len();
    let server = thread::spawn(move || {
        thread::sleep(Duration::from_millis(700));
        let accepted: Vec<_> = (0..=waiting).map(|_| listener.accept().unwrap()).collect();
        drop(queue);
        accepted.len()
    });
    assert_eq!(connect(&[addr], FOREVER).unwrap().1, addr);
    assert_eq!(server.join().unwrap(), waiting + 1);
}

#[cfg(unix)]
#[test]
fn the_time_is_up_for_all_addresses_together() {
    let silent = Silent::new();
    let limit = Duration::from_millis(300);
    let addrs = [silent.addr; 4];
    assert_eq!(connect(&addrs, limit).unwrap_err().kind(), io::ErrorKind::TimedOut);
    let deadline = Instant::now() + limit;
    let error = connect_any(&addrs, FOREVER, deadline, &AtomicBool::new(false)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
}

#[cfg(unix)]
#[test]
fn a_cancelled_request_stops_waiting() {
    let silent = Silent::new();
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let waiting = scope.spawn(|| connect_any(&[silent.addr], FOREVER, Instant::now() + FOREVER, &cancel));
        thread::sleep(Duration::from_millis(100));
        assert!(!waiting.is_finished());
        cancel.store(true, Ordering::Release);
        let error = waiting.join().unwrap().unwrap_err();
        assert!(matches!(crate::framing::downcast_http_io_err(&error), Some(HttpError::Cancelled)));
    });
    let (_listener, addr) = open();
    assert!(connect_any(&[addr], FOREVER, Instant::now() + FOREVER, &cancel).is_err(), "nothing is sent any more");
}

#[test]
fn cancellation_during_poll_does_not_return_a_connection() {
    let (_listener, addr) = open();
    let cancel = AtomicBool::new(false);
    let err = connect_any_with(
        &[addr],
        FOREVER,
        Instant::now() + FOREVER,
        &cancel,
        Instant::now,
        |attempts, wait| {
            let ready = settled(attempts, wait)?;
            if !ready.is_empty() {
                cancel.store(true, Ordering::Release);
            }
            Ok(ready)
        },
    )
    .unwrap_err();
    assert!(
        matches!(crate::framing::downcast_http_io_err(&err), Some(HttpError::Cancelled)),
        "expected Cancelled, got {err:?}",
    );
}

#[test]
fn deadline_expiry_during_poll_does_not_return_a_connection() {
    let (_listener, addr) = open();
    let cancel = AtomicBool::new(false);
    let t0 = Instant::now();
    let limit = Duration::from_millis(50);
    for (connect_timeout, deadline) in [(limit, t0 + FOREVER), (FOREVER, t0 + limit)] {
        let clock = std::cell::Cell::new(t0);
        let err = connect_any_with(
            &[addr],
            connect_timeout,
            deadline,
            &cancel,
            || clock.get(),
            |attempts, wait| {
                let ready = settled(attempts, wait)?;
                if !ready.is_empty() {
                    clock.set(t0 + limit);
                }
                Ok(ready)
            },
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }
}

#[test]
fn the_families_take_turns_and_keep_their_order() {
    let addrs = |list: &[&str]| -> Vec<SocketAddr> { list.iter().map(|a| a.parse().unwrap()).collect() };
    for (given, turns) in [
        (&["[::1]:1", "[::2]:1", "[::3]:1", "1.1.1.1:1"][..], &["[::1]:1", "1.1.1.1:1", "[::2]:1", "[::3]:1"][..]),
        (&["1.1.1.1:1", "[::1]:1", "1.1.1.2:1"], &["1.1.1.1:1", "[::1]:1", "1.1.1.2:1"]),
        (&["1.1.1.1:1", "1.1.1.2:1"], &["1.1.1.1:1", "1.1.1.2:1"]),
        (&[], &[]),
    ] {
        assert_eq!(families_in_turn(&addrs(given)), addrs(turns));
    }
}
