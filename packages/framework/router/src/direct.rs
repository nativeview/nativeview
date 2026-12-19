//! Direct-FFI stateful Rust service implementing [`crate::spec::RouterHybrid`] over
//! [`crate::RouterState`], [`crate::GuardChain`], [`crate::DeepLinkConfig`], and
//! [`crate::nav_codec`].
//!
//! Locks are always dropped before pushing EXT-3 `route_changed` events so re-entrant event
//! listeners can safely query router state without deadlocking.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use nativeview_abi::NvModStatus;

use crate::deeplink::{DeepLinkConfig as CoreDeepLinkConfig, DeepLinkOrigin as CoreDeepLinkOrigin};
use crate::guard::{GuardDecision, NavigationContext, NavigationGuard};
use crate::nav_codec::{decode_nav_packet, encode_nav_packet, NavPacket as CoreNavPacket};
use crate::query::{percent_decode, split_uri, QueryParams};
use crate::route::{normalize_path, Routable};
use crate::spec::{
    push_router_route_changed, DeepLinkConfig, DeepLinkOriginKind, ExtractedDeepLink, GuardRule,
    GuardRuleAction, NavPacket, NavigationAction, NavigationCheckResult, RouteParam, RoutePattern,
    RouteSnapshot, RouterHandle, RouterHybrid,
};
use crate::stack::{
    NavigationAction as CoreNavAction, NavigationError, RouterState,
};

#[derive(Debug, Clone, PartialEq, Eq)]
enum PatternSegment {
    Static(String),
    Param(String),
    Wildcard(String),
}

#[derive(Debug, Clone)]
struct CompiledPattern {
    name: String,
    title: String,
    segments: Vec<PatternSegment>,
}

impl CompiledPattern {
    fn compile(spec: &RoutePattern) -> Result<Self, NvModStatus> {
        if spec.name.is_empty() || spec.pattern.is_empty() {
            return Err(NvModStatus::InvalidArg);
        }
        let norm = normalize_path(&spec.pattern).ok_or(NvModStatus::InvalidArg)?;
        let mut segments = Vec::new();
        if norm != "/" {
            let parts: Vec<&str> = norm.trim_start_matches('/').split('/').collect();
            for (idx, part) in parts.iter().enumerate() {
                if let Some(name) = part.strip_prefix('*') {
                    if name.is_empty() || idx + 1 != parts.len() {
                        return Err(NvModStatus::InvalidArg);
                    }
                    segments.push(PatternSegment::Wildcard(name.to_owned()));
                } else if let Some(name) = part.strip_prefix(':') {
                    if name.is_empty() {
                        return Err(NvModStatus::InvalidArg);
                    }
                    segments.push(PatternSegment::Param(name.to_owned()));
                } else {
                    segments.push(PatternSegment::Static((*part).to_owned()));
                }
            }
        }
        Ok(Self {
            name: spec.name.clone(),
            title: spec.title.clone(),
            segments,
        })
    }

