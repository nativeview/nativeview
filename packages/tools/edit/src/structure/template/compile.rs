//! Compiling newly inserted static primitives (`Node`, `LeafNode`, `Text`, `TextLit`) and
//! all-literal unqualified `NewComponent` nodes into [`TemplateOp`]s.

use nativeview_style_live::{Expr, TemplateOp, class_program, value_program};
use nativeview_view_syntax::{
    ByteSpan, ElementNode, Lex, StringAnalysis, Tok, ViewArg, ViewNode, analyze_string_literal,
    unescape_rust_string,
};

use crate::change::display_position;
use crate::live::{NeedsBuild, VALUES};

use super::StructDiffErr;
use super::emit::TemplateBuilder;

impl TemplateBuilder<'_, '_> {
    pub(super) fn emit_new_view_node(
        &mut self,
        node: &ViewNode,
        inside_new_component: bool,
    ) -> Result<(), StructDiffErr> {
        if !node.attrs().is_empty() {
            return Err(StructDiffErr::Fallback);
        }
        match node {
            ViewNode::TextLit(lit) => match &lit.analysis {
                StringAnalysis::Static(text) => {
                    let text_idx = push_table_u16(&mut self.tpl.texts, text.clone())?;
                    let (line, col) = display_position(self.ctx.now.src(), lit.span.start);
                    self.tpl.ops.push(TemplateOp::Text {
                        text: text_idx,
                        style: None,
                        props_start: 0,
                        props_len: 0,
                        line,
                        col,
                    });
                    Ok(())
                }
                StringAnalysis::Dynamic(_) => Err(StructDiffErr::Explicit(NeedsBuild::new(
                    format!("{} has an expression in it", lit.raw),
                ))),
            },
            ViewNode::Element(el) if el.is_primitive() => {
                self.emit_new_primitive(el, inside_new_component)
            }
            ViewNode::Element(el) => self.emit_new_component(el),
            ViewNode::Expr(_) | ViewNode::If(_) | ViewNode::Match(_) | ViewNode::For(_) => {
                Err(StructDiffErr::Fallback)
            }
        }
    }

    fn emit_new_primitive(
        &mut self,
        el: &ElementNode,
        inside_new_component: bool,
    ) -> Result<(), StructDiffErr> {
        let (line, col) = display_position(self.ctx.now.src(), el.tag_span.start);
        match el.tag_name() {
            "Text" => {
                if el.children.as_ref().is_some_and(|c| !c.children.is_empty()) {
                    return Err(StructDiffErr::Fallback);
                }
                let mut text_val: Option<String> = None;
                let mut style: Option<u16> = None;
                let props_start = u16::try_from(self.tpl.props.len())
                    .map_err(|_| StructDiffErr::Explicit(NeedsBuild::new("too many props")))?;
                let mut props_len = 0u16;

                for arg in el.args.iter().flatten() {
                    if !arg.attrs().is_empty() {
                        return Err(StructDiffErr::Fallback);
                    }
                    match arg {
                        ViewArg::Positional { value, .. } => {
                            if text_val.is_some() {
                                return Err(StructDiffErr::Fallback);
                            }
                            let static_s = static_string_value(&self.ctx.now.lex, value.span)
                                .ok_or(StructDiffErr::Fallback)?;
                            text_val = Some(static_s);
                        }
                        ViewArg::Named { name, value, .. } => {
                            self.compile_one_primitive_named_arg(
                                name,
                                value.span,
                                &mut style,
                                &mut props_len,
                                false,
                            )?;
                        }
                    }
                }
                let text_idx = push_table_u16(&mut self.tpl.texts, text_val.unwrap_or_default())?;
                self.tpl.ops.push(TemplateOp::Text {
                    text: text_idx,
                    style,
                    props_start,
                    props_len,
                    line,
                    col,
                });
                Ok(())
            }
            "LeafNode" => {
                if el.children.as_ref().is_some_and(|c| !c.children.is_empty()) {
                    return Err(StructDiffErr::Fallback);
                }
                let (style, props_start, props_len) = self.compile_primitive_args(el, false)?;
                self.tpl.ops.push(TemplateOp::Leaf {
                    style,
                    props_start,
                    props_len,
                    line,
                    col,
                });
                Ok(())
            }
            "Node" => {
                let (style, props_start, props_len) = self.compile_primitive_args(el, true)?;
                let children = el
                    .children
                    .as_ref()
                    .map_or(&[][..], |b| b.children.as_slice());
                let is_group = slice_has_is_group(&self.tpl.props, props_start, props_len);
                if children.is_empty() && !is_group {
                    self.tpl.ops.push(TemplateOp::Leaf {
                        style,
                        props_start,
                        props_len,
                        line,
                        col,
                    });
                } else {
                    self.tpl.ops.push(TemplateOp::OpenNode {
                        style,
                        props_start,
                        props_len,
                        line,
                        col,
                    });
                    for c in children {
                        self.emit_new_view_node(c, inside_new_component)?;
                    }
                    self.tpl.ops.push(TemplateOp::CloseNode);
                }
                Ok(())
            }
            _ => Err(StructDiffErr::Fallback),
        }
    }

