use super::selector::{self, Selector};
use super::token::{Tok, split_commas, tokenize, trim, words};
use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
};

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

#[derive(Clone, Debug, PartialEq)]
pub struct StyleRule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<Declaration>,
    pub conditions: Vec<MediaList>,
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
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stylesheet {
    pub rules: Vec<StyleRule>,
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
        parse_rule_list(&mut parser, &[], &mut sheet, true);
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

struct TopLevel<'s> {
    sheet: &'s mut Stylesheet,
    conditions: Vec<MediaList>,
}

enum AtPrelude {
    Media(MediaList),
    Keyframes(String),
    FontFace,
    Unsupported(String),
}

impl<'i> QualifiedRuleParser<'i> for TopLevel<'_> {
    type Prelude = Result<Vec<Selector>, String>;
    type QualifiedRule = Item;
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<Self::Prelude, ParseError<()>> {
        let toks = tokenize(input);
        Ok(selector::parse_list(&toks)
            .map_err(|e| format!("{} in `{}`", e.0, super::token::serialize(&toks))))
    }

    fn parse_block(
        &mut self,
        prelude: Self::Prelude,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Item, ParseError<()>> {
        let declarations = declarations_in(input, &mut self.sheet.warnings);
        match prelude {
            Ok(selectors) => {
                self.sheet.rules.push(StyleRule {
                    selectors,
                    declarations,
                    conditions: self.conditions.clone(),
                });
                Ok(Item::Done)
            }
            Err(msg) => {
                self.sheet.warnings.push(format!("dropped rule: {msg}"));
                Ok(Item::Ignored)
            }
        }
    }
}

impl<'i> AtRuleParser<'i> for TopLevel<'_> {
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
            "keyframes" => match words(&toks).as_slice() {
                [Tok::Ident(n)] | [Tok::Str(n)] => AtPrelude::Keyframes(n.clone()),
                _ => AtPrelude::Unsupported("@keyframes without a name".into()),
            },
            "font-face" => AtPrelude::FontFace,
            other => AtPrelude::Unsupported(format!("@{other}")),
        })
    }

    fn rule_without_block(&mut self, prelude: AtPrelude, _start: &ParserState) -> Result<Item, ()> {
        if let AtPrelude::Unsupported(name) = prelude {
            self.sheet
                .warnings
                .push(format!("unsupported at-rule {name}"));
        }
        Ok(Item::Ignored)
    }

    fn parse_block(
        &mut self,
        prelude: AtPrelude,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Item, ParseError<()>> {
        match prelude {
            AtPrelude::Media(list) => {
                let mut conditions = self.conditions.clone();
                conditions.push(list);
                parse_rule_list(input, &conditions, self.sheet, false);
                Ok(Item::Done)
            }
            AtPrelude::Keyframes(name) => {
                let frames = parse_keyframes(input, &mut self.sheet.warnings);
                self.sheet.keyframes.push(Keyframes { name, frames });
                Ok(Item::Done)
            }
            AtPrelude::FontFace => {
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

impl<'i> DeclarationParser<'i> for TopLevel<'_> {
    type Declaration = Item;
    type Error = ();
}

impl<'i> RuleBodyItemParser<'i, Item, ()> for TopLevel<'_> {
    fn parse_declarations(&self) -> bool {
        false
    }
    fn parse_qualified(&self) -> bool {
        true
    }
}

fn parse_rule_list(
    input: &mut Parser<'_>,
    conditions: &[MediaList],
    sheet: &mut Stylesheet,
    top: bool,
) {
    let mut tl = TopLevel {
        sheet: &mut *sheet,
        conditions: conditions.to_vec(),
    };
    let errors: Vec<String> = if top {
        StyleSheetParser::new(input, &mut tl)
            .filter_map(|r| r.err().map(|(_, slice, _)| slice.to_string()))
            .collect()
    } else {
        RuleBodyParser::new(input, &mut tl)
            .filter_map(|r| r.err().map(|(_, slice, _)| slice.to_string()))
            .collect()
    };
    for slice in errors {
        sheet
            .warnings
            .push(format!("invalid rule `{}`", slice.trim()));
    }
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
        let name = if name.starts_with("--") {
            name.to_string()
        } else {
            name.to_ascii_lowercase()
        };
        let mut value = tokenize(input);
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
            self.warnings.push(format!("empty value for {name}"));
            return Ok(None);
        }
        Ok(Some(Declaration {
            name,
            value,
            important,
        }))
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
                ("./a.woff2", Some("woff2-variations"), false),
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
            "@container (max-width: 380px) { a { color: red } } @import \"x.css\"; b { color: blue }",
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
