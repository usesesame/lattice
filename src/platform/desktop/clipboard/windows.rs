use super::super::handle;
use super::{Clipboard, MAX_BYTES, Secret, Session, Window};
use std::sync::Arc;
use std::time::Instant;
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL, HWND},
    System::{
        DataExchange::*,
        Memory::{GHND, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
    UI::WindowsAndMessaging::GetForegroundWindow,
};
use zeroize::Zeroize;

const TEXT: u32 = CF_UNICODETEXT as u32;

struct Open;

impl Open {
    fn new(hwnd: HWND) -> Option<Self> {
        (unsafe { OpenClipboard(hwnd) } != 0).then(|| Self)
    }

    fn release(&self, item: &Owned) -> bool {
        let owner = unsafe { GetClipboardOwner() };
        let sequence = unsafe { GetClipboardSequenceNumber() };
        !item.matches(owner, sequence) || unsafe { EmptyClipboard() } != 0
    }

    fn read(&self, active: impl Fn() -> bool) -> Option<Secret> {
        let data = unsafe { GetClipboardData(TEXT) };
        if data.is_null() || !active() {
            return None;
        }
        let bytes = unsafe { GlobalSize(data) };
        if !(2..=2 * (MAX_BYTES + 1)).contains(&bytes) || !bytes.is_multiple_of(2) {
            return None;
        }
        let ptr = unsafe { GlobalLock(data) }.cast::<u16>();
        if ptr.is_null() {
            return None;
        }
        let text = decode(unsafe { std::slice::from_raw_parts(ptr, bytes / 2) });
        unsafe { GlobalUnlock(data) };
        text
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        unsafe { CloseClipboard() };
    }
}

fn decode(words: &[u16]) -> Option<Secret> {
    let end = words.iter().position(|&w| w == 0)?;
    let mut text = Secret::with_capacity(end);
    for c in char::decode_utf16(words[..end].iter().copied()) {
        let c = c.ok()?;
        if text.len() + c.len_utf8() > MAX_BYTES {
            return None;
        }
        text.push(c);
    }
    (!text.is_empty()).then_some(text)
}

struct Block(HGLOBAL);

impl Block {
    fn allocate(bytes: usize) -> Option<Self> {
        let data = unsafe { GlobalAlloc(GHND, bytes) };
        (!data.is_null()).then(|| Self(data))
    }

    fn text(text: &Secret) -> Option<Self> {
        if text.is_empty() || text.len() > MAX_BYTES || text.expose().contains('\0') {
            return None;
        }
        let words = text.expose().encode_utf16();
        let data = Self::allocate(2 * (words.clone().count() + 1))?;
        let ptr = unsafe { GlobalLock(data.0) }.cast::<u16>();
        if ptr.is_null() {
            return None;
        }
        for (index, word) in words.enumerate() {
            unsafe { ptr.add(index).write(word) };
        }
        unsafe { GlobalUnlock(data.0) };
        Some(data)
    }

    fn submit(self, _open: &Open, format: u32) -> bool {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return false;
        }
        std::mem::forget(self);
        true
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        unsafe {
            let ptr = GlobalLock(self.0).cast::<u8>();
            if !ptr.is_null() {
                std::slice::from_raw_parts_mut(ptr, GlobalSize(self.0)).zeroize();
                GlobalUnlock(self.0);
            }
            GlobalFree(self.0);
        }
    }
}

pub(super) struct Access {
    hwnd: HWND,
    target: Target,
}

struct Target {
    window: usize,
    session: Session,
}

impl Access {
    pub(super) fn for_window(window: &Arc<Window>, session: Session) -> Option<Self> {
        let hwnd = handle(window).ok()?;
        Some(Self {
            hwnd,
            target: Target {
                window: hwnd.addr(),
                session,
            },
        })
    }
}

impl Target {
    fn valid_for(&self, foreground: HWND) -> bool {
        foreground.addr() == self.window && self.session.current()
    }

    fn current(&self) -> bool {
        self.valid_for(unsafe { GetForegroundWindow() })
    }
}

pub(super) struct Owned {
    hwnd: HWND,
    sequence: u32,
    pub(super) deadline: Option<Instant>,
}

impl Owned {
    pub(super) fn release(&self) -> bool {
        Open::new(self.hwnd).is_some_and(|open| open.release(self))
    }

    fn matches(&self, owner: HWND, sequence: u32) -> bool {
        self.hwnd == owner && self.sequence == sequence && sequence != 0
    }
}

impl Clipboard {
    pub(super) fn request(&mut self, access: Access) {
        let target = access.target;
        let sequence = unsafe { GetClipboardSequenceNumber() };
        self.reader.start(
            move || target.current(),
            move |active| {
                let open = Open::new(std::ptr::null_mut())?;
                if !active() || sequence == 0 || unsafe { GetClipboardSequenceNumber() } != sequence
                {
                    return None;
                }
                open.read(active)
            },
        );
    }

