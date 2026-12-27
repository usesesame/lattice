use latticeui::{
    css::sheet::MediaEnv, dom::Element, layout::FixedAdvance, platform::*, secret::Secret,
    style::cascade::Stylist, ui::*, view::Action,
};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
#[derive(Clone)]
enum Msg {
    Arm,
    End,
    Reset,
    Record,
    Payload(Arc<()>),
    Request(Arc<ResetSender<Msg>>),
    Copy,
    Used(Instant),
    UsedThenReset(Instant),
}
#[derive(Default)]
struct Model {
    armed: bool,
    ended: bool,
    records: usize,
    retired: usize,
    resets: usize,
    next: Option<ResetSender<Msg>>,
}
impl Program for Model {
    type Msg = Msg;
    fn view(&self) -> El<Msg> {
        let root = el("main").child(
            el("button")
                .id("record")
                .on_click(Msg::Record)
                .text("Record"),
        );
        if self.ended {
            return root.child(
                el("button")
                    .id("new")
                    .on_click(Msg::Record)
                    .text("New session"),
            );
        }
        root.child(
            el("input")
                .id("entry")
                .attr("type", "password")
                .secret_value(&Secret::from("fictional-marker")),
        )
        .child(el("button").id("end").on_click(Msg::End).text("End"))
    }
    fn update(&mut self, msg: Msg, cx: &mut Context<Msg>) {
        match msg {
            Msg::Arm => self.armed = true,
            Msg::Record => self.records += 1,
            Msg::Copy => cx.copy_secret(&Secret::from("fictional-marker"), None),
            Msg::Payload(data) => {
                drop(data);
                self.records += 1
            }
            Msg::End => {
                cx.reset_session();
                self.ended = true;
                cx.focus("new");
            }
            Msg::Reset => {
                assert!(!cx.from_input());
                self.ended = true;
                self.resets += 1;
                self.next = Some(cx.reset_sender());
                cx.reset_session();
                cx.focus("new");
            }
            Msg::Request(tx) => {
                tx.send(Msg::Reset).unwrap();
            }
            Msg::Used(at) => cx.used_elsewhere(at),
            Msg::UsedThenReset(at) => {
                cx.used_elsewhere(at);
                cx.reset_session();
            }
        }
    }
    fn idle_reset(&self) -> Option<(Duration, Msg)> {
        (self.armed && !self.ended).then_some((Duration::from_secs(5), Msg::Reset))
    }
    fn document_retired(&mut self) {
        self.retired += 1;
    }
}
type Rt = Runtime<Model, FixedAdvance>;
fn start() -> Rt {
    let css = Stylist::new(MediaEnv {
        width: 390.,
        height: 650.,
        ..Default::default()
    });
    let mut rt = Runtime::new(Model::default(), css, FixedAdvance);
    rt.view_mut().update().unwrap();
    rt
}
fn id(rt: &Rt, name: &str) -> usize {
    let d = &rt.view().doc;
    d.descendants(d.root())
        .into_iter()
        .find(|&n| d.element(n).is_some_and(|e| e.id.as_deref() == Some(name)))
        .unwrap()
}
#[test]
fn reset_beats_full_queue_and_due_timers_and_retires_senders() {
    let mut rt = start();
    let marker = Arc::new(());
    let tx = rt.sender();
    for _ in 0..MESSAGE_CAPACITY {
        tx.send(Msg::Payload(marker.clone())).unwrap()
    }
    assert_eq!(tx.send(Msg::Record), Err(ScheduleError::Full));
    rt.context()
        .after(Duration::ZERO, Msg::Payload(marker.clone()))
        .unwrap();
    rt.context()
        .every(Duration::from_millis(1), || Msg::Record)
        .unwrap();
    let reset = rt.reset_sender();
    let stale = rt.reset_sender();
    std::thread::spawn(move || reset.send(Msg::Reset))
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(tx.send(Msg::Record), Err(ScheduleError::Closed));
    assert_eq!(stale.send(Msg::Record), Err(ScheduleError::Closed));
    assert!(rt.task_deadline().is_some());
    let reply = rt.advance(Duration::from_secs(2));
    assert!(reply.session_reset && reply.redraw && !reply.close);
    assert_eq!(rt.program.records, 0);
    assert_eq!(rt.program.resets, 1);
    assert_eq!(rt.program.retired, 1);
    assert_eq!(Arc::strong_count(&marker), 1);
    assert!(rt.task_deadline().is_none());
    assert_eq!(stale.send(Msg::Reset), Err(ScheduleError::Closed));
    rt.sender().send(Msg::Record).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.program.records, 1);
}
#[test]
fn reset_during_a_callback_drops_the_rest_of_the_batch() {
    let mut rt = start();
    let tx = rt.sender();
    tx.send(Msg::Request(Arc::new(rt.reset_sender()))).unwrap();
    tx.send(Msg::Record).unwrap();
    rt.context().after(Duration::ZERO, Msg::Record).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    assert_eq!(rt.program.records, 0);
    assert_eq!(rt.program.resets, 1);
}
#[test]
fn reset_from_input_retires_controls_and_buffered_effects() {
    let mut rt = start();
    let old = rt.sender();
    old.send(Msg::Copy).unwrap();
    rt.advance(Duration::ZERO);
    let field = id(&rt, "entry");
    rt.view_mut().focus(Some(field), true);
    rt.view_mut().update().unwrap();
    let before = rt.view().doc.handle(id(&rt, "record")).unwrap();
    let entry = rt.view().doc.handle(field).unwrap();
    let end = id(&rt, "end");
    let reply = rt.apply(vec![Action::Click(end), Action::Click(before.id())]);
    assert!(reply.session_reset && rt.program.ended);
    assert!(rt.take_clipboard().is_empty());
    assert_eq!(rt.program.records, 0);
    assert!(rt.view().doc.resolve(entry).is_none() && rt.view().doc.resolve(before).is_none());
    assert_eq!(rt.view().field_count(), 0);
    assert_eq!(rt.view().focused(), Some(id(&rt, "new")));
    assert_eq!(old.send(Msg::Record), Err(ScheduleError::Closed));
    rt.dispatch(&Event::Access(AccessRequest {
        target: before.generation(),
        action: AccessAction::Click,
    }));
    assert_eq!(rt.program.records, 0);
}
#[test]
fn host_reset_preempts_stale_input_and_shutdown_drops_pending_notice() {
    let mut rt = start();
    let record = id(&rt, "record");
    rt.reset_sender().send(Msg::Reset).unwrap();
    assert!(rt.apply(vec![Action::Click(record)]).session_reset);
    assert_eq!(rt.program.records, 0);
    assert_eq!(rt.program.resets, 1);
    let marker = Arc::new(());
    let tx = rt.reset_sender();
    tx.send(Msg::Payload(marker.clone())).unwrap();
    rt.shutdown();
    assert_eq!(Arc::strong_count(&marker), 1);
    assert_eq!(tx.send(Msg::Record), Err(ScheduleError::Closed));
    assert!(!rt.advance(Duration::ZERO).session_reset);
}