    fn emit_new_component(&mut self, el: &ElementNode) -> Result<(), StructDiffErr> {
        if el.is_path_qualified() || el.generics.is_some() {
            return Err(StructDiffErr::Fallback);
        }
        let props_start = u16::try_from(self.tpl.props.len())
            .map_err(|_| StructDiffErr::Explicit(NeedsBuild::new("too many props")))?;
        let mut props_len = 0u16;

        for arg in el.args.iter().flatten() {
            if !arg.attrs().is_empty() {
                return Err(StructDiffErr::Fallback);
            }
            let ViewArg::Named { name, value, .. } = arg else {
                return Err(StructDiffErr::Fallback);
            };
            let expr = if name == "class" {
                self.compile_static_class_expr(value.span)?
            } else {
                let raw = value.span.slice(self.ctx.now.src());
                let e = value_program(raw).map_err(|_| StructDiffErr::Fallback)?;
                if !is_literal_component_prop(&e) {
                    return Err(StructDiffErr::Fallback);
                }
                e
            };
            self.tpl.props.push((name.clone(), expr));
            props_len = props_len
                .checked_add(1)
                .ok_or_else(|| StructDiffErr::Explicit(NeedsBuild::new("too many props")))?;
        }

        let children = el
            .children
            .as_ref()
            .map_or(&[][..], |b| b.children.as_slice());
        let has_children = !children.is_empty();
        let (line, col) = display_position(self.ctx.now.src(), el.tag_span.start);
        let name = el.tag_name().to_owned();
        self.local_new_comp_names.insert(name.clone());
        self.local_new_comp_spans.push(el.tag_span);

        self.tpl.ops.push(TemplateOp::NewComponent {
            name,
            props_start,
            props_len,
            has_children,
            line,
            col,
        });
        if has_children {
            for child in children {
                self.emit_new_view_node(child, true)?;
            }
            self.tpl.ops.push(TemplateOp::CloseComponent);
        }
        Ok(())
    }

    pub(super) fn compile_primitive_args(
        &mut self,
        el: &ElementNode,
        allow_is_group: bool,
    ) -> Result<(Option<u16>, u16, u16), StructDiffErr> {
        let mut style: Option<u16> = None;
        let props_start = u16::try_from(self.tpl.props.len())
            .map_err(|_| StructDiffErr::Explicit(NeedsBuild::new("too many props")))?;
        let mut props_len = 0u16;
        for arg in el.args.iter().flatten() {
            if !arg.attrs().is_empty() {
                return Err(StructDiffErr::Fallback);
            }
            let ViewArg::Named { name, value, .. } = arg else {
                return Err(StructDiffErr::Fallback);
            };
            self.compile_one_primitive_named_arg(
                name,
                value.span,
                &mut style,
                &mut props_len,
                allow_is_group,
            )?;
        }
        Ok((style, props_start, props_len))
    }