    fn match_path(&self, normalized_path: &str) -> Option<Vec<RouteParam>> {
        let path_parts: Vec<&str> = if normalized_path == "/" {
            Vec::new()
        } else {
            normalized_path.trim_start_matches('/').split('/').collect()
        };
        let mut params = Vec::new();
        for (idx, seg) in self.segments.iter().enumerate() {
            match seg {
                PatternSegment::Wildcard(name) => {
                    if idx > path_parts.len() {
                        return None;
                    }
                    let rest = path_parts[idx..].join("/");
                    let decoded = percent_decode(&rest).ok()?.into_owned();
                    params.push(RouteParam {
                        key: name.clone(),
                        value: decoded,
                    });
                    return Some(params);
                }
                PatternSegment::Param(name) => {
                    let raw = *path_parts.get(idx)?;
                    if raw.is_empty() {
                        return None;
                    }
                    let decoded = percent_decode(raw).ok()?.into_owned();
                    params.push(RouteParam {
                        key: name.clone(),
                        value: decoded,
                    });
                }
                PatternSegment::Static(lit) => {
                    if path_parts.get(idx).copied() != Some(lit.as_str()) {
                        return None;
                    }
                }
            }
        }
        if path_parts.len() == self.segments.len() {
            Some(params)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DynamicRoute {
    uri: String,
    normalized_path: String,
    pattern_name: String,
    title: String,
    params: Vec<RouteParam>,
    query: Vec<RouteParam>,
    fragment: Option<String>,
}

impl Routable for DynamicRoute {
    fn to_path(&self) -> String {
        self.uri.clone()
    }

    fn parse_path(path: &str, query: &QueryParams) -> Option<Self> {
        let normalized_path = normalize_path(path)?;
        let q_vec: Vec<RouteParam> = query
            .iter()
            .map(|(k, v)| RouteParam {
                key: k.to_owned(),
                value: v.to_owned(),
            })
            .collect();
        let frag = query.fragment().map(ToOwned::to_owned);
        let uri = query.append_to_path(&normalized_path);
        Some(Self {
            uri,
            normalized_path,
            pattern_name: String::new(),
            title: String::new(),
            params: Vec::new(),
            query: q_vec,
            fragment: frag,
        })
    }
}

fn parse_dynamic_route(
    patterns: &[CompiledPattern],
    raw_uri: &str,
) -> Result<DynamicRoute, NvModStatus> {
    if raw_uri.is_empty() {
        return Err(NvModStatus::InvalidArg);
    }
    let parts = split_uri(raw_uri);
    let normalized_path = normalize_path(parts.path).ok_or(NvModStatus::InvalidArg)?;
    let qp = QueryParams::parse_parts(parts.raw_query, parts.raw_fragment)
        .map_err(|_| NvModStatus::InvalidArg)?;
    let query: Vec<RouteParam> = qp
        .iter()
        .map(|(k, v)| RouteParam {
            key: k.to_owned(),
            value: v.to_owned(),
        })
        .collect();
    let fragment = qp.fragment().map(ToOwned::to_owned);
    let uri = qp.append_to_path(&normalized_path);

    let mut pattern_name = String::new();
    let mut title = String::new();
    let mut params = Vec::new();
    for pat in patterns {
        if let Some(matched) = pat.match_path(&normalized_path) {
            pattern_name = pat.name.clone();
            title = pat.title.clone();
            params = matched;
            break;
        }
    }
    if !patterns.is_empty() && pattern_name.is_empty() {
        return Err(NvModStatus::NotFound);
    }
    Ok(DynamicRoute {
        uri,
        normalized_path,
        pattern_name,
        title,
        params,
        query,
        fragment,
    })
}

/// Declarative EXT-6 guard rule adapter running synchronously inside Rust's `GuardChain`.
struct DeclarativeRuleGuard {
    rule: GuardRule,
    patterns: Arc<Vec<CompiledPattern>>,
}

impl NavigationGuard<DynamicRoute> for DeclarativeRuleGuard {
    fn check(&self, ctx: &NavigationContext<'_, DynamicRoute>) -> GuardDecision<DynamicRoute> {
        let pat_ok = self.rule.match_pattern.is_empty()
            || ctx.to.pattern_name == self.rule.match_pattern;
        let prefix_ok = self.rule.match_path_prefix.is_empty()
            || ctx.to.normalized_path == self.rule.match_path_prefix
            || ctx.to.normalized_path.starts_with(&self.rule.match_path_prefix);
        if !pat_ok || !prefix_ok {
            return GuardDecision::Allow;
        }
        match self.rule.action {
            GuardRuleAction::Allow => GuardDecision::Allow,
            GuardRuleAction::Block => GuardDecision::Block,
            GuardRuleAction::Redirect => {
                match parse_dynamic_route(&self.patterns, &self.rule.redirect_uri) {
                    Ok(target) => GuardDecision::Redirect(target),
                    Err(_) => GuardDecision::Block,
                }
            }
        }
    }
}

struct RouterEntry {
    patterns: Arc<Vec<CompiledPattern>>,
    state: RouterState<DynamicRoute>,
}

impl RouterEntry {
    fn snapshot(&self) -> RouteSnapshot {
        let cur = self.state.current_route();
        RouteSnapshot {
            uri: cur.uri.clone(),
            pattern_name: cur.pattern_name.clone(),
            title: cur.title.clone(),
            params: cur.params.clone(),
            query: cur.query.clone(),
            fragment: cur.fragment.clone(),
            can_go_back: self.state.can_go_back(),
            can_go_forward: self.state.can_go_forward(),
            depth: u32::try_from(self.state.depth()).unwrap_or(u32::MAX),
            active_modal_uri: self.state.active_modal().map(|m| m.route.uri.clone()),
        }
    }
}

struct RouterEngineInner {
    next_id: u64,
    routers: HashMap<u64, RouterEntry>,
}

impl Default for RouterEngineInner {
    fn default() -> Self {
        Self {
            next_id: 1,
            routers: HashMap::new(),
        }
    }
}

/// Thread-safe stateful Direct-FFI router engine managing live routers, declarative guard rules,
/// deep-link extraction, binary `NavPacket` codecs, and retained `route_changed` push events.
#[derive(Clone, Default)]
pub struct DirectRouterEngine {
    inner: Arc<Mutex<RouterEngineInner>>,
}

impl DirectRouterEngine {
    /// Creates a new empty [`DirectRouterEngine`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, RouterEngineInner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn run_transition(
        &self,
        router: RouterHandle,
        op: impl FnOnce(&mut RouterEntry) -> Result<CoreNavAction, NvModStatus>,
    ) -> Result<RouteSnapshot, NvModStatus> {
        let (action, snap) = {
            let mut inner = self.lock_inner();
            let entry = inner.routers.get_mut(&router.raw()).ok_or(NvModStatus::NullHandle)?;
            let core_action = op(entry)?;
            (map_nav_action_from_core(core_action), entry.snapshot())
        };
        let _ = push_router_route_changed(router.raw(), action, snap.clone());
        Ok(snap)
    }
}

#[inline]
fn map_nav_action_from_core(a: CoreNavAction) -> NavigationAction {
    match a {
        CoreNavAction::Snapshot => NavigationAction::Snapshot,
        CoreNavAction::Push => NavigationAction::Push,
        CoreNavAction::Replace => NavigationAction::Replace,
        CoreNavAction::Pop => NavigationAction::Pop,
        CoreNavAction::PopToRoot => NavigationAction::PopToRoot,
        CoreNavAction::SwitchTab => NavigationAction::SwitchTab,
        CoreNavAction::DeepLink => NavigationAction::DeepLink,
        CoreNavAction::OpenModal => NavigationAction::OpenModal,
        CoreNavAction::DismissModal => NavigationAction::DismissModal,
    }
}

#[inline]
fn map_nav_action_to_core(a: NavigationAction) -> CoreNavAction {
    match a {
        NavigationAction::Snapshot => CoreNavAction::Snapshot,
        NavigationAction::Push => CoreNavAction::Push,
        NavigationAction::Replace => CoreNavAction::Replace,
        NavigationAction::Pop => CoreNavAction::Pop,
        NavigationAction::PopToRoot => CoreNavAction::PopToRoot,
        NavigationAction::SwitchTab => CoreNavAction::SwitchTab,
        NavigationAction::DeepLink => CoreNavAction::DeepLink,
        NavigationAction::OpenModal => CoreNavAction::OpenModal,
        NavigationAction::DismissModal => CoreNavAction::DismissModal,
    }
}

#[inline]
fn map_nav_error(err: NavigationError) -> NvModStatus {
    match err {
        NavigationError::Blocked => NvModStatus::PermissionDenied,
        NavigationError::RedirectCycle { .. }
        | NavigationError::CannotPopRoot
        | NavigationError::HistoryOutOfBounds { .. }
        | NavigationError::NoActiveModal
        | NavigationError::UnknownTab
        | NavigationError::InvalidTabConfig(_) => NvModStatus::InvalidArg,
    }
}

fn build_core_deeplink_config(cfg: &DeepLinkConfig) -> CoreDeepLinkConfig {
    let mut out = CoreDeepLinkConfig::new()
        .allow_http(cfg.allow_http)
        .allow_web_paths(cfg.allow_web_paths)
        .require_base_prefix(cfg.require_base_prefix);
    for s in &cfg.schemes {
        out = out.with_scheme(s);
    }
    for h in &cfg.scheme_hosts {
        out = out.with_scheme_host(h);
    }
    for h in &cfg.universal_hosts {
        out = out.with_universal_host(h);
    }
    if let Some(prefix) = &cfg.base_prefix {
        out = out.with_base_prefix(prefix);
    }
    out
}

impl RouterHybrid for DirectRouterEngine {
    fn create_router(
        &mut self,
        patterns: Vec<RoutePattern>,
        initial_uri: &str,
    ) -> Result<RouterHandle, NvModStatus> {
        let mut compiled = Vec::with_capacity(patterns.len());
        for p in &patterns {
            compiled.push(CompiledPattern::compile(p)?);
        }
        let initial = parse_dynamic_route(&compiled, initial_uri)?;
        let patterns_arc = Arc::new(compiled);
        let state = RouterState::new(initial);
        let (id, snap) = {
            let mut inner = self.lock_inner();
            let id = inner.next_id;
            inner.next_id = inner.next_id.checked_add(1).ok_or(NvModStatus::InternalError)?;
            let entry = RouterEntry {
                patterns: patterns_arc,
                state,
            };
            let snap = entry.snapshot();
            inner.routers.insert(id, entry);
            (id, snap)
        };
        let _ = push_router_route_changed(id, NavigationAction::Snapshot, snap);
        Ok(RouterHandle(id))
    }

    fn destroy_router(&mut self, router: RouterHandle) -> Result<(), NvModStatus> {
        let mut inner = self.lock_inner();
        if inner.routers.remove(&router.raw()).is_some() {
            Ok(())
        } else {
            Err(NvModStatus::NullHandle)
        }
    }

    fn live_router_count(&mut self) -> u32 {
        let inner = self.lock_inner();
        u32::try_from(inner.routers.len()).unwrap_or(u32::MAX)
    }

    fn current(&mut self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.routers.get(&router.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.snapshot())
    }

    fn can_go_back(&mut self, router: RouterHandle) -> Result<bool, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.routers.get(&router.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.state.can_go_back())
    }

    fn can_go_forward(&mut self, router: RouterHandle) -> Result<bool, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.routers.get(&router.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(entry.state.can_go_forward())
    }

    fn stack_depth(&mut self, router: RouterHandle) -> Result<u32, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.routers.get(&router.raw()).ok_or(NvModStatus::NullHandle)?;
        Ok(u32::try_from(entry.state.depth()).unwrap_or(u32::MAX))
    }

