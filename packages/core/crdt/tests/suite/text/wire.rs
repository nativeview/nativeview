use nativeview_crdt::says::Effects;
use nativeview_crdt::text::IdSpan;
use nativeview_crdt::{CrdtRecord, NvCrdtDelta, OpId, PeerId, VersionVector, crdt_xxh64};

use super::harness::{Peer, TEXT, World, for_seeds};

fn delta(world: &World) -> NvCrdtDelta {
    let records = world
        .log
        .iter()
        .cloned()
        .chain(world.peers[0].delta(&VersionVector::new()))
        .chain([CrdtRecord::Skipped {
            ids: IdSpan::new(OpId::new(PeerId(9), 4), 70_000),
        }])
        .collect();
    NvCrdtDelta::new(PeerId(1), world.peers[0].version(), records)
}

fn apply_all(peer: &mut Peer, delta: &NvCrdtDelta) {
    let mut changes = Vec::new();
    for record in &delta.records {
        match record {
            // Hostile operations may be refused; they must not panic or corrupt.
            CrdtRecord::Text { op, .. } => {
                let effects = Effects::new(&peer.says, TEXT);
                let _ = peer.text.apply_in(op, effects, &mut changes);
            }
            CrdtRecord::Say(_) | CrdtRecord::Unsay(_) => peer.receive(record),
            _ => {}
        }
    }
    peer.text.check_invariants();
    peer.text.mark_spans();
}

#[test]
fn every_operation_survives_the_wire() {
    for_seeds(60, |seed| {
        let mut world = World::new(seed);
        world.run(40);
        world.deliver_all();
        let packet = delta(&world);
        let decoded = NvCrdtDelta::decode(&packet.encode().expect("encode")).expect("decode");
        assert_eq!(decoded, packet);
        let mut reader = Peer::new(99);
        apply_all(&mut reader, &decoded);
        assert_eq!(reader.text, world.peers[0].text);
    });
}

#[test]
fn truncated_frames_are_refused() {
    let mut world = World::new(11);
    world.run(12);
    world.deliver_all();
    let bytes = delta(&world).encode().expect("encode");
    for len in 0..bytes.len() {
        assert!(NvCrdtDelta::decode(&bytes[..len]).is_err(), "length {len}");
        // The same cut with a checksum that matches it.
        let mut forged = bytes[..len].to_vec();
        forged.extend(crdt_xxh64(&forged).to_le_bytes());
        if len + 8 != bytes.len() {
            assert!(NvCrdtDelta::decode(&forged).is_err(), "forged length {len}");
        }
    }
}

#[test]
fn corrupted_frames_with_a_valid_checksum_never_panic_or_corrupt() {
    for_seeds(40, |seed| {
        let mut world = World::new(seed);
        world.run(15);
        world.deliver_all();
        if world.log.is_empty() {
            return;
        }
        let clean = delta(&world).encode().expect("encode");
        let body = clean.len() - 8;
        let mut accepted = 0;
        for _ in 0..150 {
            let mut bytes = clean[..body].to_vec();
            for _ in 0..=world.rng.below(3) {
                let at = 30 + world.rng.below(body - 30);
                bytes[at] = match world.rng.below(4) {
                    0 => 0xFF,
                    1 => 0,
                    _ => bytes[at] ^ (1 << world.rng.below(8)),
                };
            }
            bytes.extend(crdt_xxh64(&bytes).to_le_bytes());
            if let Ok(decoded) = NvCrdtDelta::decode(&bytes) {
                accepted += 1;
                let mut reader = Peer::new(99);
                apply_all(&mut reader, &decoded);
                // Whatever got in can be passed on.
                let mut copy = Peer::new(98);
                for rec in reader.delta(&VersionVector::new()) {
                    copy.receive(&rec);
                }
                assert_eq!(copy.text.as_str(), reader.text.as_str());
            }
        }
        assert!(accepted > 0, "the fuzzer only produced undecodable frames");
    });
}
