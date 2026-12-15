use super::selector::{self, Selector};
use super::token::{Tok, split_commas, tokenize, tokenize_declaration, trim, words};
use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
};

pub const MAX_STYLE_NESTING_DEPTH: usize = 32;
pub const MAX_AT_RULE_DEPTH: usize = 64;
pub const MAX_CONDITION_DEPTH: usize = 64;
const MAX_LAYER_SEGMENTS: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct Declaration {
    pub name: String,
    pub value: Vec<Tok>,
    pub important: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MediaFeature {
    MinWidth(f32),
    MaxWidth(f32),
    MinHeight(f32),
    MaxHeight(f32),
    ColorScheme(bool),
    ReducedMotion(bool),
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaQuery {
    pub negated: bool,
    pub media_type_matches: bool,
    pub features: Vec<MediaFeature>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MediaList(pub Vec<MediaQuery>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MediaEnv {
    pub width: f32,
    pub height: f32,
    pub dark: bool,
    pub reduced_motion: bool,
    pub rem: f32,
}

impl Default for MediaEnv {
    fn default() -> Self {
        MediaEnv {
            width: 1280.0,
            height: 800.0,
            dark: false,
            reduced_motion: false,
            rem: 16.0,
        }
    }
}

impl MediaList {
    pub fn matches(&self, env: &MediaEnv) -> bool {
        self.0.iter().any(|q| q.matches(env))
    }
}

impl MediaQuery {
    fn matches(&self, env: &MediaEnv) -> bool {
        let base = self.media_type_matches && self.features.iter().all(|f| f.matches(env));
        base != self.negated
    }
}

impl MediaFeature {
    fn matches(&self, env: &MediaEnv) -> bool {
        match *self {
            MediaFeature::MinWidth(v) => env.width >= v,
            MediaFeature::MaxWidth(v) => env.width <= v,
            MediaFeature::MinHeight(v) => env.height >= v,
            MediaFeature::MaxHeight(v) => env.height <= v,
            MediaFeature::ColorScheme(dark) => env.dark == dark,
            MediaFeature::ReducedMotion(reduce) => env.reduced_motion == reduce,
            MediaFeature::Unknown => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LayerSegment {
    Named(String),
    Anon(u64),
}

pub type LayerPath = Vec<LayerSegment>;

#[derive(Clone, Debug, PartialEq)]
pub struct LayerEvent {
    pub path: LayerPath,
    pub conditions: Vec<MediaList>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContainerSize {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tri {
    True,
    False,
    Unknown,
}

impl Tri {
    pub fn negate(self) -> Tri {
        match self {
            Tri::True => Tri::False,
            Tri::False => Tri::True,
            Tri::Unknown => Tri::Unknown,
        }
    }

    pub fn and(self, other: Tri) -> Tri {
        match (self, other) {
            (Tri::False, _) | (_, Tri::False) => Tri::False,
            (Tri::True, Tri::True) => Tri::True,
            _ => Tri::Unknown,
        }
    }

    pub fn or(self, other: Tri) -> Tri {
        match (self, other) {
            (Tri::True, _) | (_, Tri::True) => Tri::True,
            (Tri::False, Tri::False) => Tri::False,
            _ => Tri::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerAxis {
    Inline,
    Block,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContainerLength {
    Math(Box<Tok>),
    Px(f32),
    Em(f32),
    Rem(f32),
    Vw(f32),
    Vh(f32),
    Vmin(f32),
    Vmax(f32),
}

impl ContainerLength {
    fn resolve(&self, container_font: f32, root_font: f32, env: &MediaEnv) -> f32 {
        match *self {
            ContainerLength::Math(ref expr) => query_math(
                expr,
                &crate::style::value::LenCtx {
                    font_size: container_font,
                    root_font_size: root_font,
                    viewport_width: env.width,
                    viewport_height: env.height,
                    ..Default::default()
                },
            )
            .unwrap_or(f32::NAN),
            ContainerLength::Px(v) => v,
            ContainerLength::Em(v) => v * container_font,
            ContainerLength::Rem(v) => v * root_font,
            ContainerLength::Vw(v) => v * env.width / 100.0,
            ContainerLength::Vh(v) => v * env.height / 100.0,
            ContainerLength::Vmin(v) => v * env.width.min(env.height) / 100.0,
            ContainerLength::Vmax(v) => v * env.width.max(env.height) / 100.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

impl CmpOp {
    fn flip(self) -> CmpOp {
        match self {
            CmpOp::Lt => CmpOp::Gt,
            CmpOp::Le => CmpOp::Ge,
            CmpOp::Gt => CmpOp::Lt,
            CmpOp::Ge => CmpOp::Le,
            CmpOp::Eq => CmpOp::Eq,
        }
    }

    fn compare(self, actual: f32, limit: f32) -> bool {
        const EPS: f32 = 1e-3;
        match self {
            CmpOp::Lt => actual < limit - EPS,
            CmpOp::Le => actual <= limit + EPS,
            CmpOp::Gt => actual > limit + EPS,
            CmpOp::Ge => actual >= limit - EPS,
            CmpOp::Eq => (actual - limit).abs() <= EPS,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContainerFeature {
    Boolean(ContainerAxis),
    Compare(ContainerAxis, CmpOp, ContainerLength),
    Range {
        axis: ContainerAxis,
        low: (ContainerLength, bool),
        high: (ContainerLength, bool),
    },
    Unknown,
}

impl ContainerFeature {
    fn eval(
        &self,
        size: ContainerSize,
        container_font: f32,
        root_font: f32,
        env: &MediaEnv,
    ) -> Tri {
        let axis_val = |axis: ContainerAxis| match axis {
            ContainerAxis::Inline => size.width,
            ContainerAxis::Block => size.height,
        };
        let matched = match *self {
            ContainerFeature::Boolean(axis) => axis_val(axis) > 0.0,
            ContainerFeature::Compare(axis, op, ref len) => {
                op.compare(axis_val(axis), len.resolve(container_font, root_font, env))
            }
            ContainerFeature::Range {
                axis,
                low: (ref low_len, low_inc),
                high: (ref high_len, high_inc),
            } => {
                let actual = axis_val(axis);
                let low_v = low_len.resolve(container_font, root_font, env);
                let high_v = high_len.resolve(container_font, root_font, env);
                let low_ok = if low_inc {
                    CmpOp::Ge.compare(actual, low_v)
                } else {
                    CmpOp::Gt.compare(actual, low_v)
                };
                let high_ok = if high_inc {
                    CmpOp::Le.compare(actual, high_v)
                } else {
                    CmpOp::Lt.compare(actual, high_v)
                };
                low_ok && high_ok
            }
            ContainerFeature::Unknown => return Tri::Unknown,
        };
        if matched { Tri::True } else { Tri::False }
    }

    fn needs_block_size(&self) -> bool {
        matches!(
            self,
            ContainerFeature::Boolean(ContainerAxis::Block)
                | ContainerFeature::Compare(ContainerAxis::Block, _, _)
                | ContainerFeature::Range {
                    axis: ContainerAxis::Block,
                    ..
                }
        )
    }

    fn has_unknown(&self) -> bool {
        matches!(self, ContainerFeature::Unknown)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContainerCondition {
    Feature(ContainerFeature),
    Not(Box<ContainerCondition>),
    And(Vec<ContainerCondition>),
    Or(Vec<ContainerCondition>),
    Unknown,
}

impl ContainerCondition {
    pub fn eval(
        &self,
        size: ContainerSize,
        container_font: f32,
        root_font: f32,
        env: &MediaEnv,
    ) -> Tri {
        match self {
            ContainerCondition::Feature(f) => f.eval(size, container_font, root_font, env),
            ContainerCondition::Not(inner) => {
                inner.eval(size, container_font, root_font, env).negate()
            }
            ContainerCondition::And(items) => {
                let mut acc = Tri::True;
                for item in items {
                    acc = acc.and(item.eval(size, container_font, root_font, env));
                    if acc == Tri::False {
                        return Tri::False;
                    }
                }
                acc
            }
            ContainerCondition::Or(items) => {
                let mut acc = Tri::False;
                for item in items {
                    acc = acc.or(item.eval(size, container_font, root_font, env));
                    if acc == Tri::True {
                        return Tri::True;
                    }
                }
                acc
            }
            ContainerCondition::Unknown => Tri::Unknown,
        }
    }

    fn needs_block_size(&self) -> bool {
        match self {
            ContainerCondition::Feature(f) => f.needs_block_size(),
            ContainerCondition::Not(inner) => inner.needs_block_size(),
            ContainerCondition::And(items) | ContainerCondition::Or(items) => {
                items.iter().any(ContainerCondition::needs_block_size)
            }
            ContainerCondition::Unknown => false,
        }
    }

    fn has_unknown(&self) -> bool {
        match self {
            ContainerCondition::Feature(f) => f.has_unknown(),
            ContainerCondition::Not(inner) => inner.has_unknown(),
            ContainerCondition::And(items) | ContainerCondition::Or(items) => {
                items.iter().any(ContainerCondition::has_unknown)
            }
            ContainerCondition::Unknown => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContainerQueryArm {
    pub name: Option<String>,
    pub condition: ContainerCondition,
    pub needs_block_size: bool,
    pub has_unknown: bool,
}

impl ContainerQueryArm {
    pub fn matches_container_meta(&self, style: &crate::style::computed::ComputedStyle) -> bool {
        if self.has_unknown {
            return false;
        }
        let axis_ok = if self.needs_block_size {
            style.container_type == crate::style::computed::ContainerType::Size
        } else {
            matches!(
                style.container_type,
                crate::style::computed::ContainerType::InlineSize
                    | crate::style::computed::ContainerType::Size
            )
        };
        if !axis_ok {
            return false;
        }
        match &self.name {
            Some(want) => style.container_name.iter().any(|n| n == want),
            None => true,
        }
    }

    pub fn evaluate(
        &self,
        size: ContainerSize,
        container_font: f32,
        root_font: f32,
        env: &MediaEnv,
    ) -> bool {
        self.condition.eval(size, container_font, root_font, env) == Tri::True
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContainerQuery {
    pub arms: Vec<ContainerQueryArm>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    pub conditions: Vec<MediaList>,
    pub container_conditions: Vec<ContainerQuery>,
    pub layer: Option<LayerPath>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keyframe {
    pub offsets: Vec<f32>,
    pub declarations: Vec<Declaration>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keyframes {
    pub name: String,
    pub frames: Vec<Keyframe>,
    pub conditions: Vec<MediaList>,
    pub layer: Option<LayerPath>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stylesheet {
    pub rules: Vec<StyleRule>,
    pub layer_events: Vec<LayerEvent>,
    pub keyframes: Vec<Keyframes>,
    pub font_faces: Vec<FontFace>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    pub family: String,
    pub sources: Vec<FontSource>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FontSource {
    pub url: String,
    pub format: Option<String>,
}

impl FontSource {
    pub fn decodable(&self) -> bool {
        match self.format.as_deref() {
            None => true,
            Some(f) => matches!(
                f.to_ascii_lowercase().as_str(),
                "truetype"
                    | "opentype"
                    | "truetype-variations"
                    | "opentype-variations"
                    | "collection"
                    | "woff2"
                    | "woff2-variations"
            ),
        }
    }
}

fn font_face(decls: &[Declaration]) -> Result<FontFace, String> {
    let mut family = None;
    let mut sources = Vec::new();
    for d in decls {
        match d.name.as_str() {
            "font-family" => {
                family = match words(&d.value).as_slice() {
                    [Tok::Str(s)] if !s.trim().is_empty() => Some(s.trim().to_string()),
                    ws if !ws.is_empty() && ws.iter().all(|t| matches!(t, Tok::Ident(_))) => Some(
                        ws.iter()
                            .filter_map(|t| match t {
                                Tok::Ident(i) => Some(i.as_str()),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                            .join(" "),
                    ),
                    _ => None,
                }
            }
            "src" => {
                sources = split_commas(&d.value)
                    .iter()
                    .filter_map(|part| font_source(&trim(part.clone())))
                    .collect()
            }
            _ => {}
        }
    }
    match (family, sources.is_empty()) {
        (None, _) => Err("@font-face without a usable font-family".into()),
        (Some(f), true) => Err(format!("@font-face \"{f}\" has no url source")),
        (Some(family), false) => Ok(FontFace { family, sources }),
    }
}

fn font_source(toks: &[Tok]) -> Option<FontSource> {
    let ws = words(toks);
    let url = match ws.first()? {
        Tok::Url(u) => u.clone(),
        Tok::Func(name, args) if name.eq_ignore_ascii_case("url") => match words(args).as_slice() {
            [Tok::Str(u)] => u.clone(),
            _ => return None,
        },
        _ => return None,
    };
    let format = match &ws[1..] {
        [] => None,
        [Tok::Func(name, args)] if name.eq_ignore_ascii_case("format") => {
            match words(args).as_slice() {
                [Tok::Str(f)] | [Tok::Ident(f)] => Some(f.clone()),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(FontSource { url, format })
}

impl Stylesheet {
    pub fn parse(css: &str) -> Stylesheet {
        let mut sheet = Stylesheet::default();
        let mut parser = Parser::new(css);
        let mut anon = 0u64;
        parse_rule_block(
            &mut parser,
            ParseCtx::default(),
            &mut sheet,
            &mut anon,
            true,
        );
        sheet
    }
}

pub fn parse_declarations(css: &str, warnings: &mut Vec<String>) -> Vec<Declaration> {
    let mut parser = Parser::new(css);
    declarations_in(&mut parser, warnings)
}

enum Item {
    Done,
    Ignored,
}

#[derive(Clone, Default)]
struct ParseCtx {
    conditions: Vec<MediaList>,
    container_conditions: Vec<ContainerQuery>,
    layer: LayerPath,
    parent_selectors: Option<Vec<Selector>>,
    style_depth: usize,
    at_depth: usize,
}

struct BlockParser<'s> {
    sheet: &'s mut Stylesheet,
    anon: &'s mut u64,
    ctx: ParseCtx,
    pending_decls: Vec<Declaration>,
    emitted_any: bool,
}

impl BlockParser<'_> {
    fn flush_pending(&mut self) {
        if self.pending_decls.is_empty() {
            return;
        }
        let Some(selectors) = self.ctx.parent_selectors.clone() else {
            self.pending_decls.clear();
            return;
        };
        let declarations = std::mem::take(&mut self.pending_decls);
        self.push_rule(selectors, declarations);
    }

    fn push_rule(&mut self, selectors: Vec<Selector>, declarations: Vec<Declaration>) {
        self.emitted_any = true;
        self.sheet.rules.push(StyleRule {
            selectors,
            declarations,
            conditions: self.ctx.conditions.clone(),
            container_conditions: self.ctx.container_conditions.clone(),
            layer: (!self.ctx.layer.is_empty()).then(|| self.ctx.layer.clone()),
        });
    }

    fn next_anon(&mut self) -> u64 {
        let id = *self.anon;
        *self.anon = self.anon.saturating_add(1);
        id
    }

    fn extended_layer(&self, extra: &[LayerSegment]) -> Option<LayerPath> {
        if self.ctx.layer.len().saturating_add(extra.len()) > MAX_LAYER_SEGMENTS {
            return None;
        }
        let mut path = self.ctx.layer.clone();
        path.extend_from_slice(extra);
        Some(path)
    }
}

enum AtPrelude {
    Media(MediaList),
    Supports(Result<bool, CondErr>, String),
    Layer(Vec<Tok>),
    Container(Result<ContainerQuery, CondErr>, String),
    Keyframes(String),
    FontFace,
    Unsupported(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CondErr {
    Invalid,
    TooDeep,
}

fn finish_declaration(
    name: CowRcStr<'_>,
    mut value: Vec<Tok>,
    warnings: &mut Vec<String>,
) -> Option<Declaration> {
    let name = if name.starts_with("--") {
        name.to_string()
    } else {
        name.to_ascii_lowercase()
    };
    let mut important = false;
    let w: Vec<usize> = value
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t, Tok::Ws))
        .map(|(i, _)| i)
        .collect();
    if w.len() >= 2 {
        let (a, b) = (w[w.len() - 2], w[w.len() - 1]);
        if matches!(value[a], Tok::Delim('!'))
            && matches!(&value[b], Tok::Ident(i) if i.eq_ignore_ascii_case("important"))
        {
            important = true;
            value.truncate(a);
            value = trim(value);
        }
    }
    if value.is_empty() && !name.starts_with("--") {
        warnings.push(format!("empty value for {name}"));
        return None;
    }
    Some(Declaration {
        name,
        value,
        important,
    })
}

impl<'i> QualifiedRuleParser<'i> for BlockParser<'_> {
    type Prelude = Result<Vec<Selector>, String>;
    type QualifiedRule = Item;
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<Self::Prelude, ParseError<()>> {
        let toks = tokenize(input);
        let parsed = match &self.ctx.parent_selectors {
            Some(parent) => selector::parse_nested_list(&toks, parent),
            None => selector::parse_list(&toks),
        };
        Ok(parsed.map_err(|e| format!("{} in `{}`", e.0, super::token::serialize(&toks))))
    }

    fn parse_block(
        &mut self,
        prelude: Self::Prelude,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Item, ParseError<()>> {
        self.flush_pending();
        if self.ctx.parent_selectors.is_some() && self.ctx.style_depth >= MAX_STYLE_NESTING_DEPTH {
            self.sheet
                .warnings
                .push("dropped rule: style nesting exceeds maximum depth".into());
            while input.next().is_ok() {}
            return Ok(Item::Ignored);
        }
        if self.ctx.at_depth + self.ctx.style_depth >= MAX_AT_RULE_DEPTH {
            self.sheet
                .warnings
                .push("dropped rule: block nesting exceeds maximum depth".into());
            while input.next().is_ok() {}
            return Ok(Item::Ignored);
        }
        match prelude {
            Ok(selectors) => {
                self.emitted_any = true;
                let child_ctx = ParseCtx {
                    conditions: self.ctx.conditions.clone(),
                    container_conditions: self.ctx.container_conditions.clone(),
                    layer: self.ctx.layer.clone(),
                    parent_selectors: Some(selectors),
                    style_depth: self.ctx.style_depth + 1,
                    at_depth: self.ctx.at_depth,
                };
                parse_rule_block(input, child_ctx, self.sheet, self.anon, false);
                Ok(Item::Done)
            }
            Err(msg) => {
                self.sheet.warnings.push(format!("dropped rule: {msg}"));
                while input.next().is_ok() {}
                Ok(Item::Ignored)
            }
        }
    }
}

impl<'i> AtRuleParser<'i> for BlockParser<'_> {
    type Prelude = AtPrelude;
    type AtRule = Item;
    type Error = ();

    fn parse_prelude(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<AtPrelude, ParseError<()>> {
        let toks = tokenize(input);
        Ok(match name.to_ascii_lowercase().as_str() {
            "media" => AtPrelude::Media(parse_media_list(&toks, &mut self.sheet.warnings)),
            "supports" => AtPrelude::Supports(
                parse_supports_condition(&toks, 0),
                super::token::serialize(&toks),
            ),
            "layer" => AtPrelude::Layer(toks),
            "container" => {
                AtPrelude::Container(parse_container_query(&toks), super::token::serialize(&toks))
            }
            "keyframes" => match words(&toks).as_slice() {
                [Tok::Ident(n)] | [Tok::Str(n)] => AtPrelude::Keyframes(n.clone()),
                _ => AtPrelude::Unsupported("@keyframes without a name".into()),
            },
            "font-face" => AtPrelude::FontFace,
            other => AtPrelude::Unsupported(format!("@{other}")),
        })
    }

    fn rule_without_block(&mut self, prelude: AtPrelude, _start: &ParserState) -> Result<Item, ()> {
        match prelude {
            AtPrelude::Layer(toks) => {
                if let Some(names) = parse_layer_statement(&toks) {
                    for segs in names {
                        let extra: Vec<LayerSegment> =
                            segs.into_iter().map(LayerSegment::Named).collect();
                        if let Some(path) = self.extended_layer(&extra) {
                            self.sheet.layer_events.push(LayerEvent {
                                path,
                                conditions: self.ctx.conditions.clone(),
                            });
                        } else {
                            self.sheet
                                .warnings
                                .push("layer nesting exceeds maximum depth".into());
                        }
                    }
                    return Ok(Item::Done);
                }
                self.sheet.warnings.push(format!(
                    "invalid @layer statement `{}`",
                    super::token::serialize(&toks)
                ));
                Ok(Item::Ignored)
            }
            AtPrelude::Unsupported(name) => {
                self.sheet
                    .warnings
                    .push(format!("unsupported at-rule {name}"));
                Ok(Item::Ignored)
            }
            AtPrelude::Supports(_, raw) => {
                self.sheet
                    .warnings
                    .push(format!("@supports without block `{raw}`"));
                Ok(Item::Ignored)
            }
            AtPrelude::Container(_, raw) => {
                self.sheet
                    .warnings
                    .push(format!("@container without block `{raw}`"));
                Ok(Item::Ignored)
            }
            _ => Ok(Item::Ignored),
        }
    }

    fn parse_block(
        &mut self,
        prelude: AtPrelude,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Item, ParseError<()>> {
        self.flush_pending();
        if self.ctx.at_depth + self.ctx.style_depth >= MAX_AT_RULE_DEPTH {
            self.sheet
                .warnings
                .push("dropped rule: at-rule nesting exceeds maximum depth".into());
            while input.next().is_ok() {}
            return Ok(Item::Ignored);
        }
        match prelude {
            AtPrelude::Media(list) => {
                self.emitted_any = true;
                let mut child_ctx = self.ctx.clone();
                child_ctx.conditions.push(list);
                child_ctx.at_depth += 1;
                parse_rule_block(input, child_ctx, self.sheet, self.anon, false);
                Ok(Item::Done)
            }
            AtPrelude::Supports(Ok(true), _) => {
                self.emitted_any = true;
                let mut child_ctx = self.ctx.clone();
                child_ctx.at_depth += 1;
                parse_rule_block(input, child_ctx, self.sheet, self.anon, false);
                Ok(Item::Done)
            }
            AtPrelude::Supports(Ok(false), _) => {
                while input.next().is_ok() {}
                Ok(Item::Done)
            }
            AtPrelude::Supports(Err(CondErr::TooDeep), _) => {
                self.sheet
                    .warnings
                    .push("@supports condition exceeds maximum depth".into());
                while input.next().is_ok() {}
                Ok(Item::Ignored)
            }
            AtPrelude::Supports(Err(CondErr::Invalid), raw) => {
                self.sheet
                    .warnings
                    .push(format!("invalid @supports condition `{raw}`"));
                while input.next().is_ok() {}
                Ok(Item::Ignored)
            }
            AtPrelude::Layer(toks) => {
                let extra = if words(&toks).is_empty() {
                    vec![LayerSegment::Anon(self.next_anon())]
                } else if let Some(segs) = parse_layer_name(&toks) {
                    segs.into_iter().map(LayerSegment::Named).collect()
                } else {
                    self.sheet.warnings.push(format!(
                        "invalid @layer name `{}`",
                        super::token::serialize(&toks)
                    ));
                    while input.next().is_ok() {}
                    return Ok(Item::Ignored);
                };
                let Some(path) = self.extended_layer(&extra) else {
                    self.sheet
                        .warnings
                        .push("layer nesting exceeds maximum depth".into());
                    while input.next().is_ok() {}
                    return Ok(Item::Ignored);
                };
                self.emitted_any = true;
                self.sheet.layer_events.push(LayerEvent {
                    path: path.clone(),
                    conditions: self.ctx.conditions.clone(),
                });
                let mut child_ctx = self.ctx.clone();
                child_ctx.layer = path;
                child_ctx.at_depth += 1;
                parse_rule_block(input, child_ctx, self.sheet, self.anon, false);
                Ok(Item::Done)
            }
            AtPrelude::Container(Ok(query), _) => {
                self.emitted_any = true;
                let mut child_ctx = self.ctx.clone();
                child_ctx.container_conditions.push(query);
                child_ctx.at_depth += 1;
                parse_rule_block(input, child_ctx, self.sheet, self.anon, false);
                Ok(Item::Done)
            }
            AtPrelude::Container(Err(CondErr::TooDeep), _) => {
                self.sheet
                    .warnings
                    .push("@container condition exceeds maximum depth".into());
                while input.next().is_ok() {}
                Ok(Item::Ignored)
            }
            AtPrelude::Container(Err(CondErr::Invalid), raw) => {
                self.sheet
                    .warnings
                    .push(format!("invalid @container query `{raw}`"));
                while input.next().is_ok() {}
                Ok(Item::Ignored)
            }
            AtPrelude::Keyframes(name) => {
                if self.ctx.parent_selectors.is_some() {
                    self.sheet
                        .warnings
                        .push("unsupported nested @keyframes inside style rule".into());
                    while input.next().is_ok() {}
                    return Ok(Item::Ignored);
                }
                let frames = parse_keyframes(input, &mut self.sheet.warnings);
                self.sheet.keyframes.push(Keyframes {
                    name,
                    frames,
                    conditions: self.ctx.conditions.clone(),
                    layer: (!self.ctx.layer.is_empty()).then(|| self.ctx.layer.clone()),
                });
                Ok(Item::Done)
            }
            AtPrelude::FontFace => {
                if self.ctx.parent_selectors.is_some() {
                    self.sheet
                        .warnings
                        .push("unsupported nested @font-face inside style rule".into());
                    while input.next().is_ok() {}
                    return Ok(Item::Ignored);
                }
                let decls = declarations_in(input, &mut self.sheet.warnings);
                match font_face(&decls) {
                    Ok(face) => self.sheet.font_faces.push(face),
                    Err(msg) => self.sheet.warnings.push(format!("dropped rule: {msg}")),
                }
                Ok(Item::Done)
            }
            AtPrelude::Unsupported(name) => {
                self.sheet
                    .warnings
                    .push(format!("unsupported at-rule {name}"));
                while input.next().is_ok() {}
                Ok(Item::Ignored)
            }
        }
    }
}

impl<'i> DeclarationParser<'i> for BlockParser<'_> {
    type Declaration = Item;
    type Error = ();

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _start: &ParserState,
    ) -> Result<Item, ParseError<()>> {
        let Some(value) = (if name.starts_with("--") {
            Some(tokenize(input))
        } else {
            tokenize_declaration(input)
        }) else {
            return Err(input.new_error_for_next_token());
        };
        if let Some(decl) = finish_declaration(name, value, &mut self.sheet.warnings) {
            self.pending_decls.push(decl);
            Ok(Item::Done)
        } else {
            Ok(Item::Ignored)
        }
    }
}

impl<'i> RuleBodyItemParser<'i, Item, ()> for BlockParser<'_> {
    fn parse_declarations(&self) -> bool {
        self.ctx.parent_selectors.is_some()
    }
    fn parse_qualified(&self) -> bool {
        true
    }
}

fn parse_rule_block(
    input: &mut Parser<'_>,
    ctx: ParseCtx,
    sheet: &mut Stylesheet,
    anon: &mut u64,
    top: bool,
) {
    let in_style = ctx.parent_selectors.is_some();
    let mut bp = BlockParser {
        sheet: &mut *sheet,
        anon,
        ctx,
        pending_decls: Vec::new(),
        emitted_any: false,
    };
    let errors: Vec<String> = if top {
        StyleSheetParser::new(input, &mut bp)
            .filter_map(|r| r.err().map(|(_, slice, _)| slice.to_string()))
            .collect()
    } else {
        RuleBodyParser::new(input, &mut bp)
            .filter_map(|r| r.err().map(|(_, slice, _)| slice.to_string()))
            .collect()
    };
    if !bp.pending_decls.is_empty() {
        bp.flush_pending();
    } else if in_style
        && !bp.emitted_any
        && let Some(selectors) = bp.ctx.parent_selectors.clone()
    {
        bp.push_rule(selectors, Vec::new());
    }
    for slice in errors {
        let label = if in_style {
            "invalid declaration"
        } else {
            "invalid rule"
        };
        sheet.warnings.push(format!("{label} `{}`", slice.trim()));
    }
}

fn parse_layer_name(toks: &[Tok]) -> Option<Vec<String>> {
    let trimmed = trim(toks.to_vec());
    if trimmed.is_empty() || trimmed.iter().any(|t| matches!(t, Tok::Ws)) {
        return None;
    }
    let mut segs = Vec::new();
    let mut expect_ident = true;
    for tok in &trimmed {
        if expect_ident {
            let Tok::Ident(name) = tok else {
                return None;
            };
            if name.is_empty()
                || matches!(
                    name.to_ascii_lowercase().as_str(),
                    "initial" | "inherit" | "unset" | "revert" | "revert-layer"
                )
            {
                return None;
            }
            segs.push(name.clone());
            if segs.len() > MAX_LAYER_SEGMENTS {
                return None;
            }
        } else if !matches!(tok, Tok::Delim('.')) {
            return None;
        }
        expect_ident = !expect_ident;
    }
    (!expect_ident).then_some(segs)
}

fn parse_layer_statement(toks: &[Tok]) -> Option<Vec<Vec<String>>> {
    if words(toks).is_empty() {
        return None;
    }
    split_commas(toks)
        .iter()
        .map(|part| parse_layer_name(part))
        .collect()
}

fn parse_supports_condition(toks: &[Tok], depth: usize) -> Result<bool, CondErr> {
    if depth > MAX_CONDITION_DEPTH {
        return Err(CondErr::TooDeep);
    }
    let w = words(toks);
    if w.is_empty() {
        return Err(CondErr::Invalid);
    }
    if matches!(w[0], Tok::Ident(k) if k.eq_ignore_ascii_case("not")) {
        if w.len() != 2 {
            return Err(CondErr::Invalid);
        }
        return Ok(!eval_supports_in_parens(w[1], depth + 1)?);
    }
    if w.len().is_multiple_of(2) {
        return Err(CondErr::Invalid);
    }
    let mut acc = eval_supports_in_parens(w[0], depth + 1)?;
    let mut op: Option<bool> = None;
    let mut i = 1;
    while i < w.len() {
        let is_and = match w[i] {
            Tok::Ident(k) if k.eq_ignore_ascii_case("and") => true,
            Tok::Ident(k) if k.eq_ignore_ascii_case("or") => false,
            _ => return Err(CondErr::Invalid),
        };
        if op.is_some_and(|prev| prev != is_and) {
            return Err(CondErr::Invalid);
        }
        op = Some(is_and);
        let rhs = eval_supports_in_parens(w[i + 1], depth + 1)?;
        acc = if is_and { acc && rhs } else { acc || rhs };
        i += 2;
    }
    Ok(acc)
}

fn eval_supports_in_parens(tok: &Tok, depth: usize) -> Result<bool, CondErr> {
    if depth > MAX_CONDITION_DEPTH {
        return Err(CondErr::TooDeep);
    }
    match tok {
        Tok::Paren(inner) => {
            if let Some((prop, val)) = split_supports_decl(inner) {
                return Ok(crate::style::computed::supports_declaration(prop, val));
            }
            match parse_supports_condition(inner, depth + 1) {
                Ok(b) => Ok(b),
                Err(CondErr::TooDeep) => Err(CondErr::TooDeep),
                Err(CondErr::Invalid) => Ok(false),
            }
        }
        Tok::Func(name, args) if name == "selector" => {
            Ok(super::selector::parse_list(args).is_ok_and(|list| list.len() == 1))
        }
        Tok::Func(_, _) => Ok(false),
        _ => Err(CondErr::Invalid),
    }
}

fn split_supports_decl(inner: &[Tok]) -> Option<(&str, &[Tok])> {
    let mut iter = inner
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t, Tok::Ws));
    let (_, Tok::Ident(prop)) = iter.next()? else {
        return None;
    };
    let (colon_idx, Tok::Colon) = iter.next()? else {
        return None;
    };
    Some((prop.as_str(), &inner[colon_idx + 1..]))
}

fn query_math(expr: &Tok, ctx: &crate::style::value::LenCtx) -> Option<f32> {
    match crate::style::value::absolutize(std::slice::from_ref(expr), ctx).as_slice() {
        [Tok::Dim(v, u)] if u == "px" && v.is_finite() => Some(*v),
        _ => None,
    }
}

fn parse_container_length(tok: &Tok) -> Option<ContainerLength> {
    match tok {
        Tok::Func(_, _) => query_math(tok, &Default::default())
            .map(|_| ContainerLength::Math(Box::new(tok.clone()))),
        Tok::Dim(v, u) if v.is_finite() => Some(match u.as_str() {
            "px" => ContainerLength::Px(*v),
            "pt" => ContainerLength::Px(*v * 96.0 / 72.0),
            "pc" => ContainerLength::Px(*v * 16.0),
            "in" => ContainerLength::Px(*v * 96.0),
            "cm" => ContainerLength::Px(*v * 96.0 / 2.54),
            "mm" => ContainerLength::Px(*v * 96.0 / 25.4),
            "q" => ContainerLength::Px(*v * 96.0 / 101.6),
            "em" => ContainerLength::Em(*v),
            "rem" => ContainerLength::Rem(*v),
            "vw" | "svw" | "lvw" | "dvw" => ContainerLength::Vw(*v),
            "vh" | "svh" | "lvh" | "dvh" => ContainerLength::Vh(*v),
            "vmin" => ContainerLength::Vmin(*v),
            "vmax" => ContainerLength::Vmax(*v),
            _ => return None,
        }),
        Tok::Number(v) if *v == 0.0 => Some(ContainerLength::Px(0.0)),
        _ => None,
    }
}

fn parse_container_axis(name: &str) -> Option<ContainerAxis> {
    match name.to_ascii_lowercase().as_str() {
        "width" | "inline-size" => Some(ContainerAxis::Inline),
        "height" | "block-size" => Some(ContainerAxis::Block),
        _ => None,
    }
}

fn parse_container_feature(inner: &[Tok]) -> Option<ContainerFeature> {
    let w = words(inner);
    if let [Tok::Ident(name), Tok::Colon, val] = w.as_slice() {
        let len = parse_container_length(val)?;
        return Some(match name.to_ascii_lowercase().as_str() {
            "width" | "inline-size" => {
                ContainerFeature::Compare(ContainerAxis::Inline, CmpOp::Eq, len)
            }
            "min-width" | "min-inline-size" => {
                ContainerFeature::Compare(ContainerAxis::Inline, CmpOp::Ge, len)
            }
            "max-width" | "max-inline-size" => {
                ContainerFeature::Compare(ContainerAxis::Inline, CmpOp::Le, len)
            }
            "height" | "block-size" => {
                ContainerFeature::Compare(ContainerAxis::Block, CmpOp::Eq, len)
            }
            "min-height" | "min-block-size" => {
                ContainerFeature::Compare(ContainerAxis::Block, CmpOp::Ge, len)
            }
            "max-height" | "max-block-size" => {
                ContainerFeature::Compare(ContainerAxis::Block, CmpOp::Le, len)
            }
            _ => return None,
        });
    }
    enum RangeTok {
        Axis(ContainerAxis),
        Len(ContainerLength),
        Op(CmpOp),
    }
    let mut seq = Vec::new();
    let mut i = 0;
    while i < inner.len() {
        match &inner[i] {
            Tok::Ws => {
                i += 1;
            }
            Tok::Delim('<') => {
                if matches!(inner.get(i + 1), Some(Tok::Delim('='))) {
                    seq.push(RangeTok::Op(CmpOp::Le));
                    i += 2;
                } else {
                    seq.push(RangeTok::Op(CmpOp::Lt));
                    i += 1;
                }
            }
            Tok::Delim('>') => {
                if matches!(inner.get(i + 1), Some(Tok::Delim('='))) {
                    seq.push(RangeTok::Op(CmpOp::Ge));
                    i += 2;
                } else {
                    seq.push(RangeTok::Op(CmpOp::Gt));
                    i += 1;
                }
            }
            Tok::Delim('=') => {
                seq.push(RangeTok::Op(CmpOp::Eq));
                i += 1;
            }
            Tok::Ident(s) => {
                let axis = parse_container_axis(s)?;
                seq.push(RangeTok::Axis(axis));
                i += 1;
            }
            other => {
                let len = parse_container_length(other)?;
                seq.push(RangeTok::Len(len));
                i += 1;
            }
        }
    }
    match seq.as_slice() {
        [RangeTok::Axis(axis)] => Some(ContainerFeature::Boolean(*axis)),
        [RangeTok::Axis(axis), RangeTok::Op(op), RangeTok::Len(len)] => {
            Some(ContainerFeature::Compare(*axis, *op, len.clone()))
        }
        [RangeTok::Len(len), RangeTok::Op(op), RangeTok::Axis(axis)] => {
            Some(ContainerFeature::Compare(*axis, op.flip(), len.clone()))
        }
        [
            RangeTok::Len(a),
            RangeTok::Op(op1),
            RangeTok::Axis(axis),
            RangeTok::Op(op2),
            RangeTok::Len(b),
        ] => match (*op1, *op2) {
            (CmpOp::Lt | CmpOp::Le, CmpOp::Lt | CmpOp::Le) => Some(ContainerFeature::Range {
                axis: *axis,
                low: (a.clone(), *op1 == CmpOp::Le),
                high: (b.clone(), *op2 == CmpOp::Le),
            }),
            (CmpOp::Gt | CmpOp::Ge, CmpOp::Gt | CmpOp::Ge) => Some(ContainerFeature::Range {
                axis: *axis,
                low: (b.clone(), *op2 == CmpOp::Ge),
                high: (a.clone(), *op1 == CmpOp::Ge),
            }),
            _ => None,
        },
        _ => None,
    }
}

fn parse_container_cond(w: &[&Tok], depth: usize) -> Result<ContainerCondition, CondErr> {
    if depth > MAX_CONDITION_DEPTH {
        return Err(CondErr::TooDeep);
    }
    if w.is_empty() {
        return Err(CondErr::Invalid);
    }
    if matches!(w[0], Tok::Ident(k) if k.eq_ignore_ascii_case("not")) {
        if w.len() != 2 {
            return Err(CondErr::Invalid);
        }
        return Ok(ContainerCondition::Not(Box::new(
            parse_container_in_parens(w[1], depth + 1)?,
        )));
    }
    if w.len().is_multiple_of(2) {
        return Err(CondErr::Invalid);
    }
    let first = parse_container_in_parens(w[0], depth + 1)?;
    if w.len() == 1 {
        return Ok(first);
    }
    let mut items = vec![first];
    let mut op: Option<bool> = None;
    let mut i = 1;
    while i < w.len() {
        let is_and = match w[i] {
            Tok::Ident(k) if k.eq_ignore_ascii_case("and") => true,
            Tok::Ident(k) if k.eq_ignore_ascii_case("or") => false,
            _ => return Err(CondErr::Invalid),
        };
        if op.is_some_and(|prev| prev != is_and) {
            return Err(CondErr::Invalid);
        }
        op = Some(is_and);
        items.push(parse_container_in_parens(w[i + 1], depth + 1)?);
        i += 2;
    }
    Ok(if op == Some(true) {
        ContainerCondition::And(items)
    } else {
        ContainerCondition::Or(items)
    })
}

fn parse_container_in_parens(tok: &Tok, depth: usize) -> Result<ContainerCondition, CondErr> {
    if depth > MAX_CONDITION_DEPTH {
        return Err(CondErr::TooDeep);
    }
    match tok {
        Tok::Paren(inner) => {
            if let Some(feat) = parse_container_feature(inner) {
                return Ok(ContainerCondition::Feature(feat));
            }
            let w = words(inner);
            match parse_container_cond(&w, depth + 1) {
                Ok(cond) => Ok(cond),
                Err(CondErr::TooDeep) => Err(CondErr::TooDeep),
                Err(CondErr::Invalid) => Ok(ContainerCondition::Unknown),
            }
        }
        Tok::Func(_, _) => Ok(ContainerCondition::Unknown),
        _ => Err(CondErr::Invalid),
    }
}

fn parse_container_query_arm(toks: &[Tok]) -> Result<ContainerQueryArm, CondErr> {
    let w = words(toks);
    if w.is_empty() {
        return Err(CondErr::Invalid);
    }
    let (name, rest) = match w[0] {
        Tok::Ident(id) if !id.eq_ignore_ascii_case("not") => {
            if !crate::style::computed::is_valid_container_name(id) {
                return Err(CondErr::Invalid);
            }
            (Some(id.clone()), &w[1..])
        }
        _ => (None, w.as_slice()),
    };
    let condition = parse_container_cond(rest, 0)?;
    let needs_block_size = condition.needs_block_size();
    let has_unknown = condition.has_unknown();
    Ok(ContainerQueryArm {
        name,
        condition,
        needs_block_size,
        has_unknown,
    })
}

fn parse_container_query(toks: &[Tok]) -> Result<ContainerQuery, CondErr> {
    let parts = split_commas(toks);
    if parts.is_empty() || parts.len() > selector::MAX_SELECTORS_PER_RULE {
        return Err(CondErr::Invalid);
    }
    let mut arms = Vec::with_capacity(parts.len());
    for part in &parts {
        arms.push(parse_container_query_arm(part)?);
    }
    Ok(ContainerQuery { arms })
}

struct Decls<'w> {
    warnings: &'w mut Vec<String>,
}

impl<'i> DeclarationParser<'i> for Decls<'_> {
    type Declaration = Option<Declaration>;
    type Error = ();

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _start: &ParserState,
    ) -> Result<Option<Declaration>, ParseError<()>> {
        let value = tokenize(input);
        Ok(finish_declaration(name, value, self.warnings))
    }
}

impl<'i> AtRuleParser<'i> for Decls<'_> {
    type Prelude = ();
    type AtRule = Option<Declaration>;
    type Error = ();
}

impl<'i> QualifiedRuleParser<'i> for Decls<'_> {
    type Prelude = ();
    type QualifiedRule = Option<Declaration>;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Option<Declaration>, ()> for Decls<'_> {
    fn parse_declarations(&self) -> bool {
        true
    }
    fn parse_qualified(&self) -> bool {
        false
    }
}

fn declarations_in(input: &mut Parser<'_>, warnings: &mut Vec<String>) -> Vec<Declaration> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    {
        let mut p = Decls {
            warnings: &mut *warnings,
        };
        for r in RuleBodyParser::new(input, &mut p) {
            match r {
                Ok(Some(d)) => out.push(d),
                Ok(None) => {}
                Err((_, slice, _)) => {
                    errors.push(format!("invalid declaration `{}`", slice.trim()))
                }
            }
        }
    }
    warnings.extend(errors);
    out
}

struct FrameList<'w> {
    warnings: &'w mut Vec<String>,
}

impl<'i> QualifiedRuleParser<'i> for FrameList<'_> {
    type Prelude = Vec<f32>;
    type QualifiedRule = Option<Keyframe>;
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<Vec<f32>, ParseError<()>> {
        let toks = tokenize(input);
        let mut offsets = Vec::new();
        for part in split_commas(&toks) {
            match words(&part).as_slice() {
                [Tok::Ident(i)] if i.eq_ignore_ascii_case("from") => offsets.push(0.0),
                [Tok::Ident(i)] if i.eq_ignore_ascii_case("to") => offsets.push(1.0),
                [Tok::Percent(p)] if (0.0..=100.0).contains(p) => offsets.push(p / 100.0),
                _ => return Err(input.new_error_for_next_token()),
            }
        }
        Ok(offsets)
    }

    fn parse_block(
        &mut self,
        offsets: Vec<f32>,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Option<Keyframe>, ParseError<()>> {
        let declarations = declarations_in(input, self.warnings);
        Ok(Some(Keyframe {
            offsets,
            declarations,
        }))
    }
}

impl<'i> AtRuleParser<'i> for FrameList<'_> {
    type Prelude = ();
    type AtRule = Option<Keyframe>;
    type Error = ();
}

impl<'i> DeclarationParser<'i> for FrameList<'_> {
    type Declaration = Option<Keyframe>;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Option<Keyframe>, ()> for FrameList<'_> {
    fn parse_declarations(&self) -> bool {
        false
    }
    fn parse_qualified(&self) -> bool {
        true
    }
}

fn parse_keyframes(input: &mut Parser<'_>, warnings: &mut Vec<String>) -> Vec<Keyframe> {
    let mut frames = Vec::new();
    let mut errors = Vec::new();
    {
        let mut p = FrameList {
            warnings: &mut *warnings,
        };
        for r in RuleBodyParser::new(input, &mut p) {
            match r {
                Ok(Some(f)) => frames.push(f),
                Ok(None) => {}
                Err((_, slice, _)) => errors.push(format!("invalid keyframe `{}`", slice.trim())),
            }
        }
    }
    warnings.extend(errors);
    frames
}

fn media_length(tok: &Tok, rem: f32) -> Option<f32> {
    match tok {
        Tok::Dim(v, u) if u == "px" => Some(*v),
        Tok::Dim(v, u) if u == "rem" || u == "em" => Some(v * rem),
        Tok::Number(v) if *v == 0.0 => Some(0.0),
        _ => None,
    }
}

fn parse_feature(inner: &[Tok]) -> MediaFeature {
    let w = words(inner);
    let rem = MediaEnv::default().rem;
    match w.as_slice() {
        [Tok::Ident(name), Tok::Colon, value] => {
            let name = name.to_ascii_lowercase();
            let len = || media_length(value, rem);
            match (name.as_str(), value) {
                ("min-width", _) => len().map_or(MediaFeature::Unknown, MediaFeature::MinWidth),
                ("max-width", _) => len().map_or(MediaFeature::Unknown, MediaFeature::MaxWidth),
                ("min-height", _) => len().map_or(MediaFeature::Unknown, MediaFeature::MinHeight),
                ("max-height", _) => len().map_or(MediaFeature::Unknown, MediaFeature::MaxHeight),
                ("prefers-color-scheme", Tok::Ident(v)) if v == "dark" => {
                    MediaFeature::ColorScheme(true)
                }
                ("prefers-color-scheme", Tok::Ident(v)) if v == "light" => {
                    MediaFeature::ColorScheme(false)
                }
                ("prefers-reduced-motion", Tok::Ident(v)) if v == "reduce" => {
                    MediaFeature::ReducedMotion(true)
                }
                ("prefers-reduced-motion", Tok::Ident(v)) if v == "no-preference" => {
                    MediaFeature::ReducedMotion(false)
                }
                _ => MediaFeature::Unknown,
            }
        }
        [Tok::Ident(name), Tok::Delim(op), rest @ ..] => {
            let (inclusive, value) = match rest {
                [Tok::Delim('='), v] => (true, *v),
                [v] => (false, *v),
                _ => return MediaFeature::Unknown,
            };
            let Some(v) = media_length(value, rem) else {
                return MediaFeature::Unknown;
            };
            let step = if inclusive { 0.0 } else { 0.01 };
            match (name.to_ascii_lowercase().as_str(), op) {
                ("width", '>') => MediaFeature::MinWidth(v + step),
                ("width", '<') => MediaFeature::MaxWidth(v - step),
                ("height", '>') => MediaFeature::MinHeight(v + step),
                ("height", '<') => MediaFeature::MaxHeight(v - step),
                _ => MediaFeature::Unknown,
            }
        }
        _ => MediaFeature::Unknown,
    }
}

fn parse_media_list(toks: &[Tok], warnings: &mut Vec<String>) -> MediaList {
    let mut list = Vec::new();
    for part in split_commas(toks) {
        let w = words(&part);
        let mut q = MediaQuery {
            negated: false,
            media_type_matches: true,
            features: Vec::new(),
        };
        let mut valid = true;
        let mut expect_feature = true;
        for (i, t) in w.iter().enumerate() {
            match t {
                Tok::Ident(id) if i == 0 && id.eq_ignore_ascii_case("not") => q.negated = true,
                Tok::Ident(id) if i <= 1 && id.eq_ignore_ascii_case("only") => {}
                Tok::Ident(id)
                    if q.features.is_empty()
                        && matches!(id.to_ascii_lowercase().as_str(), "all" | "screen") =>
                {
                    expect_feature = false
                }
                Tok::Ident(id) if q.features.is_empty() && id.eq_ignore_ascii_case("print") => {
                    q.media_type_matches = false;
                    expect_feature = false
                }
                Tok::Ident(id) if id.eq_ignore_ascii_case("and") && !expect_feature => {
                    expect_feature = true
                }
                Tok::Paren(inner) if expect_feature => {
                    let f = parse_feature(inner);
                    if f == MediaFeature::Unknown {
                        warnings.push(format!(
                            "unsupported media feature ({})",
                            super::token::serialize(inner)
                        ));
                    }
                    q.features.push(f);
                    expect_feature = false;
                }
                _ => valid = false,
            }
        }
        if !valid || (expect_feature && !w.is_empty()) {
            warnings.push(format!(
                "invalid media query `{}`",
                super::token::serialize(&part)
            ));
            q = MediaQuery {
                negated: false,
                media_type_matches: false,
                features: Vec::new(),
            };
        }
        list.push(q);
    }
    MediaList(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::css::token::parse_str;

    #[test]
    fn rules_and_declarations_parse() {
        let s =
            Stylesheet::parse(".a, .b > c { color: red; margin: 0 auto !important; --Gap: 4px }");
        assert_eq!(s.rules.len(), 1);
        let r = &s.rules[0];
        assert_eq!(r.selectors.len(), 2);
        assert_eq!(r.declarations.len(), 3);
        assert_eq!(r.declarations[1].name, "margin");
        assert!(r.declarations[1].important);
        assert_eq!(r.declarations[1].value, parse_str("0 auto"));
        assert_eq!(r.declarations[2].name, "--Gap");
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
    }

    #[test]
    fn a_bad_selector_drops_only_its_rule() {
        let s = Stylesheet::parse("a:unknown { color: red } b { color: blue }");
        assert_eq!(s.rules.len(), 1);
        assert_eq!(s.warnings.len(), 1);
        assert!(s.warnings[0].contains("unsupported pseudo-class"));
    }

    #[test]
    fn a_bad_declaration_keeps_the_rest_of_the_block() {
        let s = Stylesheet::parse("a { color: red; : nope; margin: 0 }");
        assert_eq!(s.rules[0].declarations.len(), 2);
        assert_eq!(s.warnings.len(), 1);
    }

    #[test]
    fn media_blocks_nest_and_evaluate() {
        let s = Stylesheet::parse(
            "@media (prefers-color-scheme: dark) { a { color: white } @media (max-width: 600px) { b { color: gray } } } c { color: red }",
        );
        assert_eq!(s.rules.len(), 3);
        assert_eq!(s.rules[2].conditions.len(), 0);
        let dark_wide = MediaEnv {
            dark: true,
            ..MediaEnv::default()
        };
        let dark_narrow = MediaEnv {
            width: 500.0,
            ..dark_wide
        };
        let all = |r: &StyleRule, env: &MediaEnv| r.conditions.iter().all(|c| c.matches(env));
        assert!(all(&s.rules[0], &dark_wide));
        assert!(!all(&s.rules[0], &MediaEnv::default()));
        assert!(!all(&s.rules[1], &dark_wide));
        assert!(all(&s.rules[1], &dark_narrow));
    }

    #[test]
    fn media_features_cover_what_sesame_uses() {
        let q = |css: &str| parse_media_list(&parse_str(css), &mut Vec::new());
        let env = MediaEnv {
            width: 1200.0,
            height: 650.0,
            ..MediaEnv::default()
        };
        assert!(q("(min-width: 1101px) and (max-height: 720px)").matches(&env));
        assert!(!q("(min-width: 1101px) and (max-height: 600px)").matches(&env));
        assert!(q("(max-width: 760px), (min-width: 1100px)").matches(&env));
        assert!(q("not (max-width: 760px)").matches(&env));
        assert!(q("screen and (width > 1199px)").matches(&env));
        assert!(!q("(width < 1200px)").matches(&env));
        assert!(!q("print").matches(&env));
        assert!(q("(prefers-reduced-motion: reduce)").matches(&MediaEnv {
            reduced_motion: true,
            ..env
        }));
    }

    #[test]
    fn unknown_and_malformed_media_never_match() {
        let mut w = Vec::new();
        let env = MediaEnv::default();
        assert!(!parse_media_list(&parse_str("(hover: hover)"), &mut w).matches(&env));
        assert!(
            !parse_media_list(&parse_str("(min-width: 10px) (max-width: 20px)"), &mut w)
                .matches(&env)
        );
        assert!(!parse_media_list(&parse_str("(min-width: 10px) and"), &mut w).matches(&env));
        assert_eq!(w.len(), 3);
    }

    #[test]
    fn keyframes_and_font_faces_are_collected() {
        let s = Stylesheet::parse(
            "@keyframes spin { from { transform: rotate(0deg) } 50%, to { opacity: 1 } } @font-face { font-family: X; src: url(\"x.woff2\") }",
        );
        assert_eq!(s.keyframes.len(), 1);
        assert_eq!(s.keyframes[0].frames[1].offsets, vec![0.5, 1.0]);
        assert_eq!(s.font_faces.len(), 1);
        assert!(s.rules.is_empty());
    }

    #[test]
    fn font_faces_keep_the_family_and_every_url_source_in_order() {
        let s = Stylesheet::parse(
            "@font-face { font-family: \"Display Variable\"; src: local(Display), url(\"./a.woff2\") format(\"woff2-variations\"), url(b.ttf) format(truetype), url('c.otf') }",
        );
        assert!(s.warnings.is_empty(), "{:?}", s.warnings);
        let face = &s.font_faces[0];
        assert_eq!(face.family, "Display Variable");
        let got: Vec<(&str, Option<&str>, bool)> = face
            .sources
            .iter()
            .map(|f| (f.url.as_str(), f.format.as_deref(), f.decodable()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("./a.woff2", Some("woff2-variations"), true),
                ("b.ttf", Some("truetype"), true),
                ("c.otf", None, true),
            ]
        );
        let idents = Stylesheet::parse("@font-face { font-family: Plain  Sans; src: url(p.ttf) }");
        assert_eq!(idents.font_faces[0].family, "Plain Sans");
    }

    #[test]
    fn font_faces_without_a_family_or_a_url_are_dropped_with_a_warning() {
        let s = Stylesheet::parse(
            "@font-face { src: url(a.ttf) } @font-face { font-family: \"\"; src: url(a.ttf) } @font-face { font-family: serif 3; src: url(a.ttf) } @font-face { font-family: X; src: local(X) } @font-face { font-family: Y; src: url(y.ttf) format(1) junk }",
        );
        assert!(s.font_faces.is_empty(), "{:?}", s.font_faces);
        assert_eq!(s.warnings.len(), 5, "{:?}", s.warnings);
    }

    #[test]
    fn unsupported_at_rules_are_reported() {
        let s = Stylesheet::parse(
            "@scope (.card) { a { color: red } } @import \"x.css\"; b { color: blue }",
        );
        assert_eq!(s.rules.len(), 1);
        assert_eq!(s.warnings.len(), 2, "{:?}", s.warnings);
    }

    #[test]
    fn inline_declarations_parse() {
        let mut w = Vec::new();
        let d = parse_declarations("width: 10px; --x: ; height: calc(1px + 2px)", &mut w);
        assert_eq!(d.len(), 3);
        assert!(d[1].value.is_empty());
        assert!(w.is_empty());
    }
}
