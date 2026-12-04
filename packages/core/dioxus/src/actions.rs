//! Decoupled press and toggle action handles (`PressAction`, `ToggleAction`).
//!
//! Each handle pairs a declarative [`TableAttr`] (e.g. `nv.widget.action` for cross-process
//! widgets) with an optional in-process callback (`Rc<dyn Fn(...)>`), allowing `nativeview-ui` controls
//! (`Button`, `Switch`) to accept widget/RPC actions without depending on `nativeview-widgets` or
//! `nativeview-rpc`.

use std::fmt;
use std::rc::Rc;

use crate::table_attr::TableAttr;

#[inline]
fn opt_rc_addr_eq<F: ?Sized>(a: &Option<Rc<F>>, b: &Option<Rc<F>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => std::ptr::addr_eq(Rc::as_ptr(a), Rc::as_ptr(b)),
        _ => false,
    }
}

/// Decoupled press action usable as a Dioxus `#[component]` prop.
#[derive(Clone)]
pub struct PressAction {
    pub table_attr: TableAttr,
    pub invoke: Option<Rc<dyn Fn()>>,
}

impl PressAction {
    /// Creates a press action carrying both a declarative [`TableAttr`] and an in-process callback.
    #[inline]
    pub fn new(table_attr: TableAttr, invoke: impl Fn() + 'static) -> Self {
        Self {
            table_attr,
            invoke: Some(Rc::new(invoke)),
        }
    }

    /// Creates a press action carrying only a declarative [`TableAttr`] with no local callback.
    #[inline]
    pub fn table_only(table_attr: TableAttr) -> Self {
        Self {
            table_attr,
            invoke: None,
        }
    }

    /// Invokes the in-process callback if one is attached.
    #[inline]
    pub fn call(&self) {
        if let Some(ref f) = self.invoke {
            f();
        }
    }
}

impl fmt::Debug for PressAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PressAction")
            .field("table_attr", &self.table_attr)
            .field("has_invoke", &self.invoke.is_some())
            .finish()
    }
}

impl PartialEq for PressAction {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.table_attr == other.table_attr && opt_rc_addr_eq(&self.invoke, &other.invoke)
    }
}

/// Decoupled toggle action usable as a Dioxus `#[component]` prop.
#[derive(Clone)]
pub struct ToggleAction {
    pub table_attr: TableAttr,
    pub invoke: Option<Rc<dyn Fn(bool)>>,
}

impl ToggleAction {
    /// Creates a toggle action carrying both a declarative [`TableAttr`] and an in-process callback.
    #[inline]
    pub fn new(table_attr: TableAttr, invoke: impl Fn(bool) + 'static) -> Self {
        Self {
            table_attr,
            invoke: Some(Rc::new(invoke)),
        }
    }

    /// Creates a toggle action carrying only a declarative [`TableAttr`] with no local callback.
    #[inline]
    pub fn table_only(table_attr: TableAttr) -> Self {
        Self {
            table_attr,
            invoke: None,
        }
    }

    /// Invokes the in-process callback with `checked` if one is attached.
    #[inline]
    pub fn call(&self, checked: bool) {
        if let Some(ref f) = self.invoke {
            f(checked);
        }
    }
}

impl fmt::Debug for ToggleAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToggleAction")
            .field("table_attr", &self.table_attr)
            .field("has_invoke", &self.invoke.is_some())
            .finish()
    }
}

impl PartialEq for ToggleAction {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.table_attr == other.table_attr && opt_rc_addr_eq(&self.invoke, &other.invoke)
    }
}