#[test]
fn a_reset_forgets_the_styles_it_remembered() {
    let mut rt = start();
    let view = rt.view_mut();
    let root = view.doc.root();
    let card = Element::new("div").style("color: #123456");
    let card = view.doc.append(root, card);
    let title = view.doc.append(card, Element::new("p"));
    view.update().unwrap();
    let styled = view.frame().unwrap().styles.styles[title].as_ref().unwrap();
    let style = Rc::downgrade(&styled.style);
    view.doc.remove(card).unwrap();
    view.update().unwrap();
    view.update().unwrap();
    assert!(style.upgrade().is_some());
    rt.reset_sender().send(Msg::Reset).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    assert!(style.upgrade().is_none());
}

#[test]
fn reset_preserves_window_events_and_invalidates_reused_controls() {
    let mut rt = start();
    for cycle in 1..=100 {
        let handle = rt.view().doc.handle(id(&rt, "record")).unwrap();
        let width = 410. + cycle as f32;
        let old = rt.sender();
        rt.reset_sender().send(Msg::Reset).unwrap();
        let reply = rt.dispatch(&Event::Resized {
            width,
            height: 600.,
            scale: 1.25,
        });
        assert!(reply.session_reset && reply.redraw);
        assert_eq!(rt.view().stylist.env.width, width);
        assert_eq!(rt.program.retired, cycle);
        assert_eq!(rt.program.resets, cycle);
        assert_eq!(old.send(Msg::Record), Err(ScheduleError::Closed));
        assert!(rt.view().doc.resolve(handle).is_none());
        rt.dispatch(&Event::Access(AccessRequest {
            target: handle.generation(),
            action: AccessAction::Click,
        }));
        assert_eq!(rt.program.records, 0);
    }
}