    fn compile_static_class_expr(&self, val_span: ByteSpan) -> Result<Expr, StructDiffErr> {
        let raw = val_span.slice(self.ctx.now.src());
        let tok = self.ctx.now.token_from(val_span.start);
        if tok >= self.ctx.now.lex.len()
            || !self.ctx.now.lex.is_string_lit(tok)
            || self.ctx.now.lex.tokens[tok].end != val_span.end
        {
            return Err(StructDiffErr::Fallback);
        }
        let decoded = unescape_rust_string(raw, raw.starts_with('r'))
            .map_err(|e| StructDiffErr::Explicit(NeedsBuild::new(e.to_string())))?;
        class_program(&decoded).map_err(|e| StructDiffErr::Explicit(NeedsBuild::new(e.to_string())))
    }

    fn compile_one_primitive_named_arg(
        &mut self,
        name: &str,
        val_span: ByteSpan,
        style: &mut Option<u16>,
        props_len: &mut u16,
        allow_is_group: bool,
    ) -> Result<(), StructDiffErr> {
        if name == "class" {
            if style.is_some() {
                return Err(StructDiffErr::Fallback);
            }
            let prog = self.compile_static_class_expr(val_span)?;
            if prog != Expr::Block(Vec::new()) {
                *style = Some(push_table_u16(&mut self.tpl.styles, prog)?);
            }
            return Ok(());
        }
        if name == "transform" {
            return Err(StructDiffErr::Explicit(NeedsBuild::new(
                "`transform` prop is not supported in live templates",
            )));
        }
        if name == "is_group" && !allow_is_group {
            return Err(StructDiffErr::Explicit(NeedsBuild::new(
                "`is_group` is only supported on container `Node`",
            )));
        }
        let Some((_, takes)) = VALUES.iter().find(|(k, _)| *k == name) else {
            return Err(StructDiffErr::Fallback);
        };
        let raw = val_span.slice(self.ctx.now.src());
        let expr = value_program(raw).map_err(|_| StructDiffErr::Fallback)?;
        if !takes.accepts(&expr) {
            return Err(StructDiffErr::Explicit(NeedsBuild::new(format!(
                "`{raw}` is of another type"
            ))));
        }
        self.tpl.props.push((name.to_owned(), expr));
        *props_len = props_len
            .checked_add(1)
            .ok_or_else(|| StructDiffErr::Explicit(NeedsBuild::new("too many props")))?;
        Ok(())
    }
}

pub(super) fn slice_has_is_group(props: &[(String, Expr)], start: u16, len: u16) -> bool {
    let s = usize::from(start);
    let e = s.saturating_add(usize::from(len));
    props
        .get(s..e)
        .is_some_and(|sl| sl.iter().any(|(k, _)| k == "is_group"))
}

fn static_string_value(lex: &Lex<'_>, span: ByteSpan) -> Option<String> {
    let tok = lex.tokens.partition_point(|t| t.start < span.start);
    if tok >= lex.len() || !lex.is_string_lit(tok) {
        return None;
    }
    let t = lex.tokens[tok];
    if t.start != span.start || t.end != span.end {
        return None;
    }
    match analyze_string_literal(lex.text(tok), t.kind == Tok::RawStr) {
        Ok(StringAnalysis::Static(s)) => Some(s),
        _ => None,
    }
}

fn is_literal_component_prop(expr: &Expr) -> bool {
    match expr {
        Expr::Bool(_) | Expr::Int(_) | Expr::Float(_) | Expr::Str(_) | Expr::Const(_) => true,
        Expr::Call(name, args) if name == "Option::Some" && args.len() == 1 => {
            is_literal_component_prop(&args[0])
        }
        _ => false,
    }
}

fn push_table_u16<T>(table: &mut Vec<T>, item: T) -> Result<u16, StructDiffErr> {
    let idx = u16::try_from(table.len())
        .map_err(|_| StructDiffErr::Explicit(NeedsBuild::new("template table overflow")))?;
    table.push(item);
    Ok(idx)
}
