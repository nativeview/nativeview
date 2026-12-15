# Reproduction notebook

Use revision `9ea977c8b`. Create each Rust probe as a separate edition 2024 binary outside the workspace with the listed path dependencies under their published package names. Copy the block into `src/main.rs`. All paths below start at the checkout root. Run the widget probe with separate empty directories. These are diagnostic programs with observed outcomes in the [assessment](README.md) and [platform review](platform.md).

## Runtime isolation

Depend on `packages/core/reactive`. Run both `cargo run` and `cargo run --release`. A successful foreign write is a failure of isolation.

```rust
use nativeview_reactive::{ReactiveRuntime, Signal};
fn main() {
    let a = ReactiveRuntime::new_auto();
    let b = ReactiveRuntime::new_auto();
    let l = a.run(|| nativeview_reactive::LocalSignal::new(1i32));
    let x = a.run(|| Signal::new(11i32));
    println!("outside {:?}", x.try_read());
    b.run(|| {
        println!("empty {:?}", x.try_read());
        let y = Signal::new(22i32);
        println!(
            "handles {x:?} {y:?}, equal {}, foreign read {:?}, write {:?}, local {}",
            x == y,
            x.try_read(),
            x.try_set(99),
            y.get()
        );
        let m = nativeview_reactive::LocalSignal::new(2i32);
        println!("local signal {:?} {}", l.try_set(44), m.get());
        let (r, w) = x.split();
        println!("split {}", r.get());
        w.set(77);
        a.run(|| println!("nested original {}", x.get()));
        println!("restored {}", y.get());
    });
    std::thread::spawn(move || {
        ReactiveRuntime::new_auto().run(|| {
            let z = Signal::new(33i32);
            println!("thread {:?} {}", x.try_set(88), z.get())
        })
    })
    .join()
    .unwrap();
}
```

## Widget compaction

Depend on `packages/modules/widgets` and `packages/core/codec`. Run `cargo run -- "$(mktemp -d)"` and `cargo run -- "$(mktemp -d)" long`. Compare the folded value before and after the first drain, then the operation count at settlement.

```rust
use nativeview_codec::{NvCodec, NvEncode};
use nativeview_widgets::{OutboxOpKind::*, WidgetDomain, WidgetOutboxStore, WidgetStateSnapshot};
#[derive(Clone, Default, NvCodec)]
struct State {
    value: u32,
    count: u32,
}
impl WidgetDomain for State {
    type Op = u32;
    fn apply(&mut self, v: &u32) {
        self.value = *v;
        self.count += 1;
    }
}
fn main() {
    let d = std::env::args().nth(1).unwrap();
    let s = WidgetOutboxStore::new(std::path::Path::new(&d));
    let mut snap = WidgetStateSnapshot::<State>::default();
    let p = s
        .append_op(
            PendingApply {
                expires_at_ns: 9999,
                op_bytes: 1u32.encode_to_vec().unwrap(),
            },
            1,
        )
        .unwrap();
    let show = |label: &str| {
        let a = s.fold_state::<State>(502).unwrap();
        println!(
            "{} value={} count={}",
            label, a.domain.value, a.domain.count
        );
    };
    s.append_op(
        Apply {
            op_bytes: 2u32.encode_to_vec().unwrap(),
        },
        2,
    )
    .unwrap();
    show("before");
    s.drain_into_snapshot(&mut snap, 2).unwrap();
    show("after");
    if std::env::args().nth(2).is_some() {
        for i in 3..=258u32 {
            s.append_op(
                Apply {
                    op_bytes: i.encode_to_vec().unwrap(),
                },
                i as u64,
            )
            .unwrap();
            if i % 50 == 0 || i == 258 {
                s.drain_into_snapshot(&mut snap, 500).unwrap();
            }
        }
        println!(
            "floor passed pending={} pending file exists={}",
            snap.applied_floor_hlc.unwrap() >= p,
            s.has_pending_op(p).unwrap()
        );
        show("after 257 later");
    }
    s.append_op(CommitPending { target_op_id: p }, 501).unwrap();
    s.drain_into_snapshot(&mut snap, 501).unwrap();
    show("settled");
}
```

## Controlled input

Save as `Probe.java`. Compile with the Android `NvControlledText.java` path in the platform review using `javac -d "$out" "$source" Probe.java` with a fresh output directory. Run `java -cp "$out" Probe`.

```java
import io.github.nativeview.modules.textinput.NvControlledText;
class Probe {
 public static void main(String[] args) {
  for (int gen : new int[]{0,1}) for(String reset : new String[]{"A","B","C","D"}) {
   var c = new NvControlledText();
   c.appPublished("A","",0);
   c.userEdited("B"); c.userEdited("C");
   boolean write=c.appPublished(reset,"C",gen);
   String shown=write? reset : "C";
   boolean retry=c.appPublished(reset,shown,gen);
   System.out.printf("gen=%d target=%s write=%b retry=%b shown=%s app=%s dispatched=%s%n",gen,reset,write,retry,shown,c.appValue(),c.dispatched());
  }
 }
}
```

## List mutation

Depend on `packages/framework/virtual-list` with `default-features = false`. Use `cargo run --release`. Columns are starting rows, mutation mode, sorted sample 16 and sorted sample 29 of 30 in ns. Modes 0, 1 and 2 mean append page, prepend page and prepend individually.

```rust
use nativeview_virtual_list::{FenwickSizeTree as Tree, Px16};
use std::time::Instant;
fn main() {
    for n in [1000, 10000, 100000, 1000000] {
        for mode in 0..3 {
            let mut times = vec![];
            for i in 0..31 {
                let mut t = Tree::new(n);
                for j in (0..n).step_by(7) {
                    t.set_measured(j, Px16::from_px_u32(71));
                }
                let d = Px16::from_px_u32(42);
                let total = t.total_extent(d).raw();
                let now = Instant::now();
                match mode {
                    0 => t.append(50),
                    1 => t.prepend(50),
                    _ => {
                        for _ in 0..50 {
                            t.prepend(1)
                        }
                    }
                }
                let dt = now.elapsed().as_nanos();
                if i > 0 {
                    times.push(dt);
                }
                assert_eq!(t.total_extent(d).raw(), total + 50 * d.raw() as u64);
                assert_eq!(t.measured_count(), n.div_ceil(7));
                assert!(t.is_measured(if mode == 0 { 0 } else { 50 }));
            }
            times.sort();
            println!("{n} {mode} {} {}", times[15], times[28]);
        }
    }
}
```
