//! Internal declaration macros for [`super::ext::StylePatchExt`].

macro_rules! patch_set {
    ($($(#[$doc:meta])* $name:ident($arg:ident: $ty:ty) => $prop:expr, $val:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, $arg: $ty) -> Self { self.row_patch_mut().set($prop, $val); self }
        )+
    };
}

macro_rules! patch_res {
    ($($(#[$doc:meta])* $name:ident => $prop:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, id: ResourceId) -> Self { self.row_patch_mut().set_res_id($prop, id); self }
        )+
    };
}

macro_rules! patch_semantic_color {
    ($($(#[$doc:meta])* $name:ident => $prop:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, role: SemanticColor, alpha: Option<f32>) -> Self {
                let slot = match alpha {
                    Some(a) => SemanticColorSlot::role_alpha(role.index() as u8, a),
                    None => SemanticColorSlot::role(role.index() as u8),
                };
                self.row_patch_mut().set_semantic_color($prop, slot);
                self
            }
        )+
    };
}

macro_rules! patch_const {
    ($($(#[$doc:meta])* $name:ident => $prop:expr, $val:expr;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self) -> Self { self.row_patch_mut().set($prop, $val); self }
        )+
    };
}

macro_rules! patch_multi {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) => |$p:ident| $body:block;)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(mut self, $($arg: $ty),*) -> Self { let $p = self.row_patch_mut(); $body; self }
        )+
    };
}

macro_rules! patch_alias {
    ($($(#[$doc:meta])* $name:ident($($arg:ident: $ty:ty),*) => $target:ident($($val:expr),*);)+) => {
        $(
            $(#[$doc])*
            #[inline]
            fn $name(self, $($arg: $ty),*) -> Self { self.$target($($val),*) }
        )+
    };
}
