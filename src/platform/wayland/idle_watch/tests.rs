use super::*;
use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};

const DISPLAY: u32 = 1;
const SEAT: u32 = 7;
const POINTER: u32 = 1;
const KEYBOARD: u32 = 2;
const NOTIFIER: u32 = 8;
const NEW_NOTIFIER: u32 = 10;
const IDLED: u32 = 0;
const RESUMED: u32 = 1;
const LONG: Duration = Duration::from_secs(5);
const MOMENT: Duration = Duration::from_millis(10);
const QUICK: Pace = Pace {
    quiet: Duration::from_millis(400),
    every: Duration::from_millis(50),
    trust: Duration::from_secs(1),
};

fn message(object: u32, opcode: u32, body: &[u8]) -> Vec<u8> {
    let size = 8 + body.len() as u32;
    [object, size << 16 | opcode]
        .iter()
        .flat_map(|word| word.to_ne_bytes())
        .chain(body.iter().copied())
        .collect()
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

fn global(registry: u32, name: u32, interface: &str, version: u32) -> Vec<u8> {
    let mut body = words(&[name, interface.len() as u32 + 1]);
    body.extend_from_slice(interface.as_bytes());
    body.resize(8 + (interface.len() / 4 + 1) * 4, 0);
    body.extend(words(&[version]));
    message(registry, 0, &body)
}

struct Desktop {
    stream: UnixStream,
    awake: Arc<Mutex<()>>,
    watched: Receiver<(u32, u32, u32)>,
    registry: Receiver<u32>,
    seats: Receiver<u32>,
}

struct Served {
    stream: UnixStream,
    version: u32,
    awake: Arc<Mutex<()>>,
    watched: Sender<(u32, u32, u32)>,
    registry: Sender<u32>,
    seats: Sender<u32>,
}

fn serve(mut desktop: Served) {
    let mut registry = None;
    let mut notifier = None;
    let mut notification = None;
    let mut head = [0; 8];
    while desktop.stream.read_exact(&mut head).is_ok() {
        let word = |at: usize, from: &[u8]| {
            u32::from_ne_bytes(from[at * 4..at * 4 + 4].try_into().unwrap())
        };
        let (object, opcode) = (word(0, &head), word(1, &head) & 0xffff);
        let mut body = vec![0; (word(1, &head) >> 16) as usize - 8];
        desktop.stream.read_exact(&mut body).unwrap();
        let last = body.len().checked_sub(4).map(|at| word(at / 4, &body));
        let _awake = desktop.awake.lock().unwrap();
        match (object, opcode) {
            (DISPLAY, 0) => {
                let question = word(0, &body);
                let mut done = message(question, 0, &words(&[0]));
                done.extend(message(DISPLAY, 1, &words(&[question])));
                let _ = desktop.stream.write_all(&done);
            }
            (DISPLAY, 1) => {
                let new = word(0, &body);
                registry = Some(new);
                let mut globals = global(new, NOTIFIER, "ext_idle_notifier_v1", desktop.version);
                globals.extend(global(new, SEAT, "wl_seat", 7));
                desktop.stream.write_all(&globals).unwrap();
                desktop.registry.send(new).unwrap();
            }
            (_, 0) if Some(object) == registry => {
                let new = last.unwrap();
                if [NOTIFIER, NEW_NOTIFIER].contains(&word(0, &body)) {
                    notifier = Some(new);
                } else {
                    let devices = message(new, 0, &words(&[POINTER | KEYBOARD]));
                    desktop.stream.write_all(&devices).unwrap();
                    desktop.seats.send(new).unwrap();
                }
            }
            (_, 1 | 2) if Some(object) == notifier && notification.is_none() => {
                notification = Some(word(0, &body));
                let _ = desktop
                    .watched
                    .send((word(0, &body), opcode, word(1, &body)));
            }
            (_, 0) if Some(object) == notification => notification = None,
            _ => {
                let _ = desktop.stream.shutdown(Shutdown::Both);
                panic!("asked object {object} for {opcode}");
            }
        }
    }
}

impl Desktop {
    fn open(version: u32) -> (Self, IdleWatch) {
        Self::open_at(version, QUICK)
    }

    fn open_at(version: u32, pace: Pace) -> (Self, IdleWatch) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        let stream = theirs.try_clone().unwrap();
        let awake = Arc::new(Mutex::new(()));
        let (watched, watches) = channel();
        let (registry, registries) = channel();
        let (seats, bound) = channel();
        let served = Served {
            stream: theirs,
            version,
            awake: awake.clone(),
            watched,
            registry,
            seats,
        };
        std::thread::spawn(move || serve(served));
        let conn = Connection::from_socket(ours).expect("libwayland-client must be installed");
        let desktop = Self {
            stream,
            awake,
            watched: watches,
            registry: registries,
            seats: bound,
        };
        (desktop, IdleWatch::on(conn, pace).unwrap())
    }

    fn watched(&self) -> u32 {
        let (notification, request, quiet) = self.watched.recv_timeout(LONG).unwrap();
        assert_eq!((request, quiet), (2, 400));
        notification
    }

    fn says(&mut self, object: u32, event: u32, body: &[u32]) {
        self.stream
            .write_all(&message(object, event, &words(body)))
            .unwrap();
    }
}

