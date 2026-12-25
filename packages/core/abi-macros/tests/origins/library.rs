// A small library whose builders have the shapes `#[origins(..)]` has to handle. The test includes
// it twice, once with each of the two attributes.

use core::panic::Location;

/// A style, with one entry per recorded write: its line, and what it sets alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub set: Vec<String>,
    pub writes: Vec<(u32, Vec<String>)>,
    inside: bool,
}

impl Style {
    pub fn new() -> Self {
        Self::default()
    }

    #[track_caller]
    #[allow(dead_code, reason = "only called by recorded builders")]
    pub fn record_write<A: Clone>(mut self, args: A, write: impl Fn(Self, A) -> Self) -> Self {
        if self.inside {
            return write(self, args);
        }
        let line = Location::caller().line();
        let alone = write(Self { inside: true, ..Self::new() }, args.clone()).set;
        self.inside = true;
        let mut out = write(self, args);
        out.inside = false;
        out.writes.push((line, alone));
        out
    }

    pub fn put(&mut self, text: impl Into<String>) {
        self.set.push(text.into());
    }
}

const fn double(n: usize) -> usize {
    n * 2
}

pub struct Sized2<const N: usize>;

#[origins(writes)]
impl Style {
    pub const LIMIT: usize = { 3 };
    pub const PUT: fn(&mut Style, &str) = |style, text| style.put(text);

    /// Documentation stays.
    #[inline]
    pub fn gap(mut self, px: f32) -> Self {
        self.put(format!("gap {px}"));
        self
    }

    pub fn flag(mut self) -> Self {
        self.put("flag");
        self
    }

    pub fn named(mut self, name: impl Into<String>, mut times: usize) -> Self {
        let name: String = name.into();
        while times > 0 {
            self.put(name.as_str());
            times -= 1;
        }
        self
    }

    pub fn list(mut self, items: impl IntoIterator<Item = (u8, u8)>) -> Self {
        for (a, b) in items {
            self.put(format!("{a}{b}"));
        }
        self
    }

    pub fn bounds(
        mut self,
        name: impl ::core::convert::Into<String> + 'static,
        items: impl Clone + core::iter::IntoIterator<Item = Option<u8>>,
    ) -> Self {
        let name: String = name.into();
        self.put(format!("{name} {}", items.into_iter().flatten().count()));
        self
    }

    pub fn early(mut self, stop: bool) -> Self {
        if stop {
            return self;
        }
        self.put("late");
        self
    }

    pub fn generic<T: Into<u32> + Clone, const N: usize>(mut self, values: [T; N]) -> Self
    where
        T: Copy,
    {
        for v in values {
            let v: u32 = v.into();
            self.put(v.to_string());
        }
        self
    }

    pub fn patterns(mut self, _: u8, (a, b): (u8, u8), #[allow(unused_variables)] c: u8) -> Self {
        self.put(format!("{a}{b}"));
        self
    }

    #[allow(unused_braces, reason = "a brace in a signature is not the body")]
    pub fn array(mut self, values: [u8; { 1 + 1 }], _size: core::marker::PhantomData<Sized2<{ 2 }>>) -> Self {
        self.put(format!("{values:?}"));
        self
    }

    /// `self::` is a path, and the function inside has a `self` of its own.
    pub fn inner(mut self, times: usize) -> Self {
        trait Text {
            fn text(self) -> String;
        }
        impl Text for usize {
            fn text(self) -> String {
                self.to_string()
            }
        }
        let render: fn(usize) -> String = |n| self::double(n).text();
        self.put(render(times));
        self
    }

    /// Calls other builders: one write in the source stays one write.
    pub fn card(mut self) -> Self {
        self.put("card");
        self.gap(1.0).flag()
    }

    /// Sets nothing itself.
    #[track_caller]
    pub fn both(self) -> Self {
        self.flag().gap(2.0)
    }

    /// A closure can run only once, so this passes its caller on.
    pub fn both_when(self, on: impl FnOnce() -> bool) -> Self {
        if on() { self.both() } else { self }
    }

    pub fn with(self, build: impl FnOnce(Self) -> Self) -> Self {
        build(self)
    }

    /// Not a builder.
    pub fn count(&self) -> usize {
        self.set.len()
    }

    pub const unsafe fn unchecked(self) -> Self {
        self
    }
}

pub trait Themed: Sized {
    type Render: Fn(&str) -> String;
    type Plain;

    fn themed(self, name: &'static str) -> Self;
}

#[origins(writes)]
impl Themed for Style {
    type Render = fn(&str) -> String;
    type Plain = fn();

    fn themed(mut self, name: &'static str) -> Self {
        self.put(name);
        self
    }
}

pub struct Element(pub Vec<&'static Location<'static>>);

macro_rules! builders {
    ($vis:vis $ty:ident) => {
        #[origins(callers)]
        impl $ty {
            $vis fn title<T: Into<String>>(mut self, _title: T) -> Self {
                self.note();
                self
            }

            pub fn note(&mut self) {
                self.0.push(Location::caller());
            }

            #[allow(improper_ctypes_definitions, reason = "only the calling convention matters")]
            pub extern "C" fn from_c(self) -> Self {
                self
            }

            #[track_caller]
            pub fn tracked(self) -> Self {
                self
            }
        }
    };
}
builders!(pub Element);

pub trait Extra: Sized {
    fn extra(self) -> Self;
}

#[origins(callers)]
impl Extra for Element {
    fn extra(mut self) -> Self {
        self.note();
        self
    }
}

#[origins(callers)]
#[inline]
pub(crate) fn element(f: impl Fn(u8) -> u8) -> Element {
    let _ = f(1);
    let mut e = Element(Vec::new());
    e.note();
    e
}
