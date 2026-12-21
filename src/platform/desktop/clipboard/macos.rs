use super::{Clipboard, MAX_BYTES, Secret, Session, Window};
use objc2::exception::catch;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardContentsOptions, NSPasteboardItem, NSPasteboardTypeString,
    NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, ns_string};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Instant;

pub(super) struct Access {
    window: Arc<Window>,
    session: Session,
}

impl Access {
    pub(super) fn for_window(window: &Arc<Window>, session: Session) -> Option<Self> {
        window.has_focus().then(|| Self {
            window: window.clone(),
            session,
        })
    }

    fn current(&self) -> bool {
        self.window.has_focus() && self.session.current()
    }
}

fn count(board: &NSPasteboard) -> Option<isize> {
    unsafe { catch(AssertUnwindSafe(|| board.changeCount())) }
        .ok()
        .filter(|n| *n >= 0)
}

pub(super) struct Owned {
    board: Retained<NSPasteboard>,
    change: isize,
    pub(super) deadline: Option<Instant>,
}

impl Owned {
    pub(super) fn release(&self) -> bool {
        let Some(current) = count(&self.board) else {
            return false;
        };
        current != self.change
            || unsafe { catch(AssertUnwindSafe(|| self.board.clearContents())) }
                .is_ok_and(|new| new > current)
    }
}

fn read(board: &NSPasteboard, change: isize, active: &dyn Fn() -> bool) -> Option<Secret> {
    if !active() || count(board)? != change {
        return None;
    }
    let data = unsafe {
        catch(AssertUnwindSafe(|| {
            board.dataForType(NSPasteboardTypeString)
        }))
    }
    .ok()??;
    if data.is_empty() || data.len() > MAX_BYTES || count(board)? != change || !active() {
        return None;
    }
    let text = std::str::from_utf8(data.bytes()).ok()?;
    (!text.contains('\0')).then(|| Secret::from(text))
}

fn item(text: &Secret, sensitive: bool) -> Option<Retained<NSPasteboardItem>> {
    let item = unsafe { NSPasteboardItem::new() };
    if sensitive {
        let empty = NSData::with_bytes(&[]);
        for marker in [
            ns_string!("org.nspasteboard.ConcealedType"),
            ns_string!("org.nspasteboard.TransientType"),
        ] {
            if !unsafe { item.setData_forType(&empty, marker) } {
                return None;
            }
        }
    }
    let data = NSData::with_bytes(text.expose().as_bytes());
    unsafe { item.setData_forType(&data, NSPasteboardTypeString) }.then_some(item)
}