    fn set_guard_rules(
        &mut self,
        router: RouterHandle,
        rules: Vec<GuardRule>,
    ) -> Result<(), NvModStatus> {
        let mut inner = self.lock_inner();
        let entry = inner.routers.get_mut(&router.raw()).ok_or(NvModStatus::NullHandle)?;
        entry.state.guards_mut().clear();
        for rule in rules {
            if rule.action == GuardRuleAction::Redirect && rule.redirect_uri.is_empty() {
                return Err(NvModStatus::InvalidArg);
            }
            entry.state.add_guard(DeclarativeRuleGuard {
                rule,
                patterns: Arc::clone(&entry.patterns),
            });
        }
        Ok(())
    }

    fn check_navigation(
        &mut self,
        router: RouterHandle,
        uri: &str,
    ) -> Result<NavigationCheckResult, NvModStatus> {
        let inner = self.lock_inner();
        let entry = inner.routers.get(&router.raw()).ok_or(NvModStatus::NullHandle)?;
        let candidate = parse_dynamic_route(&entry.patterns, uri)?;
        let outcome = entry.state.guards().evaluate(
            Some(entry.state.current_route()),
            candidate,
            CoreNavAction::Push,
        );
        match outcome {
            crate::guard::GuardOutcome::Allowed(r) => Ok(NavigationCheckResult {
                decision: GuardRuleAction::Allow,
                resolved_uri: r.uri,
                pattern_name: r.pattern_name,
                redirect_hops: 0,
            }),
            crate::guard::GuardOutcome::Redirected { route, hops } => Ok(NavigationCheckResult {
                decision: GuardRuleAction::Redirect,
                resolved_uri: route.uri,
                pattern_name: route.pattern_name,
                redirect_hops: u32::try_from(hops).unwrap_or(u32::MAX),
            }),
            crate::guard::GuardOutcome::Blocked => Ok(NavigationCheckResult {
                decision: GuardRuleAction::Block,
                resolved_uri: String::new(),
                pattern_name: String::new(),
                redirect_hops: 0,
            }),
            crate::guard::GuardOutcome::RedirectCycle { .. } => Err(NvModStatus::InvalidArg),
        }
    }

