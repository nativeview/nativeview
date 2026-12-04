//! [INV:direct-batch-zero-alloc-and-parity]-style guard for the input extension points: warm
//! interceptor / default-action dispatch (empty, mask-skipped, matching, shared) allocates 0
//! bytes.

nativeview_test_support::install_counting_allocator!();

use std::cell::RefCell;

use nativeview_abi::{EventBatchBuf, EventFlags, InteractionEvent, NodeId, SurfaceId, TimestampUs, ValidatedEvent};
use nativeview_engine::ext::input::{
    DefaultAction, DefaultActionChain, Disposition, InputInterceptor, InputKinds, InterceptorChain,
};
use nativeview_test_support::count_allocs;

struct Count;

impl InputInterceptor<u64> for Count {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut u64) -> Disposition {
        *cx += u64::from(ev.key_code());
        Disposition::PassThrough
    }
}

impl DefaultAction<u64> for Count {
    fn run(&mut self, ev: &ValidatedEvent<'_>, cx: &mut u64) -> Disposition {
        *cx += u64::from(ev.key_code());
        Disposition::ConsumedPreventDefault
    }
}

#[test]
fn warm_input_chain_dispatch_allocates_nothing() {
    let mut buf = EventBatchBuf::new();
    buf.push_key_down(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(1), "Escape", "Escape", EventFlags::EMPTY, 27);
    let ev = buf.as_validated().get(0).expect("event");
    let keys = nativeview_engine::ext::input::KEY_DOWN;
    let pointer = InputKinds::from_raw(1 << InteractionEvent::PointerDown as u32);

    let mut empty = InterceptorChain::<u64>::new();
    let mut interceptors = InterceptorChain::<u64>::new();
    interceptors.push(pointer, Box::new(Count));
    interceptors.push(keys, Box::new(Count));
    let shared = RefCell::new(DefaultActionChain::<u64>::new());
    shared.borrow_mut().push(keys, Box::new(Count));
    let mut sum = 0u64;

    let (_, allocs) = count_allocs(|| {
        for _ in 0..1_000 {
            assert_eq!(empty.intercept(&ev, &mut sum), Disposition::PassThrough);
            assert_eq!(interceptors.intercept(&ev, &mut sum), Disposition::PassThrough);
            assert!(DefaultActionChain::run_default_shared(&shared, &ev, &mut sum).prevents_default());
        }
    });
    assert_eq!(allocs, 0);
    assert_eq!(sum, 2 * 27 * 1_000);
}
