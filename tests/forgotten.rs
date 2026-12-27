use latticeui::css::sheet::{MediaEnv, Stylesheet};
use latticeui::layout::{FixedAdvance, TextMeasure};
use latticeui::paint::Item;
use latticeui::platform::App;
use latticeui::raster::Canvas;
use latticeui::style::cascade::Stylist;
use latticeui::style::computed::ComputedStyle;
use latticeui::style::value::Rgba;
use latticeui::text::SystemText;
use latticeui::ui::{Context, El, Program, Runtime, el};
use latticeui::view::Action;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ptr;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

struct Block {
    before: *mut Block,
    after: *mut Block,
    size: usize,
    ahead: usize,
}

struct Living;

static LOCKED: AtomicBool = AtomicBool::new(false);
static mut FIRST: *mut Block = ptr::null_mut();

fn with_blocks<R>(f: impl FnOnce(&mut *mut Block) -> R) -> R {
    while LOCKED.swap(true, Ordering::Acquire) {
        std::hint::spin_loop();
    }
    let out = f(unsafe { &mut *ptr::addr_of_mut!(FIRST) });
    LOCKED.store(false, Ordering::Release);
    out
}

fn room(layout: Layout) -> (Layout, usize) {
    let ahead = layout.align().max(size_of::<Block>().next_power_of_two());
    let whole = Layout::from_size_align(layout.size() + ahead, ahead).expect("small block");
    (whole, ahead)
}

unsafe impl GlobalAlloc for Living {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (whole, ahead) = room(layout);
        let start = unsafe { System.alloc_zeroed(whole) };
        if start.is_null() {
            return start;
        }
        with_blocks(|first| unsafe {
            let block = start.cast::<Block>();
            block.write(Block {
                before: ptr::null_mut(),
                after: *first,
                size: layout.size(),
                ahead,
            });
            if !first.is_null() {
                (**first).before = block;
            }
            *first = block;
            start.add(ahead)
        })
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        let (whole, ahead) = room(layout);
        let start = unsafe { at.sub(ahead) };
        with_blocks(|first| unsafe {
            let Block { before, after, .. } = start.cast::<Block>().read();
            if before.is_null() {
                *first = after;
            } else {
                (*before).after = after;
            }
            if !after.is_null() {
                (*after).before = before;
            }
        });
        unsafe { System.dealloc(start, whole) };
    }
}

#[global_allocator]
static GLOBAL: Living = Living;

fn living(holds: impl Fn(&[u8]) -> bool) -> usize {
    with_blocks(|first| {
        let mut found = 0;
        let mut at = *first;
        while !at.is_null() {
            let block = unsafe { &*at };
            let bytes =
                unsafe { std::slice::from_raw_parts(at.cast::<u8>().add(block.ahead), block.size) };
            found += usize::from(holds(bytes));
            at = block.after;
        }
        found
    })
}

static ALONE: Mutex<()> = Mutex::new(());

const VALUE: &str = "Meadow7Quizzical";
const STAYS: &str = "Meadow name";

fn texts_with_the_value() -> usize {
    living(|bytes| bytes.windows(VALUE.len()).any(|w| w == VALUE.as_bytes()))
}

fn shapes_of(inverted: &[u32]) -> usize {
    living(|bytes| {
        let inverted_at = |at: usize| {
            bytes
                .get(at..at + 4)
                .map(|b| !u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
        };
        (0..bytes.len()).step_by(4).any(|from| {
            inverted_at(from) == Some(inverted[0])
                && (4..=48).step_by(4).any(|each| {
                    inverted
                        .iter()
                        .enumerate()
                        .all(|(at, glyph)| inverted_at(from + at * each) == Some(*glyph))
                })
        })
    })
}

#[derive(Clone, Copy)]
enum Msg {
    Hide,
    Lock,
    Count,
}

struct Page {
    shown: bool,
    count: usize,
}

impl Program for Page {
    type Msg = Msg;

    fn view(&self) -> El<Msg> {
        let mut root = el("div")
            .class("page")
            .child(el("button").id("hide").on_click(Msg::Hide).text("Hide"))
            .child(el("button").id("lock").on_click(Msg::Lock).text("Lock"))
            .child(el("button").id("count").on_click(Msg::Count).text("Count"))
            .child(el("p").text(format!("Counted {}", self.count)))
            .child(el("p").text(STAYS));
        for class in ["plain", "moved", "faded"] {
            root = root.child(el("div").class(class).child(el("p").text(STAYS)).child(
                el("p").child(el("span").text("Value ").child(el("b").text(if self.shown {
                    VALUE
                } else {
                    "hidden"
                }))),
            ));
        }
        if self.shown {
            root = root.child(el("div").class("moved").text(VALUE));
        }
        root
    }

    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Hide => {
                self.shown = false;
                cx.forget_text();
            }
            Msg::Lock => {
                self.shown = false;
                cx.reset_session();
            }
            Msg::Count => self.count += 1,
        }
    }
}

