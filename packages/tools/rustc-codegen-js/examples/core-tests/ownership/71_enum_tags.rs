//! Enums whose tag is a 64 or 128 bit integer, a `char`, a negative number, or in the middle of the
//! variant that has fields, in linear memory and out of it: matched, written, compared and formatted.
#![no_std]
#![no_main]

extern crate alloc;

#[path = "prelude.rs"]
mod prelude;
use prelude::*;

/// The tag of an enum has the type that its `repr` says, and each variant has a value of that type.
mod tags {
    use super::*;
    use core::mem::{discriminant, size_of};
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Length {
        Px(f64),
        Pct(f64),
        Count(u64),
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Size {
        Len(Length),
        Min,
        Max,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Track {
        Fixed(Size),
        Auto,
        Fit,
        Sub,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Late {
        Before,
        Between,
        Val(Length),
        After,
    }
    #[derive(Clone, PartialEq, Debug)]
    enum Text {
        Raw(u64, String),
        Num(f64, String),
        None(u64),
    }
    #[derive(Clone, PartialEq, Debug)]
    enum Run {
        Text(Text),
        Break,
        Space,
        End,
    }
    #[repr(i64)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Wide {
        Low = i64::MIN,
        Neg = -2,
        Zero = 0,
        High = i64::MAX,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Outside {
        In(Wide, u32),
        A,
        B,
    }
    #[repr(C)]
    #[derive(Clone)]
    struct Row<T> {
        pair: Pair,
        id: u32,
        value: T,
        tail: u8,
    }
    #[inline(never)]
    fn row<T>(id: u32, value: T) -> Row<T> {
        Row {
            pair: bytes(),
            id,
            value,
            tail: 9,
        }
    }
    #[inline(never)]
    fn size(s: &Size) -> f64 {
        match s {
            Size::Len(Length::Px(n)) => *n,
            Size::Len(Length::Pct(n)) => *n * 100.0,
            Size::Len(Length::Count(n)) => *n as f64,
            Size::Min => -1.0,
            Size::Max => -2.0,
        }
    }
    #[inline(never)]
    fn track(t: Track) -> u32 {
        match t {
            Track::Fixed(Size::Min) => 1,
            Track::Fixed(s) => 2 + size(&s) as u32,
            Track::Auto => 100,
            Track::Fit => 200,
            Track::Sub => 300,
        }
    }
    #[inline(never)]
    fn late(l: &Late) -> u32 {
        match l {
            Late::Before => 1,
            Late::Between => 2,
            Late::Val(Length::Px(_)) => 3,
            Late::Val(_) => 4,
            Late::After => 5,
        }
    }
    #[inline(never)]
    fn run(r: &Run) -> String {
        match r {
            Run::Text(Text::Raw(n, s)) => format!("{n}{s}"),
            Run::Text(Text::Num(n, s)) => format!("{n}{s}"),
            Run::Text(Text::None(n)) => format!("-{n}"),
            Run::Break => "br".to_owned(),
            Run::Space => "sp".to_owned(),
            Run::End => "end".to_owned(),
        }
    }
    #[inline(never)]
    fn set<T>(at: &mut T, to: T) -> T {
        mem::replace(at, to)
    }
    const SIZES: [Size; 5] = [
        Size::Len(Length::Px(1.5)),
        Size::Min,
        Size::Len(Length::Count(7)),
        Size::Max,
        Size::Len(Length::Pct(0.25)),
    ];
    fn matched() {
        for s in SIZES {
            let mut r = row(1, s);
            print_f64(size(&r.value));
            r.value = Size::Max;
            print_f64(size(&r.value));
            r.value = Size::Len(Length::Count(1 << 40));
            print_f64(size(&r.value));
            print_u32(r.tail as u32 + r.id);
        }
        print_usize(size_of::<Size>());
        print_usize(size_of::<Option<Track>>());
    }

    fn nested() {
        for t in [
            Track::Fixed(Size::Min),
            Track::Fixed(Size::Max),
            Track::Auto,
            Track::Fit,
            Track::Sub,
            Track::Fixed(Size::Len(Length::Pct(0.5))),
        ] {
            let r = row(2, t);
            print_u32(track(r.value));
            let o = row(3, Some(r.value));
            print_bool(o.value.is_some());
            print_bool(o.value == Some(t));
            print_u32(o.value.map_or(0, track));
        }
        let n = row(4, None::<Track>);
        print_bool(n.value.is_none());
    }

    fn untagged_in_the_middle() {
        let all = nums([
            Late::Before,
            Late::Between,
            Late::Val(Length::Px(1.0)),
            Late::Val(Length::Count(2)),
            Late::After,
        ]);
        for l in &all.nums {
            print_u32(late(l))
        }
        print_usize(
            all.nums
                .iter()
                .filter(|l| matches!(l, Late::Val(_)))
                .count(),
        );
    }

    fn slices() {
        let mut a = nums(SIZES);
        for s in a.nums.iter_mut() {
            if let Size::Len(Length::Px(n)) = s {
                *n += 1.0
            } else if *s == Size::Min {
                *s = Size::Max
            }
        }
        for s in &a.nums {
            print_f64(size(s))
        }
        a.nums.swap(0, 3);
        a.nums.reverse();
        print_str(&format!("{:?}", a.nums));
        print_bool(a.nums.contains(&Size::Max));
        print_usize(
            a.nums
                .iter()
                .position(|s| matches!(s, Size::Len(Length::Px(_))))
                .unwrap_or(99),
        );
        let v: Vec<Size> = a.nums.to_vec();
        print_bool(v[..] == a.nums[..]);
    }

    fn replaced() {
        let mut r = row(5, Size::Min);
        print_str(&format!(
            "{:?}",
            set(&mut r.value, Size::Len(Length::Px(2.5)))
        ));
        print_str(&format!("{:?}", set(&mut r.value, Size::Max)));
        print_f64(size(&r.value));
        let mut o = row(6, Some(Size::Max));
        print_f64(o.value.take().as_ref().map_or(0.0, size));
        print_bool(o.value.is_none());
        o.value = Some(Size::Min);
        print_f64(o.value.as_ref().map_or(0.0, size));
    }

    fn strings() {
        let mut rows = vec![
            row(1, Run::Text(Text::Raw(3, "a".to_owned()))),
            row(2, Run::Break),
            row(3, Run::Text(Text::Num(0.5, "b".to_owned()))),
            row(4, Run::End),
            row(5, Run::Space),
            row(6, Run::Text(Text::None(8))),
        ];
        for r in &rows {
            print_str(&run(&r.value))
        }
        rows[1].value = rows[2].value.clone();
        if let Run::Text(Text::Num(_, s)) = &mut rows[1].value {
            s.push('!')
        }
        print_str(&run(&rows[1].value));
        print_str(&run(&rows[2].value));
        let taken = set(&mut rows[0].value, Run::End);
        print_str(&run(&taken));
        print_str(&run(&rows[0].value));
    }

    fn discriminants() {
        let a = nums(SIZES);
        print_bool(discriminant(&a.nums[0]) == discriminant(&a.nums[2]));
        print_bool(discriminant(&a.nums[1]) == discriminant(&a.nums[3]));
        let w = nums([Wide::Low, Wide::Neg, Wide::Zero, Wide::High]);
        for x in w.nums {
            print_i64(x as i64);
            print_u32(match x {
                Wide::Low => 1,
                Wide::Neg => 2,
                Wide::Zero => 3,
                Wide::High => 4,
            })
        }
    }

    fn signed() {
        let a = nums([
            Outside::In(Wide::Low, 1),
            Outside::A,
            Outside::In(Wide::High, 2),
            Outside::B,
            Outside::In(Wide::Neg, 3),
        ]);
        for o in &a.nums {
            print_i64(match o {
                Outside::In(w, n) => *w as i64 / 2 + *n as i64,
                Outside::A => -10,
                Outside::B => -20,
            })
        }
        let mut b = a;
        b.nums[0] = Outside::B;
        b.nums[1] = Outside::In(Wide::Zero, 77);
        print_str(&format!("{:?}", b.nums));
    }

    #[repr(u64)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Small {
        One = 1,
        Two = 2,
    }
    #[repr(u64)]
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Edge {
        Low = 5,
        High = 0xffff_fffe,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Across {
        In(Edge),
        A,
        B,
        C,
        D,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Big {
        N(u128, u8),
        M(u128),
        L,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Bigger {
        Big(Big),
        X,
        Y,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Tiny {
        In(bool),
        A,
        B,
    }
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Half {
        In(char, u16),
        A,
        B,
    }
    fn repr() {
        let a = nums([Small::Two, Small::One]);
        for s in &a.nums {
            print_u64(*s as u64);
            print_u32(match s {
                Small::One => 10,
                Small::Two => 20,
            })
        }
        let o = nums([Some(Small::One), None, Some(Small::Two)]);
        for s in &o.nums {
            print_u64(s.map_or(0, |s| s as u64 + 1))
        }
    }

    fn across_words() {
        let mut a = nums([
            Across::A,
            Across::In(Edge::High),
            Across::B,
            Across::C,
            Across::In(Edge::Low),
            Across::D,
        ]);
        for x in &a.nums {
            print_u64(match x {
                Across::In(e) => *e as u64,
                Across::A => 1,
                Across::B => 2,
                Across::C => 3,
                Across::D => 4,
            })
        }
        a.nums[1] = Across::C;
        a.nums[0] = Across::In(Edge::High);
        print_str(&format!("{:?}", a.nums));
    }

    fn other_widths() {
        let a = nums([
            Bigger::X,
            Bigger::Big(Big::L),
            Bigger::Big(Big::N(1 << 100, 3)),
            Bigger::Y,
            Bigger::Big(Big::M(4)),
        ]);
        print_str(&format!("{:?}", a.nums));
        for b in &a.nums {
            print_u32(match b {
                Bigger::Big(Big::N(n, k)) => (n >> 98) as u32 + *k as u32,
                Bigger::Big(Big::M(n)) => *n as u32,
                Bigger::Big(Big::L) => 50,
                Bigger::X => 60,
                Bigger::Y => 70,
            })
        }
        let t = nums([Tiny::In(true), Tiny::A, Tiny::B, Tiny::In(false)]);
        for x in &t.nums {
            print_u32(match x {
                Tiny::In(b) => *b as u32,
                Tiny::A => 2,
                Tiny::B => 3,
            })
        }
        let h = nums([Half::A, Half::In('x', 7), Half::B]);
        for x in &h.nums {
            print_u32(match x {
                Half::In(c, n) => *c as u32 + *n as u32,
                Half::A => 1,
                Half::B => 2,
            })
        }
    }

    pub(super) const CASES: &[Case] = &[
        ("matched", matched),
        ("nested", nested),
        ("untagged_in_the_middle", untagged_in_the_middle),
        ("slices", slices),
        ("replaced", replaced),
        ("strings", strings),
        ("discriminants", discriminants),
        ("signed", signed),
        ("repr", repr),
        ("across_words", across_words),
        ("other_widths", other_widths),
    ];
}

#[unsafe(no_mangle)]
pub fn rust_entry() {
    run(tags::CASES);
}
