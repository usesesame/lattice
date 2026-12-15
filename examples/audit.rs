use latticeui::css::sheet::{Declaration, Stylesheet};
use latticeui::css::token::diagnostic_value;
use latticeui::style::computed::{
    ComputedStyle, UNRENDERED, logical_alias, longhands_of, supports_declaration, transfer_longhand,
};
use latticeui::style::value::has_var;
use std::collections::BTreeMap;
use std::path::PathBuf;

type Counts = BTreeMap<String, usize>;
fn count(map: &mut Counts, key: &str) {
    *map.entry(key.to_owned()).or_default() += 1;
}

#[derive(Default)]
struct Audit {
    rules: usize,
    declarations: usize,
    keyframes: usize,
    custom: usize,
    warnings: Counts,
    unknown: Counts,
    invalid: Counts,
    pending: Counts,
    unrendered: Counts,
    native: Counts,
    accepted: Counts,
}

impl Audit {
    fn check(&mut self, d: &Declaration) {
        if d.name.starts_with("--") {
            self.custom += 1;
            return;
        }
        let name = logical_alias(&d.name).unwrap_or(&d.name);
        let deferred = has_var(&d.value);
        if deferred {
            count(&mut self.pending, name);
        }
        if UNRENDERED.contains(&name) {
            count(
                &mut self.unrendered,
                &format!("{name}: {}", diagnostic_value(&d.value)),
            );
        } else if longhands_of(name).is_empty()
            && !transfer_longhand(
                name,
                &mut ComputedStyle::default(),
                &ComputedStyle::default(),
            )
        {
            count(&mut self.unknown, name);
        } else if !supports_declaration(name, &d.value) {
            count(
                &mut self.invalid,
                &format!("{name}: {}", diagnostic_value(&d.value)),
            );
        } else if !deferred && latticeui::style::computed::native_default(name).is_some() {
            count(
                &mut self.native,
                &format!("{name}: {}", diagnostic_value(&d.value)),
            );
        } else if !deferred {
            count(&mut self.accepted, name);
        }
    }

    fn add(&mut self, css: &str) -> Result<(), String> {
        let s = Stylesheet::parse(css);
        let before = self.declarations + self.keyframes - self.custom;
        self.rules += s.rules.len();
        for w in &s.warnings {
            count(&mut self.warnings, w);
        }
        for d in s.rules.iter().flat_map(|r| &r.declarations) {
            self.declarations += 1;
            self.check(d);
        }
        for d in s
            .keyframes
            .iter()
            .flat_map(|k| &k.frames)
            .flat_map(|f| &f.declarations)
        {
            self.keyframes += 1;
            self.check(d);
        }
        if self.declarations + self.keyframes - self.custom == before {
            return Err(format!(
                "no checkable declarations. {}",
                s.warnings.join(", ")
            ));
        }
        Ok(())
    }

    fn read(paths: impl IntoIterator<Item = PathBuf>) -> Result<Self, String> {
        let mut audit = Self::default();
        for path in paths {
            let css =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            audit
                .add(&css)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        if audit.declarations + audit.keyframes == 0 {
            return Err("supply at least one stylesheet path".into());
        }
        Ok(audit)
    }
}

fn main() -> Result<(), String> {
    let a = Audit::read(std::env::args_os().skip(1).map(PathBuf::from))?;
    println!(
        "rules {}, declarations {}, additional keyframe declarations {}, custom properties {}",
        a.rules, a.declarations, a.keyframes, a.custom
    );
    println!(
        "Counts overlap. Variable uses need runtime checks. No selector match or rendered behavior was tested. See CSS.md for separate rendering tests."
    );
    for (label, map) in [
        ("sheet warnings", &a.warnings),
        ("unknown properties", &a.unknown),
        ("invalid or unsupported values", &a.invalid),
        ("parsed but unrendered", &a.unrendered),
        ("native default only", &a.native),
        ("var() uses", &a.pending),
        ("accepted literals, rendering unknown", &a.accepted),
    ] {
        println!("\n{label} {}", map.values().sum::<usize>());
        for (item, n) in map {
            println!("  {n:>3}  {item}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_categories_overlap_without_claiming_rendering() {
        let mut a = Audit::default();
        a.add("x::unavailable{color:red} x{--n:10px;will-change:var(--fx);frobnicate:var(--n);font-size:nonsense;display:var(invalid);color:var(--color)} @media (min-width:9999px){x{width:3px}} @keyframes k{from{opacity:0}}").unwrap();
        assert_eq!(a.warnings.len(), 1);
        assert_eq!(a.custom, 1);
        assert_eq!(a.keyframes, 1);
        assert_eq!(a.unknown["frobnicate"], 1);
        assert_eq!(a.unrendered["will-change: var(--fx)"], 1);
        assert_eq!(a.pending.len(), 4);
        assert_eq!(a.invalid.len(), 2);
        assert_eq!(a.accepted.len(), 2);
        assert_eq!(a.accepted["width"], 1);
    }

    #[test]
    fn native_only_values_remain_separate_from_general_support() {
        let mut a = Audit::default();
        a.add("li{list-style:none;list-style:square;scroll-behavior:var(--mode)}")
            .unwrap();
        assert_eq!(a.native["list-style: none"], 1);
        assert_eq!(a.invalid.len(), 1);
        assert_eq!(a.pending.len(), 1);
        assert!(a.accepted.is_empty());
    }

    #[test]
    fn image_diagnostics_omit_resource_data() {
        let mut a = Audit::default();
        a.add("div{background:url(example.svg);background-image:bad(url(example.svg))}")
            .unwrap();
        assert_eq!(a.invalid.len(), 2);
        assert!(a.invalid.keys().all(|k| !k.contains("example")));
        a.add("div{background:blue url(bad name.svg);color:red;background-image:url('image.svg') & span {color:blue}}").unwrap();
        assert_eq!(a.invalid.values().sum::<usize>(), 3);
        assert!(a.invalid.keys().all(|k| !k.contains(".svg")));
        assert!(!a.warnings.is_empty());
        assert!(a.warnings.keys().all(|k| !k.contains(".svg")));
    }

    #[test]
    fn selector_errors_do_not_repeat_resource_values() {
        let mut a = Audit::default();
        a.add("url('image.svg'){} :nth-child(url('image.svg')){} div{color:blue}")
            .unwrap();
        assert_eq!(a.warnings.values().sum::<usize>(), 2);
        assert!(
            a.warnings
                .keys()
                .all(|w| w.contains("resource omitted") && !w.contains("image.svg"))
        );
        assert_eq!(a.accepted["color"], 1);
    }

    #[test]
    fn incomplete_checks_fail() {
        assert!(Audit::read([]).is_err());
        for css in ["", "/* empty */", "a{--n:1}", "a::unavailable{color:red}"] {
            assert!(Audit::default().add(css).is_err());
        }
        let path = PathBuf::from("tests/fonts/wrap.ttf");
        assert!(Audit::read([path]).is_err());
        let good = PathBuf::from("tests/fixtures/wrapping.css");
        let a = Audit::read([good.clone()]).unwrap();
        assert_eq!(a.accepted["overflow-wrap"], 2);
        assert!(Audit::read([good, PathBuf::from("missing-sheet.css")]).is_err());
    }
}