#[test]
fn the_program_can_rearm_the_host_from_inside_the_window_loop() {
    let mut rt = start();
    let stale = rt.reset_sender();
    rt.reset_sender().send(Msg::Reset).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    let next = rt.program.next.take().unwrap();
    assert_eq!(stale.send(Msg::Reset), Err(ScheduleError::Closed));
    assert!(!rt.advance(Duration::ZERO).session_reset);
    next.send(Msg::Reset).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    assert_eq!(rt.program.resets, 2);
    assert_eq!(next.send(Msg::Reset), Err(ScheduleError::Closed));
}

fn timed() -> Rt {
    let mut rt = start();
    rt.sender().send(Msg::Arm).unwrap();
    rt.advance(Duration::ZERO);
    rt
}

#[test]
fn idle_reset_preempts_due_timers_full_inbox_and_buffered_effects() {
    let mut rt = timed();
    assert_eq!(
        rt.task_deadline(),
        Some(rt.view().origin() + Duration::from_secs(5))
    );
    rt.sender().send(Msg::Copy).unwrap();
    rt.advance(Duration::from_secs(4));
    let old = rt.sender();
    for _ in 0..MESSAGE_CAPACITY {
        old.send(Msg::Record).unwrap();
    }
    rt.context()
        .after(Duration::from_secs(1), Msg::Record)
        .unwrap();
    let reply = rt.advance(Duration::from_secs(1));
    assert!(reply.session_reset && reply.redraw);
    assert_eq!(
        (rt.program.records, rt.program.resets, rt.program.retired),
        (0, 1, 1)
    );
    assert!(rt.take_clipboard().is_empty());
    assert_eq!(old.send(Msg::Record), Err(ScheduleError::Closed));
    assert!(rt.task_deadline().is_none());
    assert!(!rt.advance(Duration::from_secs(100)).session_reset);
}

#[test]
fn only_deliberate_activity_extends_the_deadline() {
    let mut rt = timed();
    let origin = rt.view().origin();
    let mut key = KeyEvent {
        key: Key::Down,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Default::default(),
    };
    for event in [
        Event::Key(key.clone()),
        Event::PointerButton {
            button: Button::Left,
            pressed: true,
        },
        Event::TouchDown {
            id: 1,
            x: 4.,
            y: 4.,
        },
        Event::Scroll { dx: 0., dy: 2. },
        Event::Wheel { dx: 0., dy: 2. },
    ] {
        let first = rt.task_deadline().unwrap();
        rt.advance(Duration::from_secs(2));
        rt.dispatch(&event);
        assert_eq!(rt.task_deadline(), Some(first + Duration::from_secs(2)));
        rt.dispatch(&Event::TouchCancel);
    }
    key.repeat = true;
    rt.advance(Duration::from_secs(4));
    rt.pump(origin);
    for event in [
        Event::Key(key),
        Event::PointerMoved { x: 4., y: 5. },
        Event::Focus(false),
        Event::Focus(true),
        Event::Scroll { dx: 0., dy: 0. },
        Event::Wheel { dx: 0., dy: 0. },
        Event::Access(AccessRequest {
            target: u64::MAX,
            action: AccessAction::Click,
        }),
        Event::Ime(ime::ImeEvent::Reset),
    ] {
        rt.dispatch(&event);
    }
    assert!(rt.advance(Duration::from_secs(1)).session_reset);
}

#[test]
fn use_outside_the_window_extends_the_deadline_from_when_it_happened() {
    let mut rt = timed();
    let origin = rt.view().origin();
    let seconds = |n| origin + Duration::from_secs(n);
    rt.advance(Duration::from_secs(4));
    rt.sender().send(Msg::Used(seconds(3))).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.task_deadline(), Some(seconds(8)));
    rt.sender().send(Msg::Used(seconds(2))).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(rt.task_deadline(), Some(seconds(8)));
    rt.sender().send(Msg::Used(seconds(900))).unwrap();
    rt.advance(Duration::from_secs(1));
    assert_eq!(rt.task_deadline(), Some(seconds(10)));
    assert!(!rt.advance(Duration::from_secs(4)).session_reset);
    assert!(rt.advance(Duration::from_secs(1)).session_reset);
}

