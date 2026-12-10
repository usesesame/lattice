use crate::secret::{Secret, extend_wiped};
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::io::Errno;
use std::time::{Duration, Instant};
use zeroize::Zeroize;

pub const MAX_PASTE_BYTES: usize = 4 * 1024 * 1024;
pub const TRANSFER_TIMEOUT: Duration = Duration::from_secs(5);
pub const MAX_MIME_TYPES: usize = 64;
pub const MAX_MIME_BYTES: usize = 256;
pub const MAX_WRITERS: usize = 8;
pub const HINT_MIME: &str = "x-kde-passwordManagerHint";
pub const HINT_SECRET: &str = "secret";

const OFFER_MIMES: [&str; 4] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "TEXT",
];
const READ_MIMES: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

pub fn offered_mimes(sensitive: bool) -> Vec<&'static str> {
    let mut out = OFFER_MIMES.to_vec();
    if sensitive {
        out.push(HINT_MIME);
    }
    out
}

pub fn data_for(mime: &str, text: &Secret, sensitive: bool) -> Option<Secret> {
    if mime == HINT_MIME {
        return sensitive.then(|| Secret::from(HINT_SECRET));
    }
    OFFER_MIMES.contains(&mime).then(|| text.clone())
}

pub fn pick_mime(offered: &[String]) -> Option<&String> {
    READ_MIMES
        .iter()
        .find_map(|want| offered.iter().find(|m| m.eq_ignore_ascii_case(want)))
}

pub fn add_mime(list: &mut Vec<String>, mime: String) -> bool {
    if list.len() >= MAX_MIME_TYPES || mime.len() > MAX_MIME_BYTES || list.contains(&mime) {
        return false;
    }
    list.push(mime);
    true
}

