//! TeX command, delimiter, accent, style, color, and matrix environment parsers.

use crate::ast::{
    AccentKind, LimitsMode, MAX_MATRIX_COLS, MAX_MATRIX_ROWS, MathDisplayMode, MathFontStyle,
    MathNode, MathSpace, MatrixEnv,
};
use crate::lexer::TokenKind;
use crate::symbols::{
    SymbolKind, lookup_big_op, lookup_named_function, lookup_symbol, resolve_delimiter,
    validate_color,
};

use super::{Parser, StopAt};

impl<'a> Parser<'a> {
    pub(super) fn parse_command(&mut self, cmd: &'a str, offset: usize) -> MathNode {
        match cmd {
            "frac" => self.parse_frac(None, true),
            "dfrac" => self.parse_frac(Some(MathDisplayMode::Display), true),
            "tfrac" => self.parse_frac(Some(MathDisplayMode::Inline), true),
            "binom" => self.parse_binom(None),
            "dbinom" => self.parse_binom(Some(MathDisplayMode::Display)),
            "tbinom" => self.parse_binom(Some(MathDisplayMode::Inline)),
            "sqrt" => self.parse_sqrt(),
            "left" => self.parse_delimited(offset),
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl"
            | "biggr" | "Biggl" | "Biggr" => {
                let d = self.parse_delimiter_token().unwrap_or_default();
                MathNode::Operator(d)
            }
            "begin" => self.parse_environment(offset),
            "end" => {
                let env_name = self.read_raw_brace_arg().unwrap_or_default();
                self.warn(offset, format!("unmatched `\\end{{{env_name}}}`"));
                MathNode::Row(Vec::new())
            }
            "text" | "textrm" | "mbox" => self.parse_text_arg(),
            "operatorname" => self.parse_operatorname(),
            "mathbf" | "bf" => self.parse_styled(MathFontStyle::Bold),
            "mathrm" | "rm" => self.parse_styled(MathFontStyle::Roman),
            "mathit" | "it" => self.parse_styled(MathFontStyle::Italic),
            "mathcal" | "cal" => self.parse_styled(MathFontStyle::Calligraphic),
            "mathbb" | "Bbb" => self.parse_styled(MathFontStyle::BlackboardBold),
            "mathfrak" | "frak" => self.parse_styled(MathFontStyle::Fraktur),
            "pmod" => {
                if !self.enter_depth() {
                    return MathNode::Row(Vec::new());
                }
                let arg = self.parse_single_arg();
                self.leave_depth();
                MathNode::Row(vec![
                    MathNode::Space(MathSpace::Medium),
                    MathNode::Operator("(".to_owned()),
                    MathNode::Text("mod".to_owned()),
                    MathNode::Space(MathSpace::Thin),
                    arg,
                    MathNode::Operator(")".to_owned()),
                ])
            }
            "bmod" => MathNode::Row(vec![
                MathNode::Space(MathSpace::Thin),
                MathNode::Text("mod".to_owned()),
                MathNode::Space(MathSpace::Thin),
            ]),
            "mathsf" | "sf" => self.parse_styled(MathFontStyle::SansSerif),
            "mathtt" | "tt" => self.parse_styled(MathFontStyle::Monospace),
            "boldsymbol" | "bm" => self.parse_styled(MathFontStyle::BoldItalic),
            "textcolor" | "color" => self.parse_textcolor(offset),
            "hat" => self.parse_accent(AccentKind::Hat),
            "widehat" => self.parse_accent(AccentKind::WideHat),
            "bar" => self.parse_accent(AccentKind::Bar),
            "overline" => self.parse_accent(AccentKind::Overline),
            "underline" => self.parse_accent(AccentKind::Underline),
            "vec" => self.parse_accent(AccentKind::Vec),
            "tilde" => self.parse_accent(AccentKind::Tilde),
            "widetilde" => self.parse_accent(AccentKind::WideTilde),
            "dot" => self.parse_accent(AccentKind::Dot),
            "ddot" => self.parse_accent(AccentKind::Ddot),
            "!" => MathNode::Space(MathSpace::NegativeThin),
            "," | "thinspace" => MathNode::Space(MathSpace::Thin),
            ":" | "medspace" => MathNode::Space(MathSpace::Medium),
            ";" | "thickspace" => MathNode::Space(MathSpace::Thick),
            " " | "~" => MathNode::Space(MathSpace::Normal),
            "quad" => MathNode::Space(MathSpace::Quad),
            "qquad" => MathNode::Space(MathSpace::QQuad),
            "{" => MathNode::Operator("{".to_owned()),
            "}" => MathNode::Operator("}".to_owned()),
            "|" => MathNode::Operator("‖".to_owned()),
            "%" | "&" | "_" | "$" | "#" => MathNode::Text(cmd.to_owned()),
            "displaystyle" | "textstyle" | "scriptstyle" | "scriptscriptstyle" | "limits"
            | "nolimits" | "displaylimits" => MathNode::Row(Vec::new()),
            _ => {
                if let Some(big) = lookup_big_op(cmd) {
                    return MathNode::BigOp {
                        symbol: big.symbol.to_owned(),
                        name: big.spoken,
                        lower: None,
                        upper: None,
                        limits: big.default_limits,
                    };
                }
                if let Some(sym) = lookup_symbol(cmd) {
                    return match sym.kind {
                        SymbolKind::Ident => MathNode::Ident(sym.glyph.to_owned()),
                        SymbolKind::UprightIdent => MathNode::Text(sym.glyph.to_owned()),
                        SymbolKind::Operator => MathNode::Operator(sym.glyph.to_owned()),
                    };
                }
                if lookup_named_function(cmd).is_some() {
                    return MathNode::Text(cmd.to_owned());
                }
                self.warn(offset, format!("unknown TeX command `\\{cmd}`"));
                MathNode::Text(cmd.to_owned())
            }
        }
    }