fn until(happened: impl Fn() -> bool) {
    let start = Instant::now();
    while !happened() {
        assert!(start.elapsed() < LONG, "no change in time");
        std::thread::sleep(MOMENT);
    }
}

fn becomes(watch: &IdleWatch, known: bool) {
    until(|| watch.idle_for().is_some() == known);
}

fn used(watch: &IdleWatch) -> Option<Instant> {
    open(&watch.0).used
}

fn after(start: Instant, seconds: f64) -> Instant {
    start + Duration::from_secs_f64(seconds)
}

fn steady(start: Instant, seconds: u32) -> Proof {
    let mut proof = Proof::new(PACE);
    for second in (0..=seconds).step_by(4) {
        let at = after(start, second.into());
        assert!(proof.holds(at));
        proof.answer(at, at);
    }
    proof
}

#[test]
fn use_is_known_only_after_a_whole_quiet_spell_was_watched() {
    let start = Instant::now();
    assert_eq!(steady(start, 24).used, None);
    let proof = steady(start, 28);
    assert_eq!(proof.used, Some(after(start, 8.0)));
    assert_eq!(
        proof.idle_for(after(start, 29.0)),
        Some(Duration::from_secs(21))
    );
}

#[test]
fn the_last_use_stays_where_it_was_while_nobody_touches_anything() {
    let start = Instant::now();
    let mut proof = steady(start, 40);
    proof.idle = true;
    for second in [44.0, 48.0, 52.0] {
        proof.answer(after(start, second), after(start, second));
    }
    assert_eq!(
        proof.idle_for(after(start, 52.0)),
        Some(Duration::from_secs(32))
    );
}

#[test]
fn a_late_answer_counts_and_expires_from_when_it_was_asked_for() {
    let pace = Pace {
        every: Duration::from_millis(500),
        trust: Duration::from_secs(2),
        ..QUICK
    };
    let (desktop, watch) = Desktop::open_at(2, pace);
    desktop.watched();
    becomes(&watch, true);
    let before = used(&watch);
    let awake = desktop.awake.clone();
    let frozen = awake.lock().unwrap();
    std::thread::sleep(Duration::from_millis(1_200));
    let thawed = Instant::now();
    drop(frozen);
    until(|| used(&watch) > before);
    let _frozen_again = awake.lock().unwrap();
    let late = Duration::from_millis(400);
    assert!(used(&watch).unwrap() + pace.quiet + late < thawed);
    assert!(watch.idle_for().unwrap() > pace.quiet + late);
    std::thread::sleep((thawed + pace.trust - late).saturating_duration_since(Instant::now()));
    assert_eq!(watch.idle_for(), None);
}

#[test]
fn a_report_that_comes_right_after_a_late_answer_is_not_taken_for_use() {
    let pace = Pace {
        every: Duration::from_millis(500),
        trust: Duration::from_secs(2),
        ..QUICK
    };
    let (mut desktop, watch) = Desktop::open_at(2, pace);
    let notification = desktop.watched();
    until(|| open(&watch.0).steady.is_some());
    let started = open(&watch.0).steady.unwrap();
    let answered = || open(&watch.0).answered.unwrap();
    until(|| answered() > started);
    let awake = desktop.awake.clone();
    let frozen = awake.lock().unwrap();
    std::thread::sleep(Duration::from_millis(700));
    let before = answered();
    drop(frozen);
    until(|| answered() > before);
    desktop.says(notification, IDLED, &[]);
    until(|| open(&watch.0).idle);
    std::thread::sleep(pace.every * 2);
    assert_eq!(used(&watch), None);
}

#[test]
fn a_desktop_that_is_silent_for_over_six_seconds_is_not_trusted() {
    let start = Instant::now();
    let proof = steady(start, 40);
    assert!(proof.holds(after(start, 46.0)));
    assert!(proof.idle_for(after(start, 46.0)).is_some());
    assert!(!proof.holds(after(start, 46.1)));
    assert_eq!(proof.idle_for(after(start, 46.1)), None);
}

#[test]
fn work_in_other_apps_counts_until_it_stops() {
    let (mut desktop, watch) = Desktop::open(2);
    let notification = desktop.watched();
    assert_eq!(watch.idle_for(), None);
    becomes(&watch, true);
    assert!(watch.idle_for().unwrap() >= QUICK.quiet);
    desktop.says(notification, IDLED, &[]);
    until(|| open(&watch.0).idle);
    let stopped = used(&watch);
    std::thread::sleep(QUICK.every * 4);
    assert_eq!(used(&watch), stopped);
    desktop.says(notification, RESUMED, &[]);
    until(|| used(&watch) > stopped);
}

