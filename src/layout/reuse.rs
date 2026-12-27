use super::ids::{NodeMap, NodeSet};
use super::tree::{Calcs, Node, Tree};
use super::{Flow, FlowSpec, IconLeaf, inline::InlineOutput, tree};
use crate::dom::NodeId;
use crate::style::cascade::{PseudoBox, StyleResult};
use crate::style::computed::ComputedStyle;
use std::collections::HashMap;
use std::rc::Rc;
use taffy::Size;

#[derive(Default)]
pub(super) struct Inputs {
    pub map: NodeMap<taffy::NodeId>,
    pub dom_of: Vec<NodeId>,
    pub anon: Vec<bool>,
    pub texts: NodeMap<String>,
    pub fields: NodeSet,
    pub icons: NodeMap<IconLeaf>,
    pub intrinsic: NodeMap<Size<f32>>,
    pub flows: Vec<FlowSpec>,
}

pub(crate) struct Kept {
    nodes: Vec<Node>,
    _handles: Calcs,
    done: HashMap<usize, InlineOutput>,
    inputs: Inputs,
    styles: Vec<Option<Rc<ComputedStyle>>>,
    pseudos: HashMap<(NodeId, bool), NodeId>,
    first_pseudo: NodeId,
    generation: u64,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("nodes", &self.nodes.len())
            .finish_non_exhaustive()
    }
}

impl Kept {
    pub(super) fn new(
        (nodes, calcs, done): (Vec<Node>, Calcs, HashMap<usize, InlineOutput>),
        inputs: Inputs,
        styles: &StyleResult,
        generation: u64,
    ) -> Self {
        Self {
            nodes,
            _handles: calcs,
            done,
            inputs,
            styles: styles
                .styles
                .iter()
                .map(|s| s.as_ref().map(|s| s.style.clone()))
                .collect(),
            pseudos: styles
                .pseudos
                .iter()
                .enumerate()
                .map(|(i, p)| ((p.owner, p.after), styles.first_pseudo + i))
                .collect(),
            first_pseudo: styles.first_pseudo,
            generation,
        }
    }

    fn partner(&self, styles: &StyleResult, node: NodeId) -> Option<usize> {
        let then = match styles.pseudo(node) {
            Some(PseudoBox { owner, after }) => *self.pseudos.get(&(owner, after))?,
            None if node < self.first_pseudo => node,
            None => return None,
        };
        self.inputs.map.get(&then).map(|&id| usize::from(id))
    }

    fn same_style(&self, styles: &StyleResult, now: NodeId, then: NodeId) -> bool {
        let now = styles.styles.get(now).and_then(|s| s.as_ref());
        let then = self.styles.get(then).and_then(|s| s.as_ref());
        match (now, then) {
            (Some(now), Some(then)) => Rc::ptr_eq(&now.style, then) || now.style.same_layout(then),
            (None, None) => true,
            _ => false,
        }
    }

    fn same_flow(
        &self,
        styles: &StyleResult,
        inputs: &Inputs,
        now: &FlowSpec,
        then: &FlowSpec,
    ) -> bool {
        now.items.len() == then.items.len()
            && now
                .items
                .iter()
                .zip(&then.items)
                .all(|(now, then)| match (*now, *then) {
                    (Flow::Open(now), Flow::Open(then)) => self.same_style(styles, now, then),
                    (Flow::Close(_), Flow::Close(_)) | (Flow::Atom(_), Flow::Atom(_)) => true,
                    (Flow::Space(_, now), Flow::Space(_, then)) => now == then,
                    (Flow::Text(now), Flow::Text(then)) => {
                        inputs.texts.get(&now) == self.inputs.texts.get(&then)
                            && self.same_style(styles, now, then)
                    }
                    _ => false,
                })
    }