#[test]
fn use_outside_the_window_never_saves_a_session_that_is_due_or_over() {
    let mut rt = timed();
    let origin = rt.view().origin();
    let seconds = |n| origin + Duration::from_secs(n);
    rt.sender().send(Msg::Used(seconds(4))).unwrap();
    assert!(rt.advance(Duration::from_secs(5)).session_reset);
    assert_eq!(rt.program.resets, 1);
    let mut rt = timed();
    rt.advance(Duration::from_secs(4));
    rt.sender().send(Msg::UsedThenReset(seconds(4))).unwrap();
    assert!(rt.advance(Duration::ZERO).session_reset);
    assert!(rt.task_deadline().is_none());
    let mut rt = start();
    rt.advance(Duration::from_secs(4));
    rt.sender().send(Msg::Used(seconds(900))).unwrap();
    rt.advance(Duration::ZERO);
    assert!(rt.task_deadline().is_none());
    rt.advance(Duration::from_secs(4));
    rt.sender().send(Msg::Arm).unwrap();
    rt.advance(Duration::ZERO);
    assert_eq!(
        rt.task_deadline(),
        Some(rt.view().origin() + Duration::from_secs(13))
    );
}

#[test]
fn host_reset_wins_at_idle_cutoff_and_shutdown_cancels_the_deadline() {
    let mut rt = timed();
    rt.reset_sender().send(Msg::End).unwrap();
    assert!(rt.advance(Duration::from_secs(5)).session_reset);
    assert_eq!(rt.program.resets, 0);
    assert_eq!(rt.program.retired, 1);
    let mut rt = timed();
    rt.shutdown();
    assert!(rt.task_deadline().is_none());
    assert!(!rt.advance(Duration::from_secs(5)).session_reset);
}

#[test]
fn accessible_activation_extends_a_session_but_a_retired_target_cannot() {
    let mut rt = timed();
    rt.accessibility("Example", true);
    let target = rt
        .view()
        .doc
        .handle(id(&rt, "record"))
        .unwrap()
        .generation();
    let event = Event::Access(AccessRequest {
        target,
        action: AccessAction::Click,
    });
    rt.advance(Duration::from_secs(4));
    rt.dispatch(&event);
    assert_eq!(rt.program.records, 1);
    assert!(!rt.advance(Duration::from_secs(4)).session_reset);
    assert!(rt.advance(Duration::from_secs(1)).session_reset);
    rt.program.ended = false;
    rt.sender().send(Msg::Arm).unwrap();
    rt.advance(Duration::ZERO);
    rt.accessibility("Example", true);
    rt.advance(Duration::from_secs(4));
    rt.dispatch(&event);
    assert_eq!(rt.program.records, 1);
    assert!(rt.advance(Duration::from_secs(1)).session_reset);
    assert_eq!(rt.program.resets, 2);
}

#[test]
fn the_host_can_start_blocked_and_its_loss_retires_the_entire_queue() {
    use session::{HostState, Monitor};
    let (monitor, mut host) = Monitor::from_host(HostState::Blocked);
    let mut rt = start();
    let old = rt.sender();
    rt.watch_session(monitor, || Msg::Reset);
    assert_eq!(rt.program.resets, 1);
    assert_eq!(old.send(Msg::Record), Err(ScheduleError::Closed));
    let click = |rt: &mut Rt| {
        let n = id(rt, "record");
        rt.apply(vec![Action::Click(n)]);
    };
    click(&mut rt);
    assert_eq!(rt.program.records, 0);
    host.notify(HostState::Active);
    assert!(rt.advance(Duration::ZERO).session_reset);
    click(&mut rt);
    assert_eq!(rt.program.records, 1);
    let tx = rt.sender();
    for _ in 0..MESSAGE_CAPACITY {
        tx.send(Msg::Record).unwrap();
    }
    drop(host);
    assert!(rt.advance(Duration::ZERO).session_reset);
    assert_eq!(rt.program.resets, 3);
    click(&mut rt);
    assert_eq!(rt.program.records, 1);
    assert_eq!(tx.send(Msg::Record), Err(ScheduleError::Closed));
}

#[test]
fn ticking_clock_before_dispatch_keeps_idle_and_timers_fresh() {
    let mut rt = timed();
    let origin = rt.view().origin();
    let t_input = origin + Duration::from_secs(4);
    assert!(!rt.tick(t_input).session_reset);
    let key = Event::Key(KeyEvent {
        key: Key::Down,
        pressed: true,
        repeat: false,
        text: None,
        modifiers: Default::default(),
    });
    rt.dispatch(&key);
    assert_eq!(rt.task_deadline(), Some(t_input + Duration::from_secs(5)));
    rt.context()
        .after(Duration::from_millis(50), Msg::Record)
        .unwrap();
    assert!(!rt.tick(t_input + Duration::from_millis(25)).session_reset);
    assert_eq!(rt.program.records, 0);
    assert!(!rt.tick(t_input + Duration::from_millis(50)).session_reset);
    assert_eq!(rt.program.records, 1);
}
