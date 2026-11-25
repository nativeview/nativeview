//! Template extraction: every `view!` root, `if` branch and `for` row becomes one
//! [`CompiledTemplate`] (static CommandBuffer ops with local node ids) plus generated code for its
//! dynamic slots, regions and handlers.

use nve_abi::codec::{Opcode, HEADER_SIZE};
use nve_abi::{CommandBufferBuilder, ComponentKind, EventMask, LayoutProps, NativeEventKind, RawPropValue, StyleProps};
use nve_components::{apply_typed_attr_with_raw, canonical_raw_style_key, resolve_tag};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use syn::{Expr, ExprLit, Lit, LitStr, Pat};

use crate::parse::{interpolate, is_static, Element, ForNode, IfNode, Node, Seg};
use crate::style::{compile_style, layout_payload, style_payload, CompiledStyle};
use crate::{template_id, Site};

/// A compiled template, as stored in the binary and as shipped by a Tier-1 hot patch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledTemplate {
    pub id: u64,
    pub nodes: u32,
    pub emit: u32,
    pub bytes: Vec<u8>,
}

pub struct Ctx {
    pub site: Site,
    ordinal: u32,
    pub templates: Vec<CompiledTemplate>,
}

impl Ctx {
    pub fn new(site: Site) -> Self {
        Self { site, ordinal: 0, templates: Vec::new() }
    }
}

enum PartTok {
    Static(u32),
    Dyn(TokenStream),
}

struct Tpl {
    creates: CommandBufferBuilder,
    props: CommandBufferBuilder,
    kids: CommandBufferBuilder,
    records: Vec<u8>,
    nrec: u8,
    next: u32,
    code: Vec<TokenStream>,
}

fn body(b: CommandBufferBuilder) -> Vec<u8> {
    b.into_bytes()[HEADER_SIZE..].to_vec()
}

fn err<T>(span: proc_macro2::Span, msg: impl std::fmt::Display) -> syn::Result<T> {
    Err(syn::Error::new(span, msg))
}