#[test]
fn coming_back_counts_without_waiting_for_the_next_question() {
    let pace = Pace {
        every: Duration::from_secs(1),
        trust: LONG,
        ..QUICK
    };
    let (mut desktop, watch) = Desktop::open_at(2, pace);
    let notification = desktop.watched();
    becomes(&watch, true);
    desktop.says(notification, IDLED, &[]);
    until(|| open(&watch.0).idle);
    let stopped = used(&watch);
    desktop.says(notification, RESUMED, &[]);
    std::thread::sleep(pace.every / 2);
    assert!(used(&watch) > stopped);
}

#[test]
fn a_desktop_that_froze_is_watched_for_a_whole_quiet_spell_again() {
    let (desktop, watch) = Desktop::open(2);
    desktop.watched();
    becomes(&watch, true);
    let awake = desktop.awake.clone();
    let frozen = awake.lock().unwrap();
    std::thread::sleep(QUICK.trust + QUICK.every);
    assert_eq!(watch.idle_for(), None);
    let thawed = Instant::now();
    drop(frozen);
    desktop.watched();
    becomes(&watch, true);
    assert!(used(&watch).unwrap() > thawed);
}

#[test]
fn a_changed_keyboard_or_mouse_is_not_taken_for_use() {
    let (mut desktop, watch) = Desktop::open(2);
    desktop.watched();
    let seat = desktop.seats.recv_timeout(LONG).unwrap();
    becomes(&watch, true);
    desktop.says(seat, 0, &[POINTER | KEYBOARD]);
    std::thread::sleep(QUICK.every);
    assert!(desktop.watched.try_recv().is_err());
    desktop.says(seat, 0, &[KEYBOARD]);
    let changed = desktop.watched();
    assert_eq!(watch.idle_for(), None);
    desktop.says(changed, IDLED, &[]);
    std::thread::sleep(QUICK.quiet + QUICK.every * 4);
    assert_eq!(watch.idle_for(), None);
}

#[test]
fn a_removed_seat_gives_no_answer_until_there_is_a_new_one() {
    let (mut desktop, watch) = Desktop::open(2);
    desktop.watched();
    let registry = desktop.registry.recv_timeout(LONG).unwrap();
    becomes(&watch, true);
    desktop.says(registry, 1, &[SEAT]);
    becomes(&watch, false);
    std::thread::sleep(QUICK.quiet + QUICK.every * 4);
    assert_eq!(watch.idle_for(), None);
    let seat = global(registry, SEAT + 2, "wl_seat", 7);
    desktop.stream.write_all(&seat).unwrap();
    desktop.watched();
    becomes(&watch, true);
}

#[test]
fn a_removed_notifier_gives_no_answer_until_there_is_a_new_one() {
    let (mut desktop, watch) = Desktop::open(2);
    desktop.watched();
    let registry = desktop.registry.recv_timeout(LONG).unwrap();
    becomes(&watch, true);
    let newer = global(registry, NEW_NOTIFIER, "ext_idle_notifier_v1", 2);
    desktop.stream.write_all(&newer).unwrap();
    desktop.watched();
    desktop.says(registry, 1, &[NOTIFIER]);
    becomes(&watch, true);
    desktop.says(registry, 1, &[NEW_NOTIFIER]);
    becomes(&watch, false);
    let seat = desktop.seats.recv_timeout(LONG).unwrap();
    desktop.says(seat, 0, &[KEYBOARD]);
    let older = global(registry, NEW_NOTIFIER + 1, "ext_idle_notifier_v1", 1);
    desktop.stream.write_all(&older).unwrap();
    std::thread::sleep(QUICK.quiet + QUICK.every * 4);
    assert!(desktop.watched.try_recv().is_err());
    assert_eq!(watch.idle_for(), None);
    let again = global(registry, NOTIFIER, "ext_idle_notifier_v1", 2);
    desktop.stream.write_all(&again).unwrap();
    desktop.watched();
    becomes(&watch, true);
}

#[test]
fn a_desktop_that_counts_a_playing_film_as_use_is_not_asked() {
    let (desktop, watch) = Desktop::open(1);
    desktop.seats.recv_timeout(LONG).unwrap();
    std::thread::sleep(QUICK.quiet + QUICK.every * 4);
    assert!(desktop.watched.try_recv().is_err());
    assert_eq!(watch.idle_for(), None);
}

#[test]
fn a_lost_desktop_gives_no_answer() {
    let (desktop, watch) = Desktop::open(2);
    desktop.watched();
    becomes(&watch, true);
    let lost = Instant::now();
    desktop.stream.shutdown(Shutdown::Both).unwrap();
    until(|| Arc::weak_count(&watch.0) == 0);
    assert_eq!(watch.idle_for(), None);
    assert!(lost.elapsed() < QUICK.trust / 2);
}

#[test]
fn watching_ends_with_its_owner() {
    let (desktop, watch) = Desktop::open(2);
    desktop.watched();
    drop(watch);
    assert_eq!(
        desktop.watched.recv_timeout(LONG),
        Err(RecvTimeoutError::Disconnected)
    );
}
