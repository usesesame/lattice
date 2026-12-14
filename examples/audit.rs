use latticeui::css::sheet::Stylesheet;
use latticeui::style::computed::{
    ComputedStyle, expand, logical_alias, longhands_of, set_longhand, transfer_longhand,
};
use latticeui::style::value::{LenCtx, absolutize, has_var};
use std::collections::BTreeMap;

fn main() {
    let mut total_rules = 0;
    let mut total_decls = 0;
    let mut warnings: BTreeMap<String, usize> = BTreeMap::new();
    let mut unknown: BTreeMap<String, usize> = BTreeMap::new();
    let mut bad_values: BTreeMap<String, usize> = BTreeMap::new();
    let mut with_var = 0;
    for path in std::env::args().skip(1) {
        let css = match std::fs::read_to_string(&path) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let sheet = Stylesheet::parse(&css);
        total_rules += sheet.rules.len();
        for w in &sheet.warnings {
            let key: String = w.chars().take(90).collect();
            *warnings.entry(key).or_default() += 1;
        }
        for rule in &sheet.rules {
            for d in &rule.declarations {
                total_decls += 1;
                if d.name.starts_with("--") {
                    continue;
                }
                let name = logical_alias(&d.name).unwrap_or(&d.name).to_string();
                let known = name == "font-size"
                    || !longhands_of(&name).is_empty()
                    || transfer_longhand(
                        &name,
                        &mut ComputedStyle::default(),
                        &ComputedStyle::default(),
                    );
                if let [latticeui::css::token::Tok::Ident(k)] =
                    latticeui::css::token::trim(d.value.clone()).as_slice()
                    && matches!(
                        k.to_ascii_lowercase().as_str(),
                        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
                    )
                {
                    if !known {
                        *unknown.entry(name).or_default() += 1;
                    }
                    continue;
                }
                if has_var(&d.value) {
                    with_var += 1;
                    continue;
                }
                let v = absolutize(&d.value, &LenCtx::default());
                let pairs: Vec<(String, Vec<_>)> = if longhands_of(&name).is_empty() {
                    vec![(name.clone(), v)]
                } else {
                    match expand(&name, &v).flatten() {
                        Some(e) => e.into_iter().map(|(n, t)| (n.to_string(), t)).collect(),
                        None => {
                            *bad_values
                                .entry(format!("{name}: {}", latticeui::css::token::serialize(&v)))
                                .or_default() += 1;
                            continue;
                        }
                    }
                };
                for (long, toks) in pairs {
                    if long == "font-size" {
                        continue;
                    }
                    let mut s = ComputedStyle::default();
                    if !set_longhand(&long, &toks, &mut s, &LenCtx::default()) {
                        if transfer_longhand(
                            &long,
                            &mut ComputedStyle::default(),
                            &ComputedStyle::default(),
                        ) {
                            let key =
                                format!("{long}: {}", latticeui::css::token::serialize(&toks));
                            *bad_values.entry(key).or_default() += 1;
                        } else {
                            *unknown.entry(long).or_default() += 1;
                        }
                    }
                }
            }
        }
    }
    println!(
        "rules {total_rules}, declarations {total_decls}, checked after var() at run time {with_var}"
    );
    println!("\nsheet warnings:");
    for (w, n) in &warnings {
        println!("  {n:>3}  {w}");
    }
    println!("\nunknown properties:");
    for (w, n) in &unknown {
        println!("  {n:>3}  {w}");
    }
    println!("\nunsupported values:");
    for (w, n) in &bad_values {
        println!("  {n:>3}  {w}");
    }
}