/// Code writing interpolated segments into `__o: &mut String`.
fn write_segs(segs: &[Seg]) -> TokenStream {
    let w = segs.iter().map(|s| match s {
        Seg::Lit(l) => quote!(__o.push_str(#l);),
        Seg::Expr(e) => quote!(::nve_reactive::TextPart::write_text(&(#e), __o);),
    });
    quote!(move |__o: &mut ::std::string::String| { #(#w)* })
}

/// `(kind, custom-event name, mask)` of an `on*` attribute.
fn event_of(name: &str) -> Option<(u8, String, u64)> {
    let ev = name.strip_prefix("on")?;
    let k = |kind: NativeEventKind, mask: u64| Some((kind as u8, String::new(), mask));
    match ev {
        "press" | "click" => k(NativeEventKind::Press, EventMask::PRESS),
        "longpress" => k(NativeEventKind::LongPress, EventMask::LONG_PRESS),
        "scroll" => k(NativeEventKind::Scroll, EventMask::SCROLL),
        "change" | "input" => k(NativeEventKind::TextChange, EventMask::TEXT_CHANGE),
        "focus" => k(NativeEventKind::Focus, EventMask::FOCUS),
        "blur" => k(NativeEventKind::Blur, EventMask::BLUR),
        "layout" => k(NativeEventKind::Layout, EventMask::LAYOUT),
        "" => None,
        custom => Some((NativeEventKind::Custom as u8, custom.to_owned(), EventMask::CUSTOM)),
    }
}

/// Compiles a node list into a block expression of type `View`.
pub fn compile_root(ctx: &mut Ctx, nodes: &[Node]) -> syn::Result<TokenStream> {
    let id = template_id(&ctx.site, ctx.ordinal);
    ctx.ordinal += 1;
    let mut t = Tpl {
        creates: CommandBufferBuilder::with_capacity(0, 0, 256),
        props: CommandBufferBuilder::with_capacity(0, 0, 512),
        kids: CommandBufferBuilder::with_capacity(0, 0, 128),
        records: Vec::new(),
        nrec: 0,
        next: 0,
        code: Vec::new(),
    };
    let parts = t.nodes(ctx, nodes)?;
    let root = parts_vec(&parts);
    let code = std::mem::take(&mut t.code);
    if t.next == 0 {
        return Ok(quote!({ ::nve_reactive::View::from_parts(#root) }));
    }
    let mut bytes = body(t.creates);
    bytes.extend(body(t.props));
    bytes.extend(body(t.kids));
    let emit = bytes.len() as u32;
    bytes.extend_from_slice(&t.records);
    let nodes_n = t.next;
    ctx.templates.push(CompiledTemplate { id, nodes: nodes_n, emit, bytes: bytes.clone() });
    let lit = proc_macro2::Literal::byte_string(&bytes);
    Ok(quote!({
        static __T: ::nve_reactive::Template = ::nve_reactive::Template { id: #id, nodes: #nodes_n, emit: #emit, bytes: #lit };
        let __b: u32 = ::nve_reactive::__rt::instantiate(&__T);
        #(#code)*
        ::nve_reactive::View::from_parts(#root)
    }))
}

fn parts_vec(parts: &[PartTok]) -> TokenStream {
    let push = parts.iter().map(|p| match p {
        PartTok::Static(l) => quote!(__v.push(::nve_reactive::Part::node(__b + #l));),
        PartTok::Dyn(e) => quote!(__v.extend_from_slice((#e).parts());),
    });
    quote!({ let mut __v: ::std::vec::Vec<::nve_reactive::Part> = ::std::vec::Vec::new(); #(#push)* __v })
}

impl Tpl {
    fn alloc(&mut self, kind: ComponentKind, custom: Option<&str>) -> u32 {
        let l = self.next;
        self.next += 1;
        self.creates.create_node(l, kind, custom);
        l
    }

    fn nodes(&mut self, ctx: &mut Ctx, nodes: &[Node]) -> syn::Result<Vec<PartTok>> {
        nodes.iter().map(|n| self.node(ctx, n)).collect()
    }

    fn node(&mut self, ctx: &mut Ctx, node: &Node) -> syn::Result<PartTok> {
        Ok(match node {
            Node::Element(el) => PartTok::Static(self.element(ctx, el)?),
            Node::Text(lit) => {
                let l = self.alloc(ComponentKind::Text, None);
                self.text(l, lit)?;
                PartTok::Static(l)
            }
            Node::If(i) => PartTok::Dyn(compile_if(ctx, i)?),
            Node::For(f) => PartTok::Dyn(compile_for(ctx, f)?),
            Node::Expr(e) => PartTok::Dyn(quote!(::nve_reactive::IntoChild::into_child(#e))),
        })
    }

    fn text(&mut self, l: u32, lit: &LitStr) -> syn::Result<()> {
        if is_static(lit) {
            let s: String = interpolate(lit)?.into_iter().map(|s| if let Seg::Lit(t) = s { t } else { String::new() }).collect();
            self.props.set_text(l, &s);
        } else {
            let w = write_segs(&interpolate(lit)?);
            self.code.push(quote!(::nve_reactive::__rt::text(__b + #l, #w);));
        }
        Ok(())
    }

    fn element(&mut self, ctx: &mut Ctx, el: &Element) -> syn::Result<u32> {
        let tag = el.tag.to_string();
        let (kind, custom) = resolve_tag(&tag);
        let l = self.alloc(kind, custom);
        let mut cs = CompiledStyle::default();
        let mut mask = 0u64;
        for a in &el.attrs {
            let name = a.name.to_string();
            let span = a.name.span();
            if name == "key" {
                continue;
            }
            if name == "style" {
                let Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) = &a.value else {
                    return err(span, "`style` must be a string literal (it is compiled to typed props)");
                };
                compile_style(s, &mut cs)?;
                continue;
            }
            if let Some((k, cname, m)) = event_of(&name) {
                mask |= m;
                let v = &a.value;
                self.code.push(quote!(::nve_reactive::__rt::on(__b + #l, #k, #cname, #v);));
                continue;
            }
            let key = canonical_raw_style_key(&name).unwrap_or(&name).to_owned();
            match &a.value {
                Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) if is_static(s) => {
                    let v = s.value();
                    let mut raw = Vec::new();
                    let typed = apply_typed_attr_with_raw(&mut cs.layout, &mut cs.style, &name, &v, |k, v| raw.push((k.to_owned(), v.to_owned())));
                    if !typed {
                        self.props.set_raw_prop(l, &key, &RawPropValue::String(v));
                    }
                }
                Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) => {
                    let w = write_segs(&interpolate(s)?);
                    self.code.push(quote!(::nve_reactive::__rt::raw(__b + #l, #key, #w);));
                }
                Expr::Lit(ExprLit { lit: Lit::Bool(b), .. }) => self.props.set_raw_prop(l, &key, &RawPropValue::Bool(b.value)),
                Expr::Lit(ExprLit { lit: Lit::Int(i), .. }) => self.props.set_raw_prop(l, &key, &RawPropValue::I64(i.base10_parse()?)),
                Expr::Lit(ExprLit { lit: Lit::Float(f), .. }) => self.props.set_raw_prop(l, &key, &RawPropValue::F64(f.base10_parse()?)),
                e => {
                    let w = write_segs(&[Seg::Expr(e.clone())]);
                    self.code.push(quote!(::nve_reactive::__rt::raw(__b + #l, #key, #w);));
                }
            }
        }
        self.style(l, cs);
        if mask != 0 {
            self.props.set_event_mask(l, mask);
        }
        // `text { "…" }`: the text lives on the element itself (one node instead of two).
        if let (ComponentKind::Text, [Node::Text(lit)]) = (kind, el.children.as_slice()) {
            self.text(l, lit)?;
            return Ok(l);
        }
        let parts = self.nodes(ctx, &el.children)?;
        if parts.iter().all(|p| matches!(p, PartTok::Static(_))) {
            if !parts.is_empty() {
                let ids: Vec<u32> = parts.iter().map(|p| if let PartTok::Static(c) = p { *c } else { 0 }).collect();
                self.kids.set_children(l, &ids);
            }
        } else {
            let v = parts_vec(&parts);
            self.code.push(quote!(::nve_reactive::__rt::children(__b + #l, #v);));
        }
        Ok(l)
    }

    fn style(&mut self, l: u32, cs: CompiledStyle) {
        for (k, v) in &cs.raw {
            self.props.set_raw_prop(l, k, &RawPropValue::String(v.clone()));
        }
        for (k, segs) in &cs.raw_dyn {
            let w = write_segs(segs);
            self.code.push(quote!(::nve_reactive::__rt::raw(__b + #l, #k, #w);));
        }
        let rec = |t: &mut Tpl, op: Opcode, payload: Vec<u8>| -> u8 {
            t.records.push(op as u8);
            t.records.extend(payload);
            t.nrec += 1;
            t.nrec - 1
        };
        let lrec = if cs.dyn_layout {
            rec(self, Opcode::SetLayout, layout_payload(&cs.layout))
        } else {
            if cs.layout != LayoutProps::default() {
                self.props.set_layout(l, &cs.layout);
            }
            u8::MAX
        };
        let srec = if cs.dyn_style {
            rec(self, Opcode::SetStyle, style_payload(&cs.style))
        } else {
            if cs.style != StyleProps::default() {
                self.props.set_style(l, &cs.style);
            }
            u8::MAX
        };
        if !cs.writes.is_empty() {
            let w = &cs.writes;
            self.code.push(quote!(::nve_reactive::__rt::style(__b + #l, &__T, #lrec, #srec, move |__s: &mut ::nve_reactive::StylePatch| { #(#w)* });));
        }
    }
}

fn compile_if(ctx: &mut Ctx, i: &IfNode) -> syn::Result<TokenStream> {
    let mut conds = Vec::new();
    let mut arms = Vec::new();
    for (n, (cond, nodes)) in i.branches.iter().enumerate() {
        let n = n as u32;
        conds.push(quote!(if #cond { #n }));
        let body = compile_root(ctx, nodes)?;
        arms.push(quote!(#n => #body,));
    }
    let last = i.branches.len() as u32;
    let other = match &i.otherwise {
        Some(nodes) => compile_root(ctx, nodes)?,
        None => quote!(::nve_reactive::View::empty()),
    };
    Ok(quote!(::nve_reactive::__rt::show(
        move || #(#conds else)* { #last },
        move |__i: u32| match __i { #(#arms)* _ => #other },
    )))
}

fn compile_for(ctx: &mut Ctx, f: &ForNode) -> syn::Result<TokenStream> {
    // `(i, x) in src.enumerate()`: `i` binds the row's reactive index signal.
    let (src, pat, index) = match (&f.src, &f.pat) {
        (Expr::MethodCall(m), Pat::Tuple(t)) if m.method == "enumerate" && m.args.is_empty() && t.elems.len() == 2 => {
            (m.receiver.as_ref().clone(), t.elems[1].clone(), Some(t.elems[0].clone()))
        }
        _ => (f.src.clone(), f.pat.clone(), None),
    };
    let key = f.body.iter().find_map(|n| match n {
        Node::Element(el) => el.attrs.iter().find(|a| a.name == "key").map(|a| a.value.clone()),
        _ => None,
    });
    let key_body = match &key {
        Some(Expr::Lit(ExprLit { lit: Lit::Str(s), .. })) => {
            let w = write_segs(&interpolate(s)?);
            quote!({ let mut __s = ::std::string::String::new(); (#w)(&mut __s); ::nve_reactive::fnv64(__s.as_bytes()) })
        }
        Some(e) => quote!(::nve_reactive::Key::key(&(#e))),
        // No `key:`: the item itself is the key (`T: Key`).
        None => quote!(::nve_reactive::Key::key(__k)),
    };
    let index_bind = match index {
        Some(p) => quote!(let #p = __index;),
        None => quote!(let _ = __index;),
    };
    let row = compile_root(ctx, &f.body)?;
    let k = format_ident!("__k");
    Ok(quote!(::nve_reactive::__rt::each(
        #src,
        move |#k: &_| -> u64 { #[allow(unused_variables)] let #pat = #k; #key_body },
        move |__item, __index| { let #pat = __item; #index_bind #row },
    )))
}