    fn same_leaf(&self, inputs: &Inputs, now: NodeId, then: NodeId) -> bool {
        let ratio = |leaf: &IconLeaf| leaf.graphic.as_ref().map(|g| g.view_box().ratio());
        inputs.texts.get(&now) == self.inputs.texts.get(&then)
            && inputs.fields.contains(&now) == self.inputs.fields.contains(&then)
            && inputs.intrinsic.get(&now) == self.inputs.intrinsic.get(&then)
            && inputs.icons.get(&now).map(ratio) == self.inputs.icons.get(&then).map(ratio)
    }

    fn same_node(
        &self,
        styles: &StyleResult,
        inputs: &Inputs,
        now: (&Node, NodeId),
        then: (&Node, NodeId),
    ) -> bool {
        let flows = match (&now.0.flow, &then.0.flow) {
            (Some((now, _)), Some((then, _))) => {
                match (inputs.flows.get(*now), self.inputs.flows.get(*then)) {
                    (Some(now), Some(then)) => self.same_flow(styles, inputs, now, then),
                    _ => false,
                }
            }
            (None, None) => true,
            _ => false,
        };
        flows
            && now.0.same_inputs(then.0)
            && self.same_style(styles, now.1, then.1)
            && match (now.0.leaf, then.0.leaf) {
                (Some(now), Some(then)) => self.same_leaf(inputs, now, then),
                (None, None) => true,
                _ => false,
            }
    }