    fn parse_text_arg(&mut self) -> MathNode {
        if let Some(text) = self.read_raw_brace_arg() {
            return MathNode::Text(text);
        }
        if !self.enter_depth() {
            return MathNode::Row(Vec::new());
        }
        let atom = self.parse_single_arg();
        self.leave_depth();
        let text = match atom {
            MathNode::Ident(s) | MathNode::Number(s) | MathNode::Text(s) => s,
            _ => String::new(),
        };
        MathNode::Text(text)
    }

    fn parse_operatorname(&mut self) -> MathNode {
        let starred = matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Char('*')));
        if starred {
            self.bump();
        }
        let node = self.parse_text_arg();
        if !starred {
            return node;
        }
        let MathNode::Text(symbol) = node else {
            return node;
        };
        let name = lookup_big_op(&symbol)
            .map(|b| b.spoken)
            .or_else(|| lookup_named_function(&symbol))
            .unwrap_or("");
        MathNode::BigOp {
            symbol,
            name,
            lower: None,
            upper: None,
            limits: LimitsMode::DisplayLimits,
        }
    }

    fn parse_textcolor(&mut self, offset: usize) -> MathNode {
        let raw_color = self.read_raw_brace_arg().unwrap_or_default();
        if !self.enter_depth() {
            return MathNode::Row(Vec::new());
        }
        let body = self.parse_single_arg();
        self.leave_depth();
        self.wrap_color(offset, raw_color, body)
    }

    fn parse_frac(
        &mut self,
        display_override: Option<MathDisplayMode>,
        has_rule: bool,
    ) -> MathNode {
        if !self.enter_depth() {
            return MathNode::Row(Vec::new());
        }
        let num = self.parse_single_arg();
        let den = self.parse_single_arg();
        self.leave_depth();
        MathNode::Frac {
            num: Box::new(num),
            den: Box::new(den),
            display_override,
            has_rule,
        }
    }

    fn parse_binom(&mut self, display_override: Option<MathDisplayMode>) -> MathNode {
        let frac = self.parse_frac(display_override, false);
        MathNode::Delimited {
            left: "(".to_owned(),
            right: ")".to_owned(),
            body: Box::new(frac),
        }
    }

    fn parse_sqrt(&mut self) -> MathNode {
        if !self.enter_depth() {
            return MathNode::Row(Vec::new());
        }
        let index = if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::LBracket)) {
            let open_off = self.peek_offset();
            self.bump();
            let idx_node = self.parse_sequence(StopAt::RBracket);
            if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::RBracket)) {
                self.bump();
            } else {
                self.warn(open_off, "unclosed `[` in `\\sqrt` index");
            }
            Some(Box::new(idx_node))
        } else {
            None
        };
        let radicand = self.parse_single_arg();
        self.leave_depth();
        MathNode::Sqrt {
            index,
            radicand: Box::new(radicand),
        }
    }

    fn parse_delimited(&mut self, offset: usize) -> MathNode {
        if !self.enter_depth() {
            return MathNode::Row(Vec::new());
        }
        let left = self.parse_delimiter_token().unwrap_or_else(|| {
            self.warn(offset, "expected delimiter after `\\left`");
            String::new()
        });
        let body = self.parse_sequence(StopAt::RightCmd);
        let right = if matches!(
            self.peek().map(|t| &t.kind),
            Some(TokenKind::Command("right"))
        ) {
            let right_off = self.peek_offset();
            self.bump();
            self.parse_delimiter_token().unwrap_or_else(|| {
                self.warn(right_off, "expected delimiter after `\\right`");
                String::new()
            })
        } else {
            self.warn(offset, "unclosed `\\left` missing matching `\\right`");
            String::new()
        };
        self.leave_depth();
        MathNode::Delimited {
            left,
            right,
            body: Box::new(body),
        }
    }

    pub(super) fn parse_delimiter_token(&mut self) -> Option<String> {
        let tok = self.peek()?.clone();
        let raw = match tok.kind {
            TokenKind::Char(ch) => {
                let mut buf = [0u8; 4];
                let s = ch.encode_utf8(&mut buf);
                resolve_delimiter(s).map(str::to_owned)
            }
            TokenKind::LBracket => Some("[".to_owned()),
            TokenKind::RBracket => Some("]".to_owned()),
            TokenKind::Command(cmd) => match cmd {
                "{" => Some("{".to_owned()),
                "}" => Some("}".to_owned()),
                "|" => Some("‖".to_owned()),
                other => resolve_delimiter(other).map(str::to_owned),
            },
            _ => None,
        };
        if raw.is_some() {
            self.bump();
        }
        raw
    }

    fn parse_styled(&mut self, style: MathFontStyle) -> MathNode {
        if !self.enter_depth() {
            return MathNode::Row(Vec::new());
        }
        let body = self.parse_single_arg();
        self.leave_depth();
        MathNode::Styled {
            style,
            body: Box::new(body),
        }
    }

    fn parse_accent(&mut self, kind: AccentKind) -> MathNode {
        if !self.enter_depth() {
            return MathNode::Row(Vec::new());
        }
        let body = self.parse_single_arg();
        self.leave_depth();
        MathNode::Accent {
            kind,
            body: Box::new(body),
        }
    }

    pub(super) fn wrap_color(
        &mut self,
        offset: usize,
        raw_color: String,
        body: MathNode,
    ) -> MathNode {
        let trimmed = raw_color.trim();
        if validate_color(trimmed) {
            MathNode::Colored {
                color: trimmed.to_owned(),
                body: Box::new(body),
            }
        } else {
            self.warn(offset, format!("rejected invalid color token `{trimmed}`"));
            body
        }
    }

    fn parse_environment(&mut self, offset: usize) -> MathNode {
        let env_name = self.read_raw_brace_arg().unwrap_or_default();
        let env = match env_name.as_str() {
            "matrix" => MatrixEnv::Matrix,
            "pmatrix" => MatrixEnv::PMatrix,
            "bmatrix" => MatrixEnv::BMatrix,
            "Bmatrix" => MatrixEnv::BracesMatrix,
            "vmatrix" => MatrixEnv::VMatrix,
            "Vmatrix" => MatrixEnv::DoubleVMatrix,
            "cases" | "dcases" => MatrixEnv::Cases,
            "aligned" | "align" | "align*" | "gathered" | "array" => MatrixEnv::Aligned,
            _ => {
                self.warn(offset, format!("unknown environment `{env_name}`"));
                MatrixEnv::Matrix
            }
        };

        if !self.enter_depth() {
            return MathNode::Matrix {
                env,
                rows: Vec::new(),
            };
        }

        if env_name == "array" && matches!(self.peek().map(|t| &t.kind), Some(TokenKind::LBrace)) {
            let _ = self.read_raw_brace_arg();
        }

        let mut rows: Vec<Vec<MathNode>> = Vec::new();
        let mut current_row: Vec<MathNode> = Vec::new();
        let mut closed = false;

        while self.peek().is_some() {
            let cell = self.parse_sequence(StopAt::MatrixCell);
            if current_row.len() < MAX_MATRIX_COLS {
                current_row.push(cell);
            } else {
                self.warn(self.peek_offset(), "matrix exceeded maximum column count");
            }

            match self.peek().map(|t| &t.kind) {
                Some(TokenKind::Ampersand) => {
                    self.bump();
                }
                Some(TokenKind::Command("\\") | TokenKind::Command("cr")) => {
                    self.bump();
                    if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::LBracket)) {
                        self.bump();
                        while let Some(t) = self.peek() {
                            let done = matches!(t.kind, TokenKind::RBracket);
                            self.bump();
                            if done {
                                break;
                            }
                        }
                    }
                    if rows.len() < MAX_MATRIX_ROWS {
                        rows.push(std::mem::take(&mut current_row));
                    } else {
                        current_row.clear();
                        self.warn(self.peek_offset(), "matrix exceeded maximum row count");
                    }
                }
                Some(TokenKind::Command("end")) => {
                    let end_off = self.peek_offset();
                    self.bump();
                    let end_name = self.read_raw_brace_arg().unwrap_or_default();
                    if end_name != env_name {
                        self.warn(
                            end_off,
                            format!("mismatched `\\end{{{end_name}}}` for `\\begin{{{env_name}}}`"),
                        );
                    }
                    closed = true;
                    break;
                }
                _ => break,
            }
        }

        if !closed {
            self.warn(offset, format!("unclosed `\\begin{{{env_name}}}`"));
        }

        let trailing_empty = current_row.len() == 1
            && current_row.first().is_some_and(MathNode::is_empty)
            && !rows.is_empty();
        if !current_row.is_empty() && !trailing_empty && rows.len() < MAX_MATRIX_ROWS {
            rows.push(current_row);
        }

        self.leave_depth();
        MathNode::Matrix { env, rows }
    }
}