fn runtime<M: TextMeasure>(measure: M) -> Runtime<Page, M> {
    let mut stylist = Stylist::new(MediaEnv {
        width: 400.,
        height: 300.,
        ..Default::default()
    });
    stylist.add_stylesheet(Stylesheet::parse(
        ".page { font-family: sans-serif }
         .moved { transform: translate(3.3px, 1.7px) }
         .faded { opacity: 0.6; transform: translate(1.2px, 0.4px) }",
    ));
    let page = Page {
        shown: true,
        count: 0,
    };
    let mut runtime = Runtime::new(page, stylist, measure);
    runtime.view_mut().update().unwrap();
    runtime
}

fn click<M: TextMeasure>(runtime: &mut Runtime<Page, M>, id: &str) {
    let doc = &runtime.view().doc;
    let button = doc
        .descendants(doc.root())
        .into_iter()
        .find(|&n| doc.element(n).is_some_and(|e| e.id.as_deref() == Some(id)))
        .unwrap();
    runtime.apply(vec![Action::Click(button)]);
}

fn count<M: TextMeasure>(runtime: &mut Runtime<Page, M>) {
    click(runtime, "count");
    runtime.view_mut().update().unwrap();
}

fn inverted_glyphs_of_the_value(runtime: &Runtime<Page, SystemText>) -> Vec<u32> {
    runtime
        .view()
        .frame()
        .unwrap()
        .display_list
        .items
        .iter()
        .find_map(|item| match item {
            Item::Glyphs { runs, .. } => runs
                .iter()
                .find(|run| run.glyphs.len() == VALUE.len())
                .map(|run| run.glyphs.iter().map(|g| !g.id).collect()),
            _ => None,
        })
        .expect("the shown value is one run")
}

#[test]
fn a_hidden_value_is_in_no_layout_text_or_cache_while_the_rest_is_kept() {
    let _alone = ALONE.lock();
    for id in ["hide", "lock"] {
        let mut runtime = runtime(SystemText::new());
        let mut canvas = Canvas::new(400, 300, 1.0, Rgba::WHITE);
        App::draw(&mut runtime, &mut canvas);
        count(&mut runtime);
        App::draw(&mut runtime, &mut canvas);
        let glyphs = inverted_glyphs_of_the_value(&runtime);
        assert!(texts_with_the_value() > 0);
        assert!(shapes_of(&glyphs) > 0);
        click(&mut runtime, id);
        assert_eq!(texts_with_the_value(), 0, "{id}, before the next picture");
        assert_eq!(shapes_of(&glyphs), 0, "{id}, before the next picture");
        App::draw(&mut runtime, &mut canvas);
        assert_eq!(texts_with_the_value(), 0, "{id}");
        assert_eq!(shapes_of(&glyphs), 0, "{id}");
    }
}

#[derive(Clone, Default)]
struct Measured(Rc<RefCell<BTreeSet<String>>>);

impl TextMeasure for Measured {
    fn measure(&mut self, text: &str, style: &ComputedStyle, width: Option<f32>) -> (f32, f32) {
        self.0.borrow_mut().insert(text.into());
        FixedAdvance.measure(text, style, width)
    }

    fn forget(&mut self) {
        self.0.borrow_mut().clear();
    }
}

impl Measured {
    fn has(&self, text: &str) -> bool {
        self.0.borrow().iter().any(|seen| seen.contains(text))
    }
}

#[test]
fn forgetting_lays_out_every_text_again_and_an_ordinary_change_does_not() {
    let _alone = ALONE.lock();
    let measured = Measured::default();
    let mut runtime = runtime(measured.clone());
    assert!(measured.has(VALUE) && measured.has(STAYS));
    measured.0.borrow_mut().clear();
    count(&mut runtime);
    assert!(measured.has("Counted 1"));
    assert!(!measured.has(VALUE) && !measured.has(STAYS));
    click(&mut runtime, "hide");
    assert!(measured.has("Counted 1") && measured.has(STAYS));
    assert!(!measured.has(VALUE));
}
