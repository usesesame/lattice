use cssparser::{Parser, Token};
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Number(f64),
    Percent(f32),
    Dim(f32, String),
    Hash(String),
    Str(String),
    Url(String),
    Delim(char),
    Colon,
    Comma,
    Ws,
    Func(String, Vec<Tok>),
    Paren(Vec<Tok>),
    Square(Vec<Tok>),
}

pub fn tokenize(input: &mut Parser<'_>) -> Vec<Tok> {
    tokenize_inner(input, false).unwrap_or_default()
}

pub fn tokenize_declaration(input: &mut Parser<'_>) -> Option<Vec<Tok>> {
    tokenize_inner(input, true)
}

fn tokenize_inner(input: &mut Parser<'_>, reject_curly: bool) -> Option<Vec<Tok>> {
    let mut out = Vec::new();
    while let Ok(token) = input.next_including_whitespace() {
        let token = token.clone();
        let tok = match token {
            Token::Ident(v) => Tok::Ident(v.to_string()),
            Token::Number {
                value, int_value, ..
            } => Tok::Number(match int_value {
                Some(i) if (f64::from(value) - f64::from(i)).abs() <= 128.0 => f64::from(i),
                _ => f64::from(literal(value)),
            }),
            Token::Percentage { unit_value, .. } => Tok::Percent(literal(unit_value * 100.0)),
            Token::Dimension { value, unit, .. } => {
                Tok::Dim(literal(value), unit.to_ascii_lowercase())
            }
            Token::Hash(v) | Token::IDHash(v) => Tok::Hash(v.to_string()),
            Token::QuotedString(v) => Tok::Str(v.to_string()),
            Token::UnquotedUrl(v) => Tok::Url(v.to_string()),
            Token::BadUrl(_) => Tok::Func("url".into(), Vec::new()),
            Token::Delim(c) => Tok::Delim(c),
            Token::Colon => Tok::Colon,
            Token::Comma => Tok::Comma,
            Token::WhiteSpace(_) => Tok::Ws,
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                let inner = nested(input);
                if name == "url" {
                    match words(&inner).as_slice() {
                        [Tok::Str(s)] => Tok::Url(s.clone()),
                        _ => Tok::Func(name, inner),
                    }
                } else {
                    Tok::Func(name, inner)
                }
            }
            Token::ParenthesisBlock => Tok::Paren(nested(input)),
            Token::SquareBracketBlock => Tok::Square(nested(input)),
            Token::CurlyBracketBlock => {
                if reject_curly {
                    return None;
                }
                nested(input);
                continue;
            }
            Token::Semicolon => Tok::Delim(';'),
            Token::IncludeMatch
            | Token::DashMatch
            | Token::PrefixMatch
            | Token::SuffixMatch
            | Token::SubstringMatch => {
                out.push(Tok::Delim(match token {
                    Token::IncludeMatch => '~',
                    Token::DashMatch => '|',
                    Token::PrefixMatch => '^',
                    Token::SuffixMatch => '$',
                    _ => '*',
                }));
                Tok::Delim('=')
            }
            _ => continue,
        };
        out.push(tok);
    }
    Some(trim(out))
}

fn nested(input: &mut Parser<'_>) -> Vec<Tok> {
    input
        .parse_nested_block(|inner| Ok::<_, cssparser::ParseError<()>>(tokenize(inner)))
        .unwrap_or_default()
}

pub fn trim(mut toks: Vec<Tok>) -> Vec<Tok> {
    while matches!(toks.last(), Some(Tok::Ws)) {
        toks.pop();
    }
    let lead = toks.iter().take_while(|t| matches!(t, Tok::Ws)).count();
    toks.drain(..lead);
    let mut out: Vec<Tok> = Vec::with_capacity(toks.len());
    for t in toks {
        if matches!(t, Tok::Ws) && matches!(out.last(), Some(Tok::Ws)) {
            continue;
        }
        out.push(t);
    }
    out
}

pub fn parse_str(css: &str) -> Vec<Tok> {
    let mut parser = Parser::new(css);
    tokenize(&mut parser)
}

pub fn split_commas(toks: &[Tok]) -> Vec<Vec<Tok>> {
    let mut parts = vec![Vec::new()];
    for t in toks {
        if matches!(t, Tok::Comma) {
            parts.push(Vec::new());
        } else if let Some(last) = parts.last_mut() {
            last.push(t.clone());
        }
    }
    parts.into_iter().map(trim).collect()
}

pub fn comma_slices(toks: &[Tok]) -> Vec<&[Tok]> {
    toks.split(|t| matches!(t, Tok::Comma)).collect()
}