    fn push(&mut self, router: RouterHandle, uri: &str) -> Result<RouteSnapshot, NvModStatus> {
        self.run_transition(router, |entry| {
            let target = parse_dynamic_route(&entry.patterns, uri)?;
            entry.state.push(target).map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn replace(&mut self, router: RouterHandle, uri: &str) -> Result<RouteSnapshot, NvModStatus> {
        self.run_transition(router, |entry| {
            let target = parse_dynamic_route(&entry.patterns, uri)?;
            entry.state.replace(target).map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn pop(&mut self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus> {
        self.run_transition(router, |entry| {
            entry.state.pop().map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn pop_to_root(&mut self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus> {
        self.run_transition(router, |entry| {
            entry.state.pop_to_root().map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn go(&mut self, router: RouterHandle, delta: i32) -> Result<RouteSnapshot, NvModStatus> {
        self.run_transition(router, |entry| {
            entry.state.go(delta as isize).map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn open_modal(&mut self, router: RouterHandle, uri: &str) -> Result<RouteSnapshot, NvModStatus> {
        self.run_transition(router, |entry| {
            let target = parse_dynamic_route(&entry.patterns, uri)?;
            entry.state.open_modal(target).map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn dismiss_modal(&mut self, router: RouterHandle) -> Result<RouteSnapshot, NvModStatus> {
        self.run_transition(router, |entry| {
            entry.state.dismiss_modal().map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn apply_deep_link(
        &mut self,
        router: RouterHandle,
        config: DeepLinkConfig,
        raw_uri: &str,
    ) -> Result<RouteSnapshot, NvModStatus> {
        let core_cfg = build_core_deeplink_config(&config);
        let (path, qp, _origin) = core_cfg.extract(raw_uri).map_err(|_| NvModStatus::InvalidArg)?;
        let full_uri = qp.append_to_path(&path);
        self.run_transition(router, |entry| {
            let target = parse_dynamic_route(&entry.patterns, &full_uri)?;
            entry.state.apply_deep_link(target).map(|tr| tr.action).map_err(map_nav_error)
        })
    }

    fn extract_deep_link(
        &mut self,
        config: DeepLinkConfig,
        raw_uri: &str,
    ) -> Result<ExtractedDeepLink, NvModStatus> {
        let core_cfg = build_core_deeplink_config(&config);
        let (path, qp, origin) = core_cfg.extract(raw_uri).map_err(|_| NvModStatus::InvalidArg)?;
        let query = qp
            .iter()
            .map(|(k, v)| RouteParam {
                key: k.to_owned(),
                value: v.to_owned(),
            })
            .collect();
        let fragment = qp.fragment().map(ToOwned::to_owned);
        let (origin_kind, scheme, host) = match origin {
            CoreDeepLinkOrigin::CustomScheme(s) => (DeepLinkOriginKind::CustomScheme, Some(s), None),
            CoreDeepLinkOrigin::UniversalLink { scheme, host } => {
                (DeepLinkOriginKind::UniversalLink, Some(scheme), Some(host))
            }
            CoreDeepLinkOrigin::WebPath => (DeepLinkOriginKind::WebPath, None, None),
        };
        Ok(ExtractedDeepLink {
            path,
            query,
            fragment,
            origin: origin_kind,
            scheme,
            host,
        })
    }

    fn encode_nav_packet(&mut self, packet: NavPacket) -> Result<Vec<u8>, NvModStatus> {
        let core_pkt = CoreNavPacket {
            action: map_nav_action_to_core(packet.action),
            can_go_back: packet.can_go_back,
            can_go_forward: packet.can_go_forward,
            is_modal: packet.is_modal,
            stack_depth: packet.stack_depth,
            active_tab_index: packet.active_tab_index,
            uri: packet.uri,
            tab_id: packet.tab_id,
        };
        encode_nav_packet(core_pkt.as_ref()).map_err(|_| NvModStatus::InvalidArg)
    }

    fn decode_nav_packet(&mut self, bytes: &[u8]) -> Result<NavPacket, NvModStatus> {
        let core_pkt = decode_nav_packet(bytes).map_err(|_| NvModStatus::Codec)?;
        Ok(NavPacket {
            action: map_nav_action_from_core(core_pkt.action),
            can_go_back: core_pkt.can_go_back,
            can_go_forward: core_pkt.can_go_forward,
            is_modal: core_pkt.is_modal,
            stack_depth: core_pkt.stack_depth,
            active_tab_index: core_pkt.active_tab_index,
            uri: core_pkt.uri,
            tab_id: core_pkt.tab_id,
        })
    }
}