pub(crate) fn copy_target<M, D>(
    manager: Option<M>,
    device: Option<D>,
    serial: Option<u32>,
    len: usize,
) -> Result<(M, D, u32), &'static str> {
    if len > MAX_PASTE_BYTES {
        return Err("the copy is larger than the clipboard limit");
    }
    match (manager, device, serial) {
        (Some(m), Some(d), Some(s)) => Ok((m, d, s)),
        (None, _, _) | (_, None, _) => Err("this seat has no clipboard"),
        (_, _, None) => Err("no input event has arrived yet"),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PasteFrom<O> {
    Own(Secret),
    Offer(O, String),
    Refused(&'static str),
}

pub(crate) fn paste_from<O: Clone + PartialEq>(
    held: Option<&Secret>,
    reading: bool,
    selection: Option<&O>,
    offers: &[(O, Vec<String>)],
) -> PasteFrom<O> {
    if let Some(text) = held {
        return PasteFrom::Own(text.clone());
    }
    if reading {
        return PasteFrom::Refused("another paste is still being read");
    }
    let Some(offer) = selection else {
        return PasteFrom::Refused("the clipboard is empty");
    };
    match offers
        .iter()
        .find(|(o, _)| o == offer)
        .and_then(|(_, m)| pick_mime(m))
    {
        Some(mime) => PasteFrom::Offer(offer.clone(), mime.clone()),
        None => PasteFrom::Refused("the clipboard holds no text"),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Pump<T> {
    Pending,
    Done(T),
}

pub struct Reader {
    fd: OwnedFd,
    bytes: Vec<u8>,
    deadline: Instant,
}

impl Reader {
    pub fn new(fd: OwnedFd, now: Instant) -> std::io::Result<Reader> {
        rustix::io::ioctl_fionbio(&fd, true)?;
        Ok(Reader {
            fd,
            bytes: Vec::new(),
            deadline: now + TRANSFER_TIMEOUT,
        })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn pump(&mut self, now: Instant) -> Pump<Option<Secret>> {
        let mut chunk = [0u8; 4096];
        let out = loop {
            match rustix::io::read(&self.fd, &mut chunk) {
                Ok(0) => break Pump::Done(Secret::from_utf8(std::mem::take(&mut self.bytes))),
                Ok(n) if self.bytes.len().saturating_add(n) > MAX_PASTE_BYTES => {
                    break Pump::Done(None);
                }
                Ok(n) => extend_wiped(&mut self.bytes, &chunk[..n]),
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) if now < self.deadline => break Pump::Pending,
                Err(_) => break Pump::Done(None),
            }
        };
        chunk.zeroize();
        out
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.bytes.zeroize();
    }
}

pub struct Writer {
    fd: OwnedFd,
    data: Secret,
    sent: usize,
    deadline: Instant,
}

impl Writer {
    pub fn new(fd: OwnedFd, data: Secret, now: Instant) -> std::io::Result<Writer> {
        rustix::io::ioctl_fionbio(&fd, true)?;
        Ok(Writer {
            fd,
            data,
            sent: 0,
            deadline: now + TRANSFER_TIMEOUT,
        })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn pump(&mut self, now: Instant) -> Pump<bool> {
        let bytes = self.data.expose().as_bytes();
        loop {
            if self.sent >= bytes.len() {
                return Pump::Done(true);
            }
            match rustix::io::write(&self.fd, &bytes[self.sent..]) {
                Ok(0) => return Pump::Done(false),
                Ok(n) => self.sent += n,
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) if now < self.deadline => return Pump::Pending,
                Err(_) => return Pump::Done(false),
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct Owner {
    current: Option<(u64, Option<Instant>)>,
}

impl Owner {
    pub fn set(&mut self, id: u64, now: Instant, clear_after: Option<Duration>) {
        self.current = Some((id, clear_after.and_then(|d| now.checked_add(d))));
    }

    pub fn current(&self) -> Option<u64> {
        self.current.map(|(id, _)| id)
    }

    pub fn cancelled(&mut self, id: u64) {
        if self.current() == Some(id) {
            self.current = None;
        }
    }

    pub fn next(&self) -> Option<Instant> {
        self.current.and_then(|(_, at)| at)
    }

    pub fn due(&mut self, now: Instant) -> Option<u64> {
        match self.current {
            Some((id, Some(at))) if now >= at => {
                self.current = None;
                Some(id)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::pipe::{PipeFlags, pipe_with};
    use std::io::Write;

    fn pipe() -> (OwnedFd, std::fs::File) {
        let (r, w) = pipe_with(PipeFlags::CLOEXEC).expect("pipe");
        (r, std::fs::File::from(w))
    }

    fn finish(reader: &mut Reader) -> Option<Secret> {
        loop {
            if let Pump::Done(v) = reader.pump(Instant::now()) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_reader_returns_text_at_the_end_of_the_stream() {
        let (r, mut w) = pipe();
        let now = Instant::now();
        let mut reader = Reader::new(r, now).expect("reader");
        w.write_all("päste ".as_bytes()).expect("write");
        assert_eq!(reader.pump(now), Pump::Pending);
        w.write_all(b"me").expect("write");
        drop(w);
        assert_eq!(
            finish(&mut reader).as_ref().map(Secret::expose),
            Some("päste me")
        );
    }

    #[test]
    fn a_reader_refuses_invalid_huge_and_slow_pastes() {
        let (r, mut w) = pipe();
        let mut reader = Reader::new(r, Instant::now()).expect("reader");
        w.write_all(&[b'a', 0xff]).expect("write");
        drop(w);
        assert_eq!(finish(&mut reader), None);

        let (r, mut w) = pipe();
        let mut reader = Reader::new(r, Instant::now()).expect("reader");
        let feeder = std::thread::spawn(move || {
            let chunk = vec![b'a'; 64 * 1024];
            for _ in 0..(MAX_PASTE_BYTES / chunk.len() + 2) {
                if w.write_all(&chunk).is_err() {
                    return;
                }
            }
        });
        assert_eq!(finish(&mut reader), None);
        drop(reader);
        feeder.join().expect("feeder");

        let (r, mut w) = pipe();
        let now = Instant::now();
        let mut reader = Reader::new(r, now).expect("reader");
        w.write_all(b"partial").expect("write");
        assert_eq!(reader.pump(now), Pump::Pending);
        assert_eq!(reader.pump(now + TRANSFER_TIMEOUT), Pump::Done(None));
        drop(w);
    }

    #[test]
    fn a_paste_at_the_size_limit_is_accepted() {
        let (r, mut w) = pipe();
        let mut reader = Reader::new(r, Instant::now()).expect("reader");
        let feeder = std::thread::spawn(move || {
            w.write_all(&vec![b'a'; MAX_PASTE_BYTES]).expect("write");
        });
        assert_eq!(finish(&mut reader).map(|s| s.len()), Some(MAX_PASTE_BYTES));
        feeder.join().expect("feeder");
    }

    #[test]
    fn a_writer_never_blocks_and_gives_up_at_its_deadline() {
        let (r, w) = pipe_with(PipeFlags::CLOEXEC).expect("pipe");
        let now = Instant::now();
        let big = Secret::from("x".repeat(1 << 20));
        let mut writer = Writer::new(w, big, now).expect("writer");
        assert_eq!(writer.pump(now), Pump::Pending);
        assert_eq!(writer.pump(now + TRANSFER_TIMEOUT), Pump::Done(false));
        drop(r);

        let (r, w) = pipe_with(PipeFlags::CLOEXEC).expect("pipe");
        let mut writer = Writer::new(w, Secret::from("copied"), now).expect("writer");
        assert_eq!(writer.pump(now), Pump::Done(true));
        drop(writer);
        let mut out = String::new();
        std::io::Read::read_to_string(&mut std::fs::File::from(r), &mut out).expect("read");
        assert_eq!(out, "copied");

        let (r, w) = pipe_with(PipeFlags::CLOEXEC).expect("pipe");
        drop(r);
        let mut writer = Writer::new(w, Secret::from("gone"), now).expect("writer");
        assert_eq!(writer.pump(now), Pump::Done(false));
    }

    #[test]
    fn only_the_current_entry_is_cleared_and_only_once() {
        let t = Instant::now();
        let mut o = Owner::default();
        o.set(1, t, Some(Duration::from_secs(30)));
        assert_eq!(o.due(t + Duration::from_secs(29)), None);
        o.set(
            2,
            t + Duration::from_secs(10),
            Some(Duration::from_secs(30)),
        );
        assert_eq!(o.due(t + Duration::from_secs(31)), None);
        assert_eq!(o.next(), Some(t + Duration::from_secs(40)));
        assert_eq!(o.due(t + Duration::from_secs(40)), Some(2));
        assert_eq!(o.due(t + Duration::from_secs(41)), None);

        o.set(3, t, Some(Duration::from_secs(1)));
        o.cancelled(2);
        assert_eq!(o.current(), Some(3));
        o.cancelled(3);
        assert_eq!(o.due(t + Duration::from_secs(5)), None);

        o.set(4, t, None);
        assert_eq!(o.due(t + Duration::from_secs(1 << 30)), None);
        o.set(5, t, Some(Duration::MAX));
        assert_eq!(o.next(), None);
    }

    #[test]
    fn types_are_bounded_and_picked_in_order() {
        let mut list = Vec::new();
        for i in 0..100 {
            add_mime(&mut list, format!("type/{i}"));
        }
        assert_eq!(list.len(), MAX_MIME_TYPES);
        let mut list = Vec::new();
        assert!(!add_mime(&mut list, "a".repeat(MAX_MIME_BYTES + 1)));
        assert!(add_mime(&mut list, "text/plain".into()));
        assert!(!add_mime(&mut list, "text/plain".into()));
        assert!(add_mime(&mut list, "TEXT/PLAIN;CHARSET=UTF-8".into()));
        assert_eq!(
            pick_mime(&list).map(String::as_str),
            Some("TEXT/PLAIN;CHARSET=UTF-8")
        );
        assert_eq!(pick_mime(&["image/png".to_string()]), None);
        assert_eq!(pick_mime(&["TEXT".to_string()]), None);
    }

    #[test]
    fn a_copy_needs_a_clipboard_and_an_input_serial() {
        assert_eq!(copy_target(Some(1), Some(2), Some(7), 3), Ok((1, 2, 7)));
        assert!(copy_target(None::<u8>, Some(2), Some(7), 3).is_err());
        assert!(copy_target(Some(1), None::<u8>, Some(7), 3).is_err());
        assert!(copy_target(Some(1), Some(2), None, 3).is_err());
        assert!(copy_target(Some(1), Some(2), Some(7), MAX_PASTE_BYTES + 1).is_err());
        assert!(copy_target(Some(1), Some(2), Some(7), MAX_PASTE_BYTES).is_ok());
    }

    #[test]
    fn our_own_entry_is_pasted_without_a_pipe() {
        let own = Secret::from("ours");
        let offers = vec![
            (1u8, vec!["text/plain".to_string()]),
            (2, vec!["image/png".to_string()]),
        ];
        assert_eq!(
            paste_from(Some(&own), true, Some(&1), &offers),
            PasteFrom::Own(own.clone())
        );
        assert_eq!(
            paste_from(None, false, Some(&1), &offers),
            PasteFrom::Offer(1, "text/plain".into())
        );
        assert!(matches!(
            paste_from(None, true, Some(&1), &offers),
            PasteFrom::Refused(_)
        ));
        assert!(matches!(
            paste_from(None, false, None, &offers),
            PasteFrom::Refused(_)
        ));
        assert!(matches!(
            paste_from(None, false, Some(&2), &offers),
            PasteFrom::Refused(_)
        ));
        assert!(matches!(
            paste_from(None, false, Some(&3), &offers),
            PasteFrom::Refused(_)
        ));
    }

    #[test]
    fn the_hint_is_offered_only_for_secrets() {
        let s = Secret::from("pw");
        assert!(offered_mimes(true).contains(&HINT_MIME));
        assert!(!offered_mimes(false).contains(&HINT_MIME));
        assert_eq!(
            data_for(HINT_MIME, &s, true).as_ref().map(Secret::expose),
            Some("secret")
        );
        assert_eq!(data_for(HINT_MIME, &s, false), None);
        assert_eq!(
            data_for("UTF8_STRING", &s, true)
                .as_ref()
                .map(Secret::expose),
            Some("pw")
        );
        assert_eq!(data_for("image/png", &s, true), None);
    }
}