    pub(super) fn hand_over<M: tree::Measure>(
        mut self,
        tree: &mut Tree<M>,
        inputs: &Inputs,
        styles: &StyleResult,
        generation: u64,
    ) {
        if generation != self.generation {
            return;
        }
        let mut anonymous: NodeMap<Vec<usize>> = NodeMap::default();
        for (j, &node) in self.inputs.dom_of.iter().enumerate() {
            if self.inputs.anon[j] {
                anonymous.entry(node).or_default().push(j);
            }
        }
        let mut seen: NodeMap<usize> = NodeMap::default();
        let mut old_of: Vec<Option<usize>> = Vec::with_capacity(tree.nodes.len());
        let mut new_of: Vec<Option<usize>> = vec![None; self.nodes.len()];
        for (i, node) in tree.nodes.iter().enumerate() {
            let dom = inputs.dom_of[i];
            let partner = if inputs.anon[i] {
                let nth = seen.entry(dom).or_default();
                *nth += 1;
                anonymous
                    .get(&dom)
                    .and_then(|all| all.get(*nth - 1).copied())
            } else {
                self.partner(styles, dom)
            };
            let same = partner.filter(|&j| {
                let then = &self.nodes[j];
                node.children.len() == then.children.len()
                    && node
                        .children
                        .iter()
                        .zip(&then.children)
                        .all(|(&now, &then)| old_of[usize::from(now)] == Some(usize::from(then)))
                    && self.same_node(styles, inputs, (node, dom), (then, self.inputs.dom_of[j]))
            });
            if let Some(j) = same {
                new_of[j] = Some(i);
            }
            old_of.push(same);
        }
        let renumber = |then: taffy::NodeId| {
            new_of
                .get(usize::from(then))
                .copied()
                .flatten()
                .map(taffy::NodeId::from)
        };
        for (i, j) in old_of.iter().enumerate() {
            let Some(j) = *j else { continue };
            tree.nodes[i].take_results(&mut self.nodes[j], renumber);
            if let Some(out) = self.done.remove(&j) {
                tree.done.insert(i, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{FixedAdvance, LayoutResult, TextMeasure, layout, layout_again};
    use crate::css::sheet::{MediaEnv, Stylesheet};
    use crate::dom::{Document, Element, NodeId};
    use crate::style::cascade::{StyleResult, Stylist};
    use crate::style::computed::ComputedStyle;
    use std::collections::HashMap;
    use taffy::Size;

    const CSS: &str = "
        .page { position: relative; display: flex; flex-direction: column; height: 100% }
        .bar { display: flex; gap: 8px; align-items: baseline; padding: 6px }
        .bar .grow { flex: 1; min-width: 0 }
        .list { flex: 1; min-height: 0; overflow: auto; display: flex; flex-direction: column; gap: 4px }
        .row { display: flex; align-items: center; gap: 10px; padding: 4px 8px; flex-shrink: 0 }
        .row.tall { padding: 18px 8px }
        .row.lead::before { content: 'new row'; margin-right: 4px }
        .row .name { flex: 1; min-width: 0 }
        .row .name b { padding: 0 3px; border-left: 2px solid }
        .row .badge { position: absolute; right: 4px; top: 2px; width: 12px; height: 12px }
        .row.held { position: relative }
        .row.moved { transform: translateY(4px) }
        .half { height: 50%; width: 30px }
        .cards { display: grid; grid-template-columns: repeat(3, 1fr); gap: 7px; height: 30% }
        .cards > div { padding: calc(1% + 2px); display: flex; flex-direction: column }
        .cards .fill { height: 40% }
        .side { container-type: inline-size; width: 25%; height: 20px }
        .gone { display: none }
    ";

    impl LayoutResult {
        fn differences(&self, other: &LayoutResult) -> Vec<String> {
            let mut out = Vec::new();
            for n in 0..self.boxes.len().max(other.boxes.len()) {
                let (a, b) = (self.get(n), other.get(n));
                if a != b {
                    out.push(format!(
                        "box {n}: {:?} against {:?}, children {}",
                        a.map(|b| (
                            b.border_box,
                            b.border,
                            b.padding,
                            b.text.as_ref().map(String::len)
                        )),
                        b.map(|b| (
                            b.border_box,
                            b.border,
                            b.padding,
                            b.text.as_ref().map(String::len)
                        )),
                        a.map(|a| &a.children) == b.map(|b| &b.children),
                    ));
                }
            }
            for (name, same) in [
                ("containing", self.containing == other.containing),
                ("order", self.order == other.order),
                ("transformed", self.transformed == other.transformed),
                ("world", self.world == other.world),
                ("contained", self.contained == other.contained),
                ("flow runs", self.flow_runs == other.flow_runs),
                ("fragments", self.fragments == other.fragments),
                ("exact widths", self.exact_widths == other.exact_widths),
                ("exact offsets", self.exact_dy == other.exact_dy),
                ("warnings", self.warnings == other.warnings),
            ] {
                if !same {
                    out.push(name.to_string());
                }
            }
            out.truncate(12);
            out
        }
    }

    struct Counting {
        calls: usize,
        generation: u64,
    }

    impl TextMeasure for Counting {
        fn measure(
            &mut self,
            text: &str,
            style: &ComputedStyle,
            max_width: Option<f32>,
        ) -> (f32, f32) {
            self.calls += 1;
            let (w, h) = FixedAdvance.measure(text, style, max_width);
            (w * (1.0 + self.generation as f32), h)
        }

        fn generation(&self) -> u64 {
            self.generation
        }
    }

    struct Scene {
        doc: Document,
        stylist: Stylist,
        measure: Counting,
        viewport: (f32, f32),
        list: NodeId,
        cards: NodeId,
        rows: Vec<NodeId>,
        made: usize,
        fresh_calls: usize,
        last: Option<(StyleResult, LayoutResult)>,
    }

    impl Scene {
        fn new(rows: usize) -> Self {
            let mut stylist = Stylist::new(MediaEnv::default());
            let sheet = Stylesheet::parse(CSS);
            assert!(sheet.warnings.is_empty(), "{:?}", sheet.warnings);
            stylist.add_stylesheet(sheet);
            let mut doc = Document::new();
            let page = doc.append(doc.root(), Element::new("div").class("page"));
            let bar = doc.append(page, Element::new("div").class("bar"));
            let title = doc.append(bar, Element::new("div").class("grow"));
            doc.append_text(title, "Every item in the list");
            doc.append(bar, Element::new("div").class("half"));
            doc.append(bar, Element::new("div").class("side"));
            let cards = doc.append(page, Element::new("div").class("cards"));
            for text in ["one", "two words", "three short words"] {
                let card = doc.append(cards, Element::new("div"));
                doc.append_text(card, text);
                doc.append(card, Element::new("div").class("fill"));
            }
            let list = doc.append(page, Element::new("div").class("list"));
            let mut scene = Self {
                doc,
                stylist,
                measure: Counting {
                    calls: 0,
                    generation: 0,
                },
                viewport: (640.0, 480.0),
                list,
                cards,
                rows: Vec::new(),
                made: 0,
                fresh_calls: 0,
                last: None,
            };
            for _ in 0..rows {
                scene.add_row(usize::MAX);
            }
            scene
        }

        fn add_row(&mut self, at: usize) {
            let at = at.min(self.rows.len());
            let before = self.rows.get(at).copied();
            let row = self
                .doc
                .insert_before(self.list, Element::new("div").class("row"), before)
                .unwrap();
            self.made += 1;
            self.doc.append(row, Element::new("div").class("half"));
            let name = self.doc.append(row, Element::new("div").class("name"));
            self.doc
                .append_text(name, &format!("Entry number {} with", self.made));
            let strong = self.doc.append(name, Element::new("b"));
            self.doc.append_text(strong, "a mark");
            self.doc.append_text(name, " and an ending");
            self.doc.append(row, Element::new("i").class("badge"));
            self.rows.insert(at, row);
        }

        fn remove_row(&mut self, at: usize) {
            let row = self.rows.remove(at);
            self.doc.remove(row).unwrap();
        }

        fn check(&mut self, what: &str) -> usize {
            let (styles, previous) = match self.last.take() {
                Some((styles, layout)) => (self.stylist.restyle(&self.doc, &styles), Some(layout)),
                None => (self.stylist.compute(&self.doc), None),
            };
            self.measure.calls = 0;
            let fresh = layout(&self.doc, &styles, self.viewport, &mut self.measure).unwrap();
            self.fresh_calls = std::mem::take(&mut self.measure.calls);
            let again = layout_again(
                &self.doc,
                &styles,
                self.viewport,
                &mut self.measure,
                &HashMap::new(),
                previous,
            )
            .unwrap();
            let differences = again.differences(&fresh);
            assert!(differences.is_empty(), "{what}: {differences:#?}");
            self.last = Some((styles, again));
            self.measure.calls
        }
    }

    #[test]
    fn a_changed_page_is_laid_out_like_a_new_one() {
        let mut scene = Scene::new(8);
        scene.check("first");
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        const CLASSES: [&str; 7] = [
            "",
            "tall",
            "lead",
            "held",
            "moved",
            "gone",
            "tall lead held",
        ];
        for step in 0..400 {
            let mut what = format!("step {step}:");
            for _ in 0..=next(3) {
                let rows = scene.rows.len();
                match next(8) {
                    0 | 1 => {
                        scene.add_row(next(rows + 1));
                        what += " add";
                    }
                    2 | 3 if rows > 2 => {
                        scene.remove_row(next(rows));
                        what += " remove";
                    }
                    4 if rows > 0 => {
                        let row = scene.rows[next(rows)];
                        let classes = format!("row {}", CLASSES[next(CLASSES.len())]);
                        let classes: Vec<String> =
                            classes.split_whitespace().map(str::to_string).collect();
                        what += &format!(" classes {classes:?}");
                        scene.doc.set_classes(row, &classes);
                    }
                    5 if rows > 0 => {
                        let row = scene.rows[next(rows)];
                        let name = scene.doc.children(row)[1];
                        let text = scene.doc.children(name)[0];
                        let words = "word ".repeat(next(30));
                        scene.doc.set_text(text, &words);
                        what += " text";
                    }
                    6 => {
                        scene.viewport = (300.0 + next(500) as f32, 200.0 + next(500) as f32);
                        what += &format!(" size {:?}", scene.viewport);
                    }
                    7 if rows > 1 => {
                        let row = scene.rows.remove(next(rows));
                        let at = next(rows);
                        let before = scene.rows.get(at).copied();
                        scene.doc.move_before(row, scene.list, before).unwrap();
                        scene.rows.insert(at.min(rows - 1), row);
                        what += " move";
                    }
                    _ => {}
                }
            }
            scene.check(&what);
        }
    }

    #[test]
    fn one_new_row_does_not_measure_the_others_again() {
        let mut scene = Scene::new(40);
        let whole = scene.check("first");
        assert_eq!(scene.check("unchanged"), 0);
        scene.remove_row(0);
        scene.add_row(usize::MAX);
        let one = scene.check("scrolled");
        assert!(one > 0);
        assert!(one * 20 < whole, "{one} of {whole} measurements");
    }

    #[test]
    fn other_fonts_measure_everything_again() {
        let mut scene = Scene::new(6);
        scene.check("first");
        scene.measure.generation = 1;
        let calls = scene.check("new font");
        assert_eq!(calls, scene.fresh_calls);
    }

    #[test]
    fn a_new_window_height_reaches_unchanged_percentage_heights() {
        let mut scene = Scene::new(3);
        scene.check("first");
        for height in [300.0, 520.0, 300.0, 610.0] {
            scene.viewport.1 = height;
            scene.check(&format!("height {height}"));
            let (_, layout) = scene.last.as_ref().unwrap();
            let card = scene.doc.children(scene.cards)[0];
            let cards = layout.get(scene.cards).unwrap().border_box.height;
            assert!((cards - height * 0.3).abs() < 1.0);
            assert!(layout.get(card).unwrap().border_box.height > 0.0);
        }
    }

    #[test]
    fn a_number_changes_sides_when_the_words_before_it_are_set_apart() {
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(
            "div { font-family: 'Wrap Fixture' } .apart { unicode-bidi: isolate }",
        ));
        let mut doc = Document::new();
        let line = doc.append(doc.root(), Element::new("div"));
        let part = doc.append(line, Element::new("span"));
        let inner = doc.append(part, Element::new("i"));
        doc.append_text(inner, "\u{5d0}\u{5d1}");
        doc.append_text(line, "12");
        let mut text = crate::text::SystemText::new();
        text.register_font(include_bytes!("../../tests/fonts/wrap.ttf").to_vec());
        let viewport = (400.0, 300.0);
        let styles = stylist.compute(&doc);
        let before = layout(&doc, &styles, viewport, &mut text).unwrap();
        doc.set_classes(part, &["apart".to_string()]);
        let styles = stylist.restyle(&doc, &styles);
        let fresh = layout(&doc, &styles, viewport, &mut text).unwrap();
        assert!(!before.differences(&fresh).is_empty());
        let again = layout_again(
            &doc,
            &styles,
            viewport,
            &mut text,
            &HashMap::new(),
            Some(before),
        )
        .unwrap();
        assert_eq!(again.differences(&fresh), Vec::<String>::new());
    }

    #[test]
    fn a_skipped_box_takes_its_new_size() {
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(".part { width: max-content }"));
        let mut doc = Document::new();
        let part = doc.append(doc.root(), Element::new("div").class("part"));
        let after = doc.append(doc.root(), Element::new("div"));
        let styles = stylist.compute(&doc);
        let mut last = None;
        for height in [40.0, 90.0] {
            let size = Size {
                width: 60.0,
                height,
            };
            let skipped = HashMap::from([(part, size)]);
            let layout = layout_again(
                &doc,
                &styles,
                (400.0, 300.0),
                &mut FixedAdvance,
                &skipped,
                last,
            )
            .unwrap();
            assert_eq!(layout.get(after).unwrap().border_box.y, height);
            last = Some(layout);
        }
    }

    #[test]
    fn words_stay_on_one_line_when_their_box_is_measured_after_its_layout() {
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(
            ".outer { display: inline-flex; padding: 0 5% }
             .column { display: inline-flex; flex-direction: column }
             .part { display: inline-flex; height: 42% }",
        ));
        let mut doc = Document::new();
        let outer = doc.append(doc.root(), Element::new("div").class("outer"));
        let column = doc.append(outer, Element::new("div").class("column"));
        let block = doc.append(column, Element::new("div"));
        let part = doc.append(block, Element::new("div").class("part"));
        let words = doc.append(part, Element::new("div"));
        doc.append_text(words, "two words");
        let styles = stylist.compute(&doc);
        let layout = layout(&doc, &styles, (400.0, 300.0), &mut FixedAdvance).unwrap();
        let of = |node| layout.get(node).unwrap().border_box;
        assert_eq!(of(words).width, of(part).width);
        assert_eq!(of(words).height, of(part).height);
    }

    #[test]
    fn a_width_that_comes_from_a_percentage_height_follows_the_window() {
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(
            ".page { height: 100% }
             .card { width: max-content; height: 50% }
             .square { height: 100%; aspect-ratio: 1 }",
        ));
        let mut doc = Document::new();
        let page = doc.append(doc.root(), Element::new("div").class("page"));
        let card = doc.append(page, Element::new("div").class("card"));
        doc.append(card, Element::new("div").class("square"));
        let styles = stylist.compute(&doc);
        let mut last = layout(&doc, &styles, (500.0, 400.0), &mut FixedAdvance).unwrap();
        for height in [600.0, 300.0] {
            let viewport = (500.0, height);
            let skipped = HashMap::new();
            let again = layout_again(
                &doc,
                &styles,
                viewport,
                &mut FixedAdvance,
                &skipped,
                Some(last),
            )
            .unwrap();
            let fresh = layout(&doc, &styles, viewport, &mut FixedAdvance).unwrap();
            assert_eq!(fresh.get(card).unwrap().border_box.width, height / 2.0);
            assert_eq!(again.differences(&fresh), Vec::<String>::new());
            last = again;
        }
    }