pub fn words(toks: &[Tok]) -> Vec<&Tok> {
    toks.iter().filter(|t| !matches!(t, Tok::Ws)).collect()
}

pub fn math_words(toks: &[Tok]) -> Option<Vec<&Tok>> {
    let spaced = toks.iter().enumerate().all(|(i, t)| {
        !matches!(t, Tok::Delim('+' | '-'))
            || (i > 0 && matches!(toks[i - 1], Tok::Ws) && matches!(toks.get(i + 1), Some(Tok::Ws)))
    });
    spaced.then(|| words(toks))
}

fn literal(v: f32) -> f32 {
    if v.is_infinite() {
        f32::MAX.copysign(v)
    } else {
        v
    }
}

pub fn diagnostic_value(toks: &[Tok]) -> String {
    fn contains_url(toks: &[Tok]) -> bool {
        toks.iter().any(|t| match t {
            Tok::Url(_) => true,
            Tok::Func(n, _) if n == "url" => true,
            Tok::Func(_, v) | Tok::Paren(v) | Tok::Square(v) => contains_url(v),
            _ => false,
        })
    }
    if contains_url(toks) {
        "<resource omitted>".into()
    } else {
        serialize(toks)
    }
}

pub fn serialize(toks: &[Tok]) -> String {
    let mut out = String::new();
    write_toks(&mut out, toks);
    out
}

fn write_toks(out: &mut String, toks: &[Tok]) {
    for t in toks {
        match t {
            Tok::Ident(v) => {
                let _ = cssparser::serialize_identifier(v, out);
            }
            Tok::Number(v) if v.fract() == 0.0 => {
                let _ = write!(out, "{}", v);
            }
            Tok::Number(v) => {
                let _ = write!(out, "{}", *v as f32);
            }
            Tok::Percent(v) => {
                let _ = write!(out, "{}%", v);
            }
            Tok::Dim(v, unit) => {
                let _ = write!(out, "{}{}", v, unit);
            }
            Tok::Hash(v) => {
                out.push('#');
                out.push_str(v);
            }
            Tok::Str(v) => {
                let _ = cssparser::serialize_string(v, out);
            }
            Tok::Url(v) => {
                out.push_str("url(");
                let _ = cssparser::serialize_string(v, out);
                out.push(')');
            }
            Tok::Delim(c) => out.push(*c),
            Tok::Colon => out.push(':'),
            Tok::Comma => out.push(','),
            Tok::Ws => out.push(' '),
            Tok::Func(name, inner) => {
                out.push_str(name);
                out.push('(');
                write_toks(out, inner);
                out.push(')');
            }
            Tok::Paren(inner) => {
                out.push('(');
                write_toks(out, inner);
                out.push(')');
            }
            Tok::Square(inner) => {
                out.push('[');
                write_toks(out, inner);
                out.push(']');
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_functions_keep_their_structure() {
        let toks = parse_str("repeat(auto-fill, minmax(12rem, 1fr))");
        assert_eq!(
            toks,
            vec![Tok::Func(
                "repeat".into(),
                vec![
                    Tok::Ident("auto-fill".into()),
                    Tok::Comma,
                    Tok::Ws,
                    Tok::Func(
                        "minmax".into(),
                        vec![
                            Tok::Dim(12.0, "rem".into()),
                            Tok::Comma,
                            Tok::Ws,
                            Tok::Dim(1.0, "fr".into())
                        ]
                    ),
                ]
            )]
        );
    }

    #[test]
    fn serialization_round_trips_through_the_tokenizer() {
        for css in [
            "repeat(auto-fill, minmax(192px, 1fr))",
            "\"a b\" \"c d\"",
            "[full-start] 1fr [full-end]",
            "calc(100% - 2px)",
            "url(\"x.svg\")",
        ] {
            let once = parse_str(css);
            assert_eq!(parse_str(&serialize(&once)), once, "{css}");
        }
    }

    #[test]
    fn whitespace_is_collapsed_and_trimmed() {
        assert_eq!(
            parse_str("  a   b  "),
            vec![Tok::Ident("a".into()), Tok::Ws, Tok::Ident("b".into())]
        );
    }

    #[test]
    fn percentages_are_kept_on_a_hundred_scale() {
        assert_eq!(parse_str("50%"), vec![Tok::Percent(50.0)]);
    }

    #[test]
    fn split_commas_trims_each_part() {
        let parts = split_commas(&parse_str("a , b c,d"));
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts[1],
            vec![Tok::Ident("b".into()), Tok::Ws, Tok::Ident("c".into())]
        );
    }
}