    pub(super) fn publish(
        &mut self,
        access: &Access,
        text: &Secret,
        sensitive: bool,
        deadline: Option<Instant>,
    ) -> bool {
        if !access.target.session.current() {
            return false;
        }
        let Some(payload) = Block::text(text) else {
            return false;
        };
        let privacy = if sensitive {
            let format = unsafe {
                RegisterClipboardFormatW(windows_sys::core::w!(
                    "ExcludeClipboardContentFromMonitorProcessing"
                ))
            };
            let Some(marker) = Block::allocate(4) else {
                return false;
            };
            if format == 0 {
                return false;
            }
            Some((format, marker))
        } else {
            None
        };
        let Some(open) = Open::new(access.hwnd) else {
            return false;
        };
        if !access.target.session.current() || unsafe { EmptyClipboard() } == 0 {
            return false;
        }
        self.owned = None;
        if let Some((format, marker)) = privacy
            && !marker.submit(&open, format)
        {
            return false;
        }
        let tracked = sensitive || deadline.is_some();
        if !access.target.session.current()
            || (tracked && unsafe { GetClipboardSequenceNumber() } == 0)
            || !payload.submit(&open, TEXT)
            || !access.target.session.current()
        {
            unsafe { EmptyClipboard() };
            return false;
        }
        if tracked {
            drop(open);
            let sequence = unsafe { GetClipboardSequenceNumber() };
            if sequence == 0 || unsafe { GetClipboardOwner() } != access.hwnd {
                return false;
            }
            self.owned = Some(Owned {
                hwnd: access.hwnd,
                sequence,
                deadline,
            });
            if !access.target.session.current() {
                self.clear();
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::{dangling_mut, null_mut};

    #[test]
    fn text_round_trips_non_bmp_and_rejects_malformed_input() {
        let data = Secret::from("Šiauliai 🗝");
        let block = Block::text(&data).unwrap();
        let ptr = unsafe { GlobalLock(block.0) }.cast::<u16>();
        assert!(!ptr.is_null());
        let words = unsafe { std::slice::from_raw_parts(ptr, GlobalSize(block.0) / 2) };
        assert_eq!(decode(words), Some(data));
        unsafe { GlobalUnlock(block.0) };
        for invalid in [&[][..], &[0], &[65], &[0xd800, 0], &[0xdc00, 0]] {
            assert!(decode(invalid).is_none());
        }
        assert_eq!(decode(&[65, 0, 66]), Some(Secret::from("A")));
        assert!(Block::text(&Secret::from("a\0b")).is_none());
        assert!(Block::text(&Secret::from("a".repeat(MAX_BYTES + 1))).is_none());
        let mut too_big = vec![0x4e00; MAX_BYTES / 3 + 1];
        too_big.push(0);
        assert!(decode(&too_big).is_none());
    }

    #[test]
    fn focus_loss_and_a_fast_unlock_invalidate_the_transfer() {
        use crate::platform::session::{HostState, Monitor};
        let (monitor, mut source) = Monitor::from_host(HostState::Active);
        let hwnd: HWND = dangling_mut();
        let target = Target {
            window: hwnd.addr(),
            session: Session::new(Some(monitor.gate())).unwrap(),
        };
        assert!(target.valid_for(hwnd));
        assert!(!target.valid_for(null_mut()));
        source.notify(HostState::Blocked);
        assert!(Session::new(Some(monitor.gate())).is_none());
        source.notify(HostState::Active);
        assert!(monitor.take());
        assert!(!target.valid_for(hwnd));
        assert!(Session::new(Some(monitor.gate())).is_some());
    }

    #[test]
    fn a_copy_needs_no_focus_but_never_outlives_the_session() {
        use crate::platform::session::{HostState, Monitor};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE,
        };
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                windows_sys::core::w!("Static"),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        let (monitor, mut source) = Monitor::from_host(HostState::Active);
        let access = Access {
            hwnd,
            target: Target {
                window: hwnd.addr(),
                session: Session::new(Some(monitor.gate())).unwrap(),
            },
        };
        let mut clipboard = Clipboard::new(crate::platform::Waker(Arc::new(|| {})));
        let text = Secret::from("harbour lantern");
        assert!(!access.target.current());
        assert!(clipboard.publish(&access, &text, true, None));
        assert_eq!(unsafe { GetClipboardOwner() }, hwnd);
        assert_eq!(
            Open::new(hwnd).and_then(|open| open.read(|| true)),
            Some(text)
        );
        source.notify(HostState::Blocked);
        assert!(!clipboard.publish(&access, &Secret::from("too late"), true, None));
        clipboard.shutdown();
        assert!(
            Open::new(hwnd)
                .and_then(|open| open.read(|| true))
                .is_none()
        );
        unsafe { DestroyWindow(hwnd) };
    }

    #[test]
    fn clear_requires_both_the_original_window_and_sequence() {
        let owner = Owned {
            hwnd: dangling_mut(),
            sequence: 17,
            deadline: None,
        };
        assert!(owner.matches(owner.hwnd, 17));
        assert!(!owner.matches(owner.hwnd, 18));
        assert!(!owner.matches(null_mut(), 17));
        assert!(!owner.matches(owner.hwnd, 0));
    }
}
