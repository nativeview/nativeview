//! `view!` mounting of `nv.native_component` nodes (feature `view`).

use std::rc::Rc;

use nativeview_abi::DecodeError;
pub use nativeview_reactive::Callback;
pub use nativeview_style::TypedStyle;
use nativeview_view::{
    table_value, ChildTarget, ChildrenFn, CustomEventModifier, IntoOptProp, IntoOptTextProp,
    LeafNode, ModifierList, MountCx, Node, OptProp, OptTextProp, Prop, View,
};

use crate::{NativeComponentProps, NativeComponentValue};

type EncodeProps = Box<dyn Fn() -> Result<Vec<u8>, DecodeError>>;

/// One `nv.native_component` node: reactive encoded props, custom-event handlers, optional children.
///
/// `encode` runs inside the row's effect, so every signal it reads re-encodes the props. Props
/// that fail to encode (or exceed [`crate::MAX_PROPS_BYTES`]) write no props resource: hosts see
/// an empty map.
///
/// # Examples
///
/// ```rust
/// use nativeview_abi::BinWriter;
/// use nativeview_native_component::NativeComponentView;
///
/// let _view = NativeComponentView::new("MapView", || {
///     let mut w = BinWriter::new();
///     w.map(|m| {
///         m.key("style").str("standard");
///     });
///     w.finish()
/// });
/// ```
pub struct NativeComponentView {
    name: &'static str,
    encode: EncodeProps,
    style: OptProp<TypedStyle>,
    test_id: OptTextProp,
    modifiers: ModifierList,
    children: Option<ChildrenFn>,
}

impl NativeComponentView {
    /// A node of the host component `name` whose props `encode` produces.
    pub fn new(
        name: &'static str,
        encode: impl Fn() -> Result<Vec<u8>, DecodeError> + 'static,
    ) -> Self {
        Self {
            name,
            encode: Box::new(encode),
            style: OptProp::default(),
            test_id: OptTextProp::default(),
            modifiers: ModifierList::new(),
            children: None,
        }
    }

    /// Routes the host's custom event `event` to `handler` with its payload decoded by `decode`
    /// (payloads failing to decode are dropped).
    pub fn on_payload<P: 'static>(
        mut self,
        event: &'static str,
        handler: Option<Callback<P>>,
        decode: fn(&[u8]) -> Option<P>,
    ) -> Self {
        if let Some(cb) = handler {
            self.modifiers.push(CustomEventModifier {
                name: event.into(),
                listener: Rc::new(move |cx| {
                    if let Some(payload) = decode(cx.event().custom_data()) {
                        let _ = cb.try_call(payload);
                    }
                }),
            });
        }
        self
    }

    /// Routes the host's payload-less custom event `event` to `handler`.
    pub fn on_unit(mut self, event: &'static str, handler: Option<Callback<()>>) -> Self {
        if let Some(cb) = handler {
            self.modifiers.push(CustomEventModifier {
                name: event.into(),
                listener: Rc::new(move |_| {
                    let _ = cb.try_call(());
                }),
            });
        }
        self
    }

    /// Applies an optional static or reactive [`TypedStyle`] to the component's host node.
    pub fn style<M>(mut self, style: impl IntoOptProp<TypedStyle, M>) -> Self {
        self.style = style.into_opt_prop();
        self
    }

    /// Sets the component node's optional `DebugId::test_id` for UI tests and hot-patch targeting.
    pub fn test_id<M>(mut self, id: impl IntoOptTextProp<M>) -> Self {
        self.test_id = id.into_opt_text_prop();
        self
    }

    /// Extra modifiers (layout, accessibility, custom table rows) on the node.
    pub fn with(mut self, modifiers: ModifierList) -> Self {
        self.modifiers.extend_list(modifiers);
        self
    }

    /// NV children mounted inside the host component's child container.
    pub fn children(mut self, children: ChildrenFn) -> Self {
        self.children = Some(children);
        self
    }
}

fn into_style_prop(style: OptProp<TypedStyle>) -> Option<Prop<TypedStyle>> {
    match style {
        OptProp::Static(None) => None,
        OptProp::Static(Some(s)) => Some(Prop::Static(s)),
        OptProp::SignalSome(s) => Some(Prop::Signal(s)),
        OptProp::MemoSome(m) => Some(Prop::Memo(m)),
        other => Some(Prop::Derived(Box::new(move || other.get().unwrap_or_default()))),
    }
}

impl View for NativeComponentView {
    fn mount(self, cx: &mut MountCx<'_>, target: &mut ChildTarget<'_>) {
        let Self { name, encode, style, test_id, mut modifiers, children } = self;
        modifiers.push(table_value::<NativeComponentValue, _>(Prop::Derived(Box::new(move || {
            NativeComponentValue {
                component: name.to_owned(),
                props: encode().ok().map(|bytes| NativeComponentProps(bytes.into())),
            }
        }))));
        let style_prop = into_style_prop(style);
        match children {
            Some(children) => {
                let mut node = Node::new().test_id(test_id).with(modifiers).children(children);
                if let Some(style_prop) = style_prop {
                    node = node.style(style_prop);
                }
                node.mount(cx, target);
            }
            None => {
                let mut node = LeafNode::new().test_id(test_id).with(modifiers);
                if let Some(style_prop) = style_prop {
                    node = node.style(style_prop);
                }
                node.mount(cx, target);
            }
        }
    }
}