    #[test]
    fn a_box_measured_anew_lays_out_its_content_again() {
        let mut stylist = Stylist::new(MediaEnv::default());
        stylist.add_stylesheet(Stylesheet::parse(
            ".menu { position: absolute; display: inline-block }
             .part { display: inline-block; width: calc(70% - 7px) }",
        ));
        let mut doc = Document::new();
        let menu = doc.append(doc.root(), Element::new("div").class("menu"));
        let button = doc.append(menu, Element::new("button").class("menu"));
        doc.append_text(button, "word");
        let part = doc.append(button, Element::new("div").class("part"));
        let inner = doc.append(part, Element::new("div"));
        let viewport = (500.0, 400.0);
        let styles = stylist.compute(&doc);
        let before = layout(&doc, &styles, viewport, &mut FixedAdvance).unwrap();
        doc.append_text(menu, "word");
        let styles = stylist.restyle(&doc, &styles);
        let skipped = HashMap::new();
        let again = layout_again(
            &doc,
            &styles,
            viewport,
            &mut FixedAdvance,
            &skipped,
            Some(before),
        )
        .unwrap();
        let fresh = layout(&doc, &styles, viewport, &mut FixedAdvance).unwrap();
        assert!(fresh.get(inner).unwrap().border_box.width > 0.0);
        assert_eq!(again.differences(&fresh), Vec::<String>::new());
    }

    #[test]
    fn a_kept_layout_does_not_print_its_texts() {
        let mut scene = Scene::new(1);
        scene.check("first");
        let (_, layout) = scene.last.take().unwrap();
        let printed = format!("{:?}", layout.kept.unwrap());
        assert!(!printed.contains("Entry"), "{printed}");
    }
}
