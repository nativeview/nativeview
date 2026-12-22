//! Variant stack classification and unified `RulePredicate` codegen for `tw!` / `recipe!`.

use nativeview_style_syntax::{
    AnchoredFallback, BreakpointVariant, ColorSchemeVariant, ContainerVariant,
    EnvironmentVariant, GroupState, HasStateKind, InteractiveVariant, ParsedClass, PeerState,
    PlatformVariant, SemanticStateVariant, UtilityDecl, Variant,
};
use proc_macro2::Span;

use super::state_flag::StateFlag;
use super::transition_lower::is_motion_utility;

const MAX_CONTAINER_ATOMS: usize = 4;
const MAX_ATTR_ATOMS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrientationKind {
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContrastKind {
    More,
    Less,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ContainerAtomSpec {
    pub(crate) name: Option<String>,
    pub(crate) min_px: Option<u16>,
    pub(crate) max_px: Option<u16>,
    pub(crate) anchored: Option<AnchoredFallback>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetMatchSpec {
    pub(crate) name: Option<String>,
    pub(crate) states: Vec<StateFlag>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AttrAtomSpec {
    pub(crate) key: String,
    pub(crate) value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HasChildSpec {
    pub(crate) direct_only: bool,
    pub(crate) states: Vec<StateFlag>,
    pub(crate) attr: Option<AttrAtomSpec>,
}

/// Classified variant stack for a single [`ParsedClass`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ClassifiedVariants {
    /// Outer runtime theme/platform/env guards (evaluated via `if <cond> { ... }`).
    pub(crate) platforms: Vec<PlatformVariant>,
    pub(crate) color_schemes: Vec<ColorSchemeVariant>,
    pub(crate) rtl: Option<bool>,
    /// Viewport / preference / print / orientation / contrast / forced-colors `@media` bounds.
    pub(crate) media_min_px: Option<u16>,
    pub(crate) media_max_px: Option<u16>,
    pub(crate) media_reduced_motion: Option<bool>,
    pub(crate) media_pointer_coarse: Option<bool>,
    pub(crate) media_print: Option<bool>,
    pub(crate) media_orientation: Option<OrientationKind>,
    pub(crate) media_contrast: Option<ContrastKind>,
    pub(crate) media_forced_colors: Option<bool>,
    /// Temporary env promotion for motion utilities until Slice 2 moves them into `RowPatch`.
    pub(crate) env_reduced_motion: Option<bool>,
    pub(crate) env_pointer_coarse: Option<bool>,
    /// Up to 4 ancestor `@container` atoms (`@sm/a:@lg/b:*`).
    pub(crate) containers: Vec<ContainerAtomSpec>,
    /// Self interactive, semantic ARIA, and unnamed `GROUP_*` shorthand bits.
    pub(crate) states: Vec<StateFlag>,
    /// Named `group/<name>` or extended (`group-checked`, `group-selected`, `group-invalid`) match.
    pub(crate) group: Option<TargetMatchSpec>,
    /// Preceding-sibling `peer` / `peer/<name>` state match.
    pub(crate) peer: Option<TargetMatchSpec>,
    /// Up to 4 custom `data-*` attribute matchers.
    pub(crate) attrs: Vec<AttrAtomSpec>,
    /// Optional bounded `:has(...)` child/descendant matcher.
    pub(crate) has_child: Option<HasChildSpec>,
    /// Entry-transition `@starting-style` prefix (`starting:*`).
    pub(crate) is_starting: bool,
    /// `marker:` (CSS `::marker`): the class styles list item markers.
    pub(crate) is_marker: bool,
    /// Set when contradictory mutually-exclusive variants appear on the same class.
    pub(crate) impossible: bool,
}

impl ClassifiedVariants {
    /// Classifies and validates all variant prefixes attached to `cls`.
    pub(crate) fn from_class(cls: &ParsedClass, span: Span) -> syn::Result<Self> {
        let mut out = Self::default();
        for pv in &cls.variants {
            match &pv.kind {
                Variant::Interactive(iv) => out.push_state(match iv {
                    InteractiveVariant::Hover => StateFlag::Hover,
                    InteractiveVariant::Focus => StateFlag::Focus,
                    InteractiveVariant::FocusVisible => StateFlag::FocusVisible,
                    InteractiveVariant::FocusWithin => StateFlag::FocusWithin,
                    InteractiveVariant::Active => StateFlag::Active,
                    InteractiveVariant::Disabled => StateFlag::Disabled,
                    InteractiveVariant::DragOver => StateFlag::DragOver,
                }),
                Variant::SemanticState(sv) => out.push_state(match sv {
                    SemanticStateVariant::Open => StateFlag::Open,
                    SemanticStateVariant::Checked => StateFlag::Checked,
                    SemanticStateVariant::Indeterminate => StateFlag::Indeterminate,
                    SemanticStateVariant::Selected => StateFlag::Selected,
                    SemanticStateVariant::Invalid => StateFlag::Invalid,
                    SemanticStateVariant::ReadOnly => StateFlag::ReadOnly,
                    SemanticStateVariant::Pressed => StateFlag::Pressed,
                    SemanticStateVariant::Busy => StateFlag::Busy,
                    SemanticStateVariant::Required => StateFlag::Required,
                    SemanticStateVariant::Current => StateFlag::Current,
                    SemanticStateVariant::HasPopup => StateFlag::HasPopup,
                }),
                Variant::Group(gv) => out.push_group(gv.name.as_deref(), gv.state, span)?,
                Variant::Peer(pv) => out.push_peer(pv.name.as_deref(), pv.state, span)?,
                Variant::DataAttr(da) => out.push_attr(&da.key, da.value.as_deref(), span)?,
                Variant::Has(hv) => out.push_has(hv, span)?,
                Variant::ColorScheme(cs) => {
                    if !out.color_schemes.contains(cs) {
                        out.color_schemes.push(*cs);
                    }
                }
                Variant::Platform(p) => {
                    if !out.platforms.contains(p) {
                        out.platforms.push(*p);
                    }
                }
                Variant::Breakpoint(bp) => apply_breakpoint(&mut out, *bp),
                Variant::Container(cv) => out.push_container(cv, span)?,
                Variant::Environment(ev) => match ev {
                    EnvironmentVariant::Rtl => {
                        set_eq_or_impossible(&mut out.rtl, true, &mut out.impossible)
                    }
                    EnvironmentVariant::Ltr => {
                        set_eq_or_impossible(&mut out.rtl, false, &mut out.impossible)
                    }
                    EnvironmentVariant::MotionReduce => {
                        set_eq_or_impossible(&mut out.media_reduced_motion, true, &mut out.impossible)
                    }
                    EnvironmentVariant::MotionSafe => {
                        set_eq_or_impossible(&mut out.media_reduced_motion, false, &mut out.impossible)
                    }
                    EnvironmentVariant::PointerCoarse => {
                        set_eq_or_impossible(&mut out.media_pointer_coarse, true, &mut out.impossible)
                    }
                    EnvironmentVariant::PointerFine => {
                        set_eq_or_impossible(&mut out.media_pointer_coarse, false, &mut out.impossible)
                    }
                    EnvironmentVariant::Print => {
                        set_eq_or_impossible(&mut out.media_print, true, &mut out.impossible)
                    }
                    EnvironmentVariant::NotPrint => {
                        set_eq_or_impossible(&mut out.media_print, false, &mut out.impossible)
                    }
                    EnvironmentVariant::Portrait => set_eq_or_impossible(
                        &mut out.media_orientation,
                        OrientationKind::Portrait,
                        &mut out.impossible,
                    ),
                    EnvironmentVariant::Landscape => set_eq_or_impossible(
                        &mut out.media_orientation,
                        OrientationKind::Landscape,
                        &mut out.impossible,
                    ),
                    EnvironmentVariant::ContrastMore => set_eq_or_impossible(
                        &mut out.media_contrast,
                        ContrastKind::More,
                        &mut out.impossible,
                    ),
                    EnvironmentVariant::ContrastLess => set_eq_or_impossible(
                        &mut out.media_contrast,
                        ContrastKind::Less,
                        &mut out.impossible,
                    ),
                    EnvironmentVariant::ForcedColors => {
                        set_eq_or_impossible(&mut out.media_forced_colors, true, &mut out.impossible)
                    }
                },
                Variant::Starting => out.is_starting = true,
                Variant::Marker => out.is_marker = true,
            }
        }

        if let (Some(min), Some(max)) = (out.media_min_px, out.media_max_px)
            && min > max
        {
            out.impossible = true;
        }
        for c in &out.containers {
            if let (Some(min), Some(max)) = (c.min_px, c.max_px)
                && min > max
            {
                out.impossible = true;
            }
        }

        out.promote_motion_env_preferences(&cls.utility);
        Ok(out)
    }

    fn promote_motion_env_preferences(&mut self, utility: &UtilityDecl) {
        let motion_only_env = is_motion_utility(utility)
            && !self.has_state()
            && self.containers.is_empty()
            && self.media_min_px.is_none()
            && self.media_max_px.is_none()
            && self.media_print.is_none()
            && self.media_orientation.is_none()
            && self.media_contrast.is_none()
            && self.media_forced_colors.is_none();
        if motion_only_env {
            self.env_reduced_motion = self.media_reduced_motion.take();
            self.env_pointer_coarse = self.media_pointer_coarse.take();
        }
    }

    fn push_state(&mut self, flag: StateFlag) {
        if !self.states.contains(&flag) {
            self.states.push(flag);
        }
    }

    fn push_group(
        &mut self,
        name: Option<&str>,
        state: GroupState,
        span: Span,
    ) -> syn::Result<()> {
        let shorthand = match state {
            GroupState::Hover => Some(StateFlag::GroupHover),
            GroupState::Focus => Some(StateFlag::GroupFocus),
            GroupState::FocusVisible => Some(StateFlag::GroupFocusVisible),
            GroupState::FocusWithin => Some(StateFlag::GroupFocusWithin),
            GroupState::Active => Some(StateFlag::GroupActive),
            GroupState::Open => Some(StateFlag::GroupOpen),
            GroupState::Disabled => Some(StateFlag::GroupDisabled),
            GroupState::Checked | GroupState::Selected | GroupState::Invalid => None,
        };
        let target_bit = match state {
            GroupState::Hover => StateFlag::Hover,
            GroupState::Focus => StateFlag::Focus,
            GroupState::FocusVisible => StateFlag::FocusVisible,
            GroupState::FocusWithin => StateFlag::FocusWithin,
            GroupState::Active => StateFlag::Active,
            GroupState::Open => StateFlag::Open,
            GroupState::Checked => StateFlag::Checked,
            GroupState::Selected => StateFlag::Selected,
            GroupState::Invalid => StateFlag::Invalid,
            GroupState::Disabled => StateFlag::Disabled,
        };

        if name.is_none() && self.group.is_none()
            && let Some(sh) = shorthand
        {
            self.push_state(sh);
            return Ok(());
        }

        // Migrate any earlier unnamed `GROUP_*` shorthand bits when combining with an unnamed
        // extended group state, or error if combining with a different named group.
        let mut promoted_unnamed = Vec::new();
        self.states.retain(|&f| {
            if let Some(bit) = f.to_target_bit() {
                promoted_unnamed.push(bit);
                false
            } else {
                true
            }
        });
        if !promoted_unnamed.is_empty() {
            if name.is_some() {
                return Err(syn::Error::new(
                    span,
                    "cannot combine unnamed `group-*` with named `group-*/<name>` on a single utility class",
                ));
            }
            let entry = self.group.get_or_insert_with(|| TargetMatchSpec {
                name: None,
                states: Vec::new(),
            });
            for bit in promoted_unnamed {
                if !entry.states.contains(&bit) {
                    entry.states.push(bit);
                }
            }
        }

        match &mut self.group {
            Some(existing) => {
                if existing.name.as_deref() != name {
                    return Err(syn::Error::new(
                        span,
                        format!(
                            "conflicting `group` scopes `{}` and `{}` on the same utility class",
                            existing.name.as_deref().unwrap_or("<unnamed>"),
                            name.unwrap_or("<unnamed>")
                        ),
                    ));
                }
                if !existing.states.contains(&target_bit) {
                    existing.states.push(target_bit);
                }
            }
            None => {
                self.group = Some(TargetMatchSpec {
                    name: name.map(str::to_owned),
                    states: vec![target_bit],
                });
            }
        }
        Ok(())
    }

    fn push_peer(&mut self, name: Option<&str>, state: PeerState, span: Span) -> syn::Result<()> {
        let bit = match state {
            PeerState::Hover => StateFlag::Hover,
            PeerState::Focus => StateFlag::Focus,
            PeerState::FocusVisible => StateFlag::FocusVisible,
            PeerState::FocusWithin => StateFlag::FocusWithin,
            PeerState::Active => StateFlag::Active,
            PeerState::Checked => StateFlag::Checked,
            PeerState::Indeterminate => StateFlag::Indeterminate,
            PeerState::Selected => StateFlag::Selected,
            PeerState::Invalid => StateFlag::Invalid,
            PeerState::Disabled => StateFlag::Disabled,
            PeerState::Open => StateFlag::Open,
        };
        match &mut self.peer {
            Some(existing) => {
                if existing.name.as_deref() != name {
                    return Err(syn::Error::new(
                        span,
                        format!(
                            "conflicting `peer` scopes `{}` and `{}` on the same utility class",
                            existing.name.as_deref().unwrap_or("<unnamed>"),
                            name.unwrap_or("<unnamed>")
                        ),
                    ));
                }
                if !existing.states.contains(&bit) {
                    existing.states.push(bit);
                }
            }
            None => {
                self.peer = Some(TargetMatchSpec {
                    name: name.map(str::to_owned),
                    states: vec![bit],
                });
            }
        }
        Ok(())
    }

    fn push_attr(&mut self, key: &str, value: Option<&str>, span: Span) -> syn::Result<()> {
        let atom = AttrAtomSpec {
            key: key.to_owned(),
            value: value.map(str::to_owned),
        };
        if self.attrs.contains(&atom) {
            return Ok(());
        }
        if self.attrs.len() >= MAX_ATTR_ATOMS {
            return Err(syn::Error::new(
                span,
                format!("too many `data-[...]` predicates on one class (maximum is {MAX_ATTR_ATOMS})"),
            ));
        }
        self.attrs.push(atom);
        Ok(())
    }

    fn push_has(
        &mut self,
        hv: &nativeview_style_syntax::HasVariant,
        span: Span,
    ) -> syn::Result<()> {
        let state_flag = hv.state.map(|s| match s {
            HasStateKind::Hover => StateFlag::Hover,
            HasStateKind::Focus => StateFlag::Focus,
            HasStateKind::FocusVisible => StateFlag::FocusVisible,
            HasStateKind::FocusWithin => StateFlag::FocusWithin,
            HasStateKind::Active => StateFlag::Active,
            HasStateKind::Disabled => StateFlag::Disabled,
            HasStateKind::Open => StateFlag::Open,
            HasStateKind::Checked => StateFlag::Checked,
            HasStateKind::Indeterminate => StateFlag::Indeterminate,
            HasStateKind::Selected => StateFlag::Selected,
            HasStateKind::Invalid => StateFlag::Invalid,
            HasStateKind::ReadOnly => StateFlag::ReadOnly,
            HasStateKind::Pressed => StateFlag::Pressed,
            HasStateKind::Busy => StateFlag::Busy,
            HasStateKind::Required => StateFlag::Required,
            HasStateKind::Current => StateFlag::Current,
            HasStateKind::HasPopup => StateFlag::HasPopup,
        });
        let attr = hv.attr.as_ref().map(|a| AttrAtomSpec {
            key: a.key.clone(),
            value: a.value.clone(),
        });

        match &mut self.has_child {
            None => {
                self.has_child = Some(HasChildSpec {
                    direct_only: hv.direct_only,
                    states: state_flag.into_iter().collect(),
                    attr,
                });
            }
            Some(existing) => {
                if existing.direct_only != hv.direct_only {
                    return Err(syn::Error::new(
                        span,
                        "cannot combine direct (`has-[> ...]`) and descendant (`has-[...]`) predicates on a single utility class",
                    ));
                }
                if let Some(f) = state_flag
                    && !existing.states.contains(&f)
                {
                    existing.states.push(f);
                }
                if let Some(a) = attr {
                    if existing.attr.as_ref().is_some_and(|prev| prev != &a) {
                        return Err(syn::Error::new(
                            span,
                            "at most one `data-*` attribute matcher is supported inside `has-[...]` on a single utility class",
                        ));
                    }
                    existing.attr = Some(a);
                }
            }
        }
        Ok(())
    }

    fn push_container(&mut self, cv: &ContainerVariant, span: Span) -> syn::Result<()> {
        match cv {
            ContainerVariant::Size { query, name } => {
                let atom = self.find_or_push_container(name.as_deref(), span)?;
                let px = px_to_u16(query.width_px());
                if query.is_max() {
                    let bound = px.saturating_sub(1);
                    atom.max_px = Some(atom.max_px.map_or(bound, |prev| prev.min(bound)));
                } else {
                    atom.min_px = Some(atom.min_px.map_or(px, |prev| prev.max(px)));
                }
            }
            ContainerVariant::Anchored(fb) => {
                let conflict = {
                    let atom = self.find_or_push_container(None, span)?;
                    let c = atom.anchored.is_some_and(|prev| prev != *fb);
                    atom.anchored = Some(*fb);
                    c
                };
                if conflict {
                    self.impossible = true;
                }
            }
        }
        Ok(())
    }

    fn find_or_push_container(
        &mut self,
        name: Option<&str>,
        span: Span,
    ) -> syn::Result<&mut ContainerAtomSpec> {
        if let Some(idx) = self.containers.iter().position(|c| c.name.as_deref() == name) {
            return Ok(&mut self.containers[idx]);
        }
        if self.containers.len() >= MAX_CONTAINER_ATOMS {
            return Err(syn::Error::new(
                span,
                format!("too many distinct `@container` predicates on one class (maximum is {MAX_CONTAINER_ATOMS})"),
            ));
        }
        self.containers.push(ContainerAtomSpec {
            name: name.map(str::to_owned),
            ..ContainerAtomSpec::default()
        });
        Ok(self.containers.last_mut().expect("just pushed"))
    }

    /// Returns `true` if any variant requires evaluating `__nv_theme` or `__nv_env`.
    pub(crate) fn needs_theme_or_env(&self) -> bool {
        if self.impossible {
            return false;
        }
        !self.platforms.is_empty()
            || !self.color_schemes.is_empty()
            || self.rtl.is_some()
            || self.env_reduced_motion.is_some()
            || self.env_pointer_coarse.is_some()
    }

    pub(crate) fn has_state(&self) -> bool {
        !self.states.is_empty()
            || self.group.is_some()
            || self.peer.is_some()
            || !self.attrs.is_empty()
            || self.has_child.is_some()
    }

    pub(crate) fn has_media(&self) -> bool {
        self.media_min_px.is_some()
            || self.media_max_px.is_some()
            || self.media_reduced_motion.is_some()
            || self.media_pointer_coarse.is_some()
            || self.media_print.is_some()
            || self.media_orientation.is_some()
            || self.media_contrast.is_some()
            || self.media_forced_colors.is_some()
    }

    pub(crate) fn has_rule_predicate(&self) -> bool {
        self.has_media() || !self.containers.is_empty() || self.has_state()
    }
}

fn px_to_u16(px: f32) -> u16 {
    if !px.is_finite() || px <= 0.0 {
        0
    } else if px >= f32::from(u16::MAX) {
        u16::MAX
    } else {
        px.round() as u16
    }
}

fn apply_breakpoint(out: &mut ClassifiedVariants, bp: BreakpointVariant) {
    let px = px_to_u16(bp.width_px());
    if bp.is_max() {
        let bound = px.saturating_sub(1);
        out.media_max_px = Some(out.media_max_px.map_or(bound, |prev| prev.min(bound)));
    } else {
        out.media_min_px = Some(out.media_min_px.map_or(px, |prev| prev.max(px)));
    }
}

fn set_eq_or_impossible<T: Copy + PartialEq>(slot: &mut Option<T>, val: T, impossible: &mut bool) {
    if let Some(prev) = *slot
        && prev != val
    {
        *impossible = true;
    }
    *slot = Some(val);
}