impl Clipboard {
    pub(super) fn request(&mut self, access: Access) {
        if !access.current() {
            return;
        }
        let board = unsafe { NSPasteboard::generalPasteboard() };
        let Some(change) = count(&board) else {
            return;
        };
        self.reader.start(
            move || access.session.current(),
            move |active| {
                autoreleasepool(|_| {
                    let board = unsafe { NSPasteboard::generalPasteboard() };
                    read(&board, change, active)
                })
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
        self.publish_to(
            unsafe { NSPasteboard::generalPasteboard() },
            text,
            sensitive,
            deadline,
            || access.current(),
        )
    }

    fn publish_to(
        &mut self,
        board: Retained<NSPasteboard>,
        text: &Secret,
        sensitive: bool,
        deadline: Option<Instant>,
        active: impl Fn() -> bool,
    ) -> bool {
        let Some(item) = item(text, sensitive) else {
            return false;
        };
        let writer = ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item);
        let items = NSArray::from_vec(vec![writer]);
        let options = if sensitive {
            NSPasteboardContentsOptions::NSPasteboardContentsCurrentHostOnly
        } else {
            NSPasteboardContentsOptions::empty()
        };
        if !active() {
            return false;
        }
        let Ok(change) = (unsafe {
            catch(AssertUnwindSafe(|| {
                board.prepareForNewContentsWithOptions(options)
            }))
        }) else {
            return false;
        };
        if change < 0 {
            return false;
        }
        let owner = Owned {
            board,
            change,
            deadline,
        };
        let published = active()
            && count(&owner.board) == Some(change)
            && unsafe { catch(AssertUnwindSafe(|| owner.board.writeObjects(&items))) }
                .unwrap_or(false)
            && count(&owner.board) == Some(change)
            && active();
        self.owned = (sensitive || deadline.is_some() || !published).then_some(owner);
        if !published {
            self.clear();
        }
        published
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::Waker;
    use std::{cell::Cell, time::Duration};

    struct PrivateBoard(Retained<NSPasteboard>);

    impl Drop for PrivateBoard {
        fn drop(&mut self) {
            unsafe { objc2::msg_send![&*self.0, releaseGlobally] }
        }
    }

    fn with_board(test: impl FnOnce(&Retained<NSPasteboard>, &mut Clipboard)) {
        autoreleasepool(|_| {
            let board = PrivateBoard(unsafe { NSPasteboard::pasteboardWithUniqueName() });
            let mut clipboard = Clipboard::new(Waker(Arc::new(|| {})));
            test(&board.0, &mut clipboard);
        });
    }

    #[test]
    fn native_copy_preserves_unicode_and_marks_only_sensitive_items() {
        with_board(|board, clipboard| {
            let text = Secret::from("Šiauliai 🗝");
            for sensitive in [true, false] {
                assert!(clipboard.publish_to(board.clone(), &text, sensitive, None, || true));
                let change = count(board).unwrap();
                assert_eq!(read(board, change, &|| true).as_ref(), Some(&text));
                assert!(read(board, change, &|| false).is_none());
                for marker in [
                    ns_string!("org.nspasteboard.ConcealedType"),
                    ns_string!("org.nspasteboard.TransientType"),
                ] {
                    assert_eq!(unsafe { board.dataForType(marker) }.is_some(), sensitive);
                }
                clipboard.reset();
                assert_eq!(
                    read(board, count(board).unwrap(), &|| true).is_none(),
                    sensitive
                );
            }
        });
    }

    #[test]
    fn expiry_and_shutdown_preserve_an_external_replacement() {
        with_board(|board, clipboard| {
            let deadline = Instant::now() + Duration::from_secs(30);
            for replace in [false, true] {
                assert!(clipboard.publish_to(
                    board.clone(),
                    &Secret::from("fiction"),
                    true,
                    Some(deadline),
                    || true
                ));
                let change = count(board).unwrap();
                clipboard.expire(Instant::now());
                assert!(read(board, change, &|| true).is_some());
                if replace {
                    unsafe {
                        board.clearContents();
                        assert!(board.setString_forType(ns_string!("new"), NSPasteboardTypeString));
                    }
                }
                clipboard.expire(deadline);
                clipboard.shutdown();
                assert!(read(board, change, &|| true).is_none());
                assert_eq!(
                    read(board, count(board).unwrap(), &|| true),
                    replace.then(|| Secret::from("new"))
                );
            }
            assert!(clipboard.publish_to(
                board.clone(),
                &Secret::from("fiction"),
                true,
                None,
                || true
            ));
            clipboard.shutdown();
            assert!(read(board, count(board).unwrap(), &|| true).is_none());
        });
    }

    #[test]
    fn interruption_and_invalid_data_cannot_supply_a_paste() {
        with_board(|board, clipboard| {
            let calls = Cell::new(0);
            assert!(!clipboard.publish_to(
                board.clone(),
                &Secret::from("fiction"),
                true,
                None,
                || {
                    calls.set(calls.get() + 1);
                    calls.get() < 3
                }
            ));
            assert_eq!(calls.get(), 3);
            assert!(read(board, count(board).unwrap(), &|| true).is_none());
            for bytes in [&[][..], &[0xff], b"a\0b", &vec![b'a'; MAX_BYTES + 1]] {
                unsafe {
                    board.clearContents();
                    assert!(
                        board.setData_forType(
                            Some(&NSData::with_bytes(bytes)),
                            NSPasteboardTypeString
                        )
                    );
                }
                assert!(read(board, count(board).unwrap(), &|| true).is_none());
            }
        });
    }
}
