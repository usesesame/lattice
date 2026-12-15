use latticeui::layout::FixedAdvance;
use latticeui::platform::{App, Event};
use latticeui::secret::Secret;
use latticeui::style::cascade::Stylist;
use latticeui::ui::*;
use std::sync::Arc;
use std::time::Duration;

enum Message {
    Add(usize),
    Cancel(TimerId),
    Hold(Secret, Arc<()>),
    Quit,
}

struct Model(usize);

impl Program for Model {
    type Msg = Message;
    fn view(&self) -> El<Message> {
        el("div").text(self.0.to_string())
    }
    fn update(&mut self, message: Message, cx: &mut Context<Message>) {
        match message {
            Message::Add(n) => self.0 += n,
            Message::Cancel(id) => assert!(cx.cancel(id)),
            Message::Hold(secret, marker) => drop((secret, marker)),
            Message::Quit => cx.close(),
        }
    }
}

fn runtime() -> Runtime<Model, FixedAdvance> {
    Runtime::new(Model(0), Stylist::new(Default::default()), FixedAdvance)
}

const STEP: Duration = Duration::from_millis(10);

#[test]
fn deadlines_coalesce_cancel_and_debounce() {
    let mut rt = runtime();
    let start = rt.view().origin();
    assert_eq!(rt.wake(), None);
    assert_eq!(
        rt.context().every(Duration::ZERO, || Message::Quit),
        Err(ScheduleError::InvalidDeadline)
    );
    assert_eq!(
        rt.context().after(Duration::MAX, Message::Quit),
        Err(ScheduleError::InvalidDeadline)
    );
    let old = rt.context().after(STEP, Message::Quit).unwrap();
    assert_eq!(rt.wake(), Some(start + STEP));
    assert!(!rt.advance(STEP / 2).redraw);
    assert!(rt.context().cancel(old));
    let new = rt.context().after(STEP, Message::Add(2)).unwrap();
    let periodic = rt.context().every(STEP, || Message::Add(1)).unwrap();
    assert!(!rt.advance(STEP / 2).redraw);
    assert!(rt.advance(STEP / 2).redraw);
    assert_eq!(rt.program.0, 3);
    assert!(!rt.context().cancel(new));
    rt.advance(STEP * 100);
    assert_eq!(rt.program.0, 4);
    rt.sender().send(Message::Cancel(periodic)).unwrap();
    assert!(!rt.advance(STEP).redraw);
    assert_eq!(rt.wake(), None);
    assert_eq!(rt.program.0, 4);
}

#[test]
fn traffic_and_timers_share_bounded_turns_and_close_cuts_off_backlog() {
    let mut rt = runtime();
    let tx = rt.sender();
    for _ in 0..MESSAGE_CAPACITY {
        tx.send(Message::Add(1)).unwrap();
    }
    assert_eq!(tx.send(Message::Quit), Err(ScheduleError::Full));
    for _ in 0..TIMER_CAPACITY {
        rt.context().after(STEP, Message::Add(1000)).unwrap();
    }
    assert_eq!(
        rt.context().after(STEP, Message::Quit),
        Err(ScheduleError::Full)
    );
    rt.advance(STEP);
    assert_eq!(rt.program.0, BATCH_SIZE * 1001);
    assert!(rt.wake().is_some());
    tx.send(Message::Quit).unwrap();
    assert!(rt.dispatch(&Event::CloseRequested).close);
    assert_eq!(rt.wake(), None);
    assert_eq!(tx.send(Message::Quit), Err(ScheduleError::Closed));
    assert!(!rt.advance(STEP).redraw);
}

#[test]
fn shutdown_and_drop_destroy_payloads_without_formatting() {
    for close in [true, false] {
        let marker = Arc::new(());
        let mut rt = runtime();
        let tx = rt.sender();
        let hold = || Message::Hold(Secret::from("fictional-value"), marker.clone());
        tx.send(Message::Quit).unwrap();
        tx.send(Message::Add(1)).unwrap();
        tx.send(hold()).unwrap();
        rt.context()
            .after(Duration::ZERO, Message::Add(10))
            .unwrap();
        rt.context().after(STEP, hold()).unwrap();
        assert_eq!(Arc::strong_count(&marker), 3);
        if close {
            assert!(rt.advance(Duration::ZERO).close);
            assert_eq!(rt.program.0, 0);
            assert_eq!(Arc::strong_count(&marker), 1);
            assert_eq!(rt.context().after(STEP, hold()), Err(ScheduleError::Closed));
        }
        drop(rt);
        let error = tx.send(hold()).unwrap_err();
        assert_eq!(format!("{tx:?} {error:?}"), "Sender Closed");
        assert_eq!(Arc::strong_count(&marker), 1);
    }
}

#[test]
fn timer_handles_are_scoped_and_due_cancellation_takes_effect_in_the_same_batch() {
    let mut a = runtime();
    let mut b = runtime();
    let later = a.context().after(STEP, Message::Quit).unwrap();
    let other = b.context().after(STEP, Message::Quit).unwrap();
    assert!(!b.context().cancel(later));
    assert!(b.context().cancel(other));
    a.context().after(STEP / 2, Message::Cancel(later)).unwrap();
    assert!(!a.advance(STEP).close);
    assert_eq!(a.wake(), None);
}
