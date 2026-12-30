//! A new app instance must pick up the prior session's counters from a real WAL.
#![cfg(not(target_arch = "wasm32"))]

use nativeview_motion::{
    MotionPreference, VisitCounterStore, VisitDecayContext, VisitDecayPolicy, provide_visit_decay,
    use_visit_decay, visit_key,
};
use nativeview_reactive::ReactiveRuntime;
use nativeview_storage::{KvStore, StorageError};

#[test]
fn successive_launches_shorten_only_the_visited_surface() -> Result<(), StorageError> {
    let path = std::env::temp_dir().join(format!("nv-motion-visits-{}.wal", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let policy = VisitDecayPolicy::new(1, 2);
    let surface = "photos/湖";
    {
        let mut db = KvStore::open(&path)?;
        db.put(surface.as_bytes(), b"unrelated")?;
        db.put(visit_key("unknown").as_bytes(), b"old")?;
        db.put(visit_key("max").as_bytes(), &u32::MAX.to_le_bytes())?;
        let counters = db.into_counter_store(visit_key);
        assert_eq!(counters.record_visit(surface), 1);
        assert_eq!(counters.record_visit("unknown"), 1);
        assert_eq!(counters.record_visit("max"), u32::MAX);
    }
    {
        let mut db = KvStore::open(&path)?;
        assert_eq!(db.wal_frame_count(), 4, "failed reads and saturated counts never rewrite");
        assert_eq!(db.get_ref(surface.as_bytes())?, Some(b"unrelated".as_slice()));
        assert_eq!(db.get_ref(visit_key("unknown").as_bytes())?, Some(b"old".as_slice()));
        db.compact()?;
        ReactiveRuntime::new().run(|| {
            provide_visit_decay(VisitDecayContext::new(db.into_counter_store(visit_key), policy));
            let visit = use_visit_decay(surface, true, MotionPreference::Full);
            assert_eq!(visit.count(), 2);
            assert!((1..300).contains(&visit.duration_ms(300)));
            assert_eq!(use_visit_decay(surface, true, MotionPreference::Reduce).duration_ms(300), 0);
            assert_eq!(use_visit_decay(surface, true, MotionPreference::Full), visit);
            assert_eq!(use_visit_decay("inbox", true, MotionPreference::Full).count(), 1);
        });
    }
    {
        let counters = KvStore::open(&path)?.into_counter_store(visit_key);
        let visit = policy.resolve(counters.record_visit(surface), MotionPreference::Full);
        assert_eq!(visit.count(), 3);
        assert_eq!(visit.duration_ms(300), 0);
    }
    std::fs::remove_file(path)?;
    Ok(())
}
