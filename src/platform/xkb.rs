use super::{Key, Modifiers};
use crate::secret::Secret;
use std::ffi::{CString, c_char};
use std::ptr::NonNull;
use xkbcommon_dl::{
    XKB_MOD_NAME_ALT, XKB_MOD_NAME_CTRL, XKB_MOD_NAME_LOGO, XKB_MOD_NAME_SHIFT, XkbCommon,
    XkbCommonCompose, keysyms, xkb_compose_compile_flags, xkb_compose_feed_result,
    xkb_compose_state, xkb_compose_state_flags, xkb_compose_status, xkb_compose_table, xkb_context,
    xkb_context_flags, xkb_keymap, xkb_keymap_compile_flags, xkb_keymap_format, xkb_state,
    xkb_state_component,
};
use zeroize::Zeroize;

pub const MAX_KEYMAP_BYTES: usize = 8 << 20;
const MAX_KEY_TEXT: usize = 64;

pub struct KeyPress {
    pub key: Key,
    pub text: Option<Secret>,
    pub repeats: bool,
}

struct Compose {
    lib: &'static XkbCommonCompose,
    table: NonNull<xkb_compose_table>,
    state: NonNull<xkb_compose_state>,
}

impl Drop for Compose {
    fn drop(&mut self) {
        unsafe {
            (self.lib.xkb_compose_state_unref)(self.state.as_ptr());
            (self.lib.xkb_compose_table_unref)(self.table.as_ptr());
        }
    }
}

struct Loaded {
    keymap: NonNull<xkb_keymap>,
    state: NonNull<xkb_state>,
}

pub struct Keyboard {
    lib: &'static XkbCommon,
    context: NonNull<xkb_context>,
    loaded: Option<Loaded>,
    compose: Option<Compose>,
}

impl Keyboard {
    pub fn new() -> Option<Keyboard> {
        let lib = xkbcommon_dl::xkbcommon_option()?;
        let context = NonNull::new(unsafe {
            (lib.xkb_context_new)(xkb_context_flags::XKB_CONTEXT_NO_FLAGS)
        })?;
        unsafe {
            (lib.xkb_context_set_log_level)(
                context.as_ptr(),
                xkbcommon_dl::xkb_log_level::XKB_LOG_LEVEL_CRITICAL,
            )
        };
        let mut keyboard = Keyboard {
            lib,
            context,
            loaded: None,
            compose: None,
        };
        keyboard.compose = keyboard.load_compose();
        Some(keyboard)
    }

    fn load_compose(&self) -> Option<Compose> {
        let lib = xkbcommon_dl::xkbcommon_compose_option()?;
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .filter_map(|k| std::env::var(k).ok())
            .find(|v| !v.is_empty())
            .unwrap_or_else(|| "C".into());
        let locale = CString::new(locale).ok()?;
        let table = NonNull::new(unsafe {
            (lib.xkb_compose_table_new_from_locale)(
                self.context.as_ptr(),
                locale.as_ptr(),
                xkb_compose_compile_flags::XKB_COMPOSE_COMPILE_NO_FLAGS,
            )
        })?;
        let Some(state) = NonNull::new(unsafe {
            (lib.xkb_compose_state_new)(
                table.as_ptr(),
                xkb_compose_state_flags::XKB_COMPOSE_STATE_NO_FLAGS,
            )
        }) else {
            unsafe { (lib.xkb_compose_table_unref)(table.as_ptr()) };
            return None;
        };
        Some(Compose { lib, table, state })
    }

    pub fn set_keymap(&mut self, bytes: &[u8]) -> bool {
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        if end == 0 || end > MAX_KEYMAP_BYTES {
            return false;
        }
        let Ok(text) = CString::new(&bytes[..end]) else {
            return false;
        };
        let Some(keymap) = NonNull::new(unsafe {
            (self.lib.xkb_keymap_new_from_string)(
                self.context.as_ptr(),
                text.as_ptr(),
                xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
                xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
            )
        }) else {
            return false;
        };
        let Some(state) = NonNull::new(unsafe { (self.lib.xkb_state_new)(keymap.as_ptr()) }) else {
            unsafe { (self.lib.xkb_keymap_unref)(keymap.as_ptr()) };
            return false;
        };
        self.drop_keymap();
        self.loaded = Some(Loaded { keymap, state });
        self.reset_compose();
        true
    }

    pub fn reset_compose(&self) {
        if let Some(c) = &self.compose {
            unsafe { (c.lib.xkb_compose_state_reset)(c.state.as_ptr()) };
        }
    }

    fn drop_keymap(&mut self) {
        if let Some(l) = self.loaded.take() {
            unsafe {
                (self.lib.xkb_state_unref)(l.state.as_ptr());
                (self.lib.xkb_keymap_unref)(l.keymap.as_ptr());
            }
        }
    }

    pub fn update_modifiers(&mut self, depressed: u32, latched: u32, locked: u32, group: u32) {
        if let Some(l) = &self.loaded {
            unsafe {
                (self.lib.xkb_state_update_mask)(
                    l.state.as_ptr(),
                    depressed,
                    latched,
                    locked,
                    0,
                    0,
                    group,
                );
            }
        }
    }

    pub fn modifiers(&self) -> Modifiers {
        let Some(l) = &self.loaded else {
            return Modifiers::default();
        };
        let active = |name: &[u8]| unsafe {
            (self.lib.xkb_state_mod_name_is_active)(
                l.state.as_ptr(),
                name.as_ptr() as *const c_char,
                xkb_state_component::XKB_STATE_MODS_EFFECTIVE,
            ) > 0
        };
        Modifiers {
            shift: active(XKB_MOD_NAME_SHIFT),
            ctrl: active(XKB_MOD_NAME_CTRL),
            alt: active(XKB_MOD_NAME_ALT),
            logo: active(XKB_MOD_NAME_LOGO),
        }
    }

    pub fn key(&self, evdev_code: u32) -> Option<Key> {
        let l = self.loaded.as_ref()?;
        let code = evdev_code.checked_add(8)?;
        let sym = unsafe { (self.lib.xkb_state_key_get_one_sym)(l.state.as_ptr(), code) };
        Some(key_of(sym, unsafe { (self.lib.xkb_keysym_to_utf32)(sym) }))
    }

    pub fn press(&mut self, evdev_code: u32) -> Option<KeyPress> {
        let l = self.loaded.as_ref()?;
        let code = evdev_code.checked_add(8)?;
        let sym = unsafe { (self.lib.xkb_state_key_get_one_sym)(l.state.as_ptr(), code) };
        let repeats = unsafe { (self.lib.xkb_keymap_key_repeats)(l.keymap.as_ptr(), code) } > 0;
        let key = key_of(sym, unsafe { (self.lib.xkb_keysym_to_utf32)(sym) });
        let text = match self.compose_feed(sym) {
            Composed::Done(text) => text,
            Composed::Pending => None,
            Composed::Plain => self.key_text(l.state, code),
        };
        Some(KeyPress {
            key,
            text: text.filter(|t| !t.expose().chars().any(char::is_control)),
            repeats,
        })
    }

    fn key_text(&self, state: NonNull<xkb_state>, code: u32) -> Option<Secret> {
        let mut buf = [0u8; MAX_KEY_TEXT];
        let n = unsafe {
            (self.lib.xkb_state_key_get_utf8)(
                state.as_ptr(),
                code,
                buf.as_mut_ptr() as *mut c_char,
                buf.len(),
            )
        };
        let text = utf8_from(&buf, n);
        buf.zeroize();
        text
    }

    fn compose_feed(&self, sym: u32) -> Composed {
        let Some(c) = &self.compose else {
            return Composed::Plain;
        };
        let s = c.state.as_ptr();
        unsafe {
            if (c.lib.xkb_compose_state_feed)(s, sym)
                == xkb_compose_feed_result::XKB_COMPOSE_FEED_IGNORED
            {
                return Composed::Plain;
            }
            match (c.lib.xkb_compose_state_get_status)(s) {
                xkb_compose_status::XKB_COMPOSE_COMPOSING => Composed::Pending,
                xkb_compose_status::XKB_COMPOSE_COMPOSED => {
                    let mut buf = [0u8; MAX_KEY_TEXT];
                    let n = (c.lib.xkb_compose_state_get_utf8)(
                        s,
                        buf.as_mut_ptr() as *mut c_char,
                        buf.len(),
                    );
                    (c.lib.xkb_compose_state_reset)(s);
                    let text = utf8_from(&buf, n);
                    buf.zeroize();
                    Composed::Done(text)
                }
                xkb_compose_status::XKB_COMPOSE_CANCELLED => {
                    (c.lib.xkb_compose_state_reset)(s);
                    Composed::Done(None)
                }
                xkb_compose_status::XKB_COMPOSE_NOTHING => Composed::Plain,
            }
        }
    }
}

enum Composed {
    Plain,
    Pending,
    Done(Option<Secret>),
}

fn utf8_from(buf: &[u8], written: i32) -> Option<Secret> {
    let n = usize::try_from(written).ok()?;
    if n == 0 || n >= buf.len() {
        return None;
    }
    std::str::from_utf8(&buf[..n]).ok().map(Secret::from)
}

pub fn key_of(sym: u32, utf32: u32) -> Key {
    match sym {
        keysyms::Return | keysyms::KP_Enter => Key::Enter,
        keysyms::Tab | keysyms::ISO_Left_Tab => Key::Tab,
        keysyms::BackSpace => Key::Backspace,
        keysyms::Delete | keysyms::KP_Delete => Key::Delete,
        keysyms::Menu => Key::Menu,
        keysyms::F10 => Key::F10,
        keysyms::Escape => Key::Escape,
        keysyms::Left | keysyms::KP_Left => Key::Left,
        keysyms::Right | keysyms::KP_Right => Key::Right,
        keysyms::Up | keysyms::KP_Up => Key::Up,
        keysyms::Down | keysyms::KP_Down => Key::Down,
        keysyms::Home | keysyms::KP_Home => Key::Home,
        keysyms::End | keysyms::KP_End => Key::End,
        keysyms::Page_Up | keysyms::KP_Page_Up => Key::PageUp,
        keysyms::Page_Down | keysyms::KP_Page_Down => Key::PageDown,
        keysyms::space | keysyms::KP_Space => Key::Space,
        keysyms::Insert | keysyms::KP_Insert => Key::Insert,
        _ => match char::from_u32(utf32) {
            Some(c) if utf32 != 0 && !c.is_control() => Key::Char(c),
            _ => Key::Other(sym),
        },
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        self.compose = None;
        self.drop_keymap();
        unsafe { (self.lib.xkb_context_unref)(self.context.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keysyms_map_to_named_keys_and_characters() {
        assert_eq!(key_of(keysyms::Return, 13), Key::Enter);
        assert_eq!(key_of(keysyms::ISO_Left_Tab, 0), Key::Tab);
        assert_eq!(key_of(0x61, 0x61), Key::Char('a'));
        assert_eq!(key_of(0x1000161, 0x161), Key::Char('š'));
        assert_eq!(key_of(0xffe1, 0), Key::Other(0xffe1));
    }

    #[test]
    fn key_text_is_bounded_and_valid_utf8() {
        assert_eq!(
            utf8_from(b"ab\0", 2).as_ref().map(Secret::expose),
            Some("ab")
        );
        assert_eq!(utf8_from(&[0xff, 0, 0], 1), None);
        assert_eq!(utf8_from(&[b'a'; 4], 4), None);
        assert_eq!(utf8_from(b"a", -1), None);
    }

    fn compiled_keymap(layout: &str) -> Vec<u8> {
        let kb = Keyboard::new().expect("libxkbcommon");
        let layout = CString::new(layout).expect("layout");
        let names = xkbcommon_dl::xkb_rule_names {
            rules: std::ptr::null(),
            model: std::ptr::null(),
            layout: layout.as_ptr(),
            variant: std::ptr::null(),
            options: std::ptr::null(),
        };
        unsafe {
            let keymap = (kb.lib.xkb_keymap_new_from_names)(
                kb.context.as_ptr(),
                &names,
                xkb_keymap_compile_flags::XKB_KEYMAP_COMPILE_NO_FLAGS,
            );
            assert!(!keymap.is_null());
            let text = (kb.lib.xkb_keymap_get_as_string)(
                keymap,
                xkb_keymap_format::XKB_KEYMAP_FORMAT_TEXT_V1,
            );
            assert!(!text.is_null());
            let bytes = std::ffi::CStr::from_ptr(text).to_bytes_with_nul().to_vec();
            libc_free(text as *mut std::ffi::c_void);
            (kb.lib.xkb_keymap_unref)(keymap);
            bytes
        }
    }

    unsafe extern "C" {
        #[link_name = "free"]
        fn libc_free(p: *mut std::ffi::c_void);
    }

    #[test]
    fn a_real_keymap_gives_text_modifiers_and_named_keys() {
        let mut kb = Keyboard::new().expect("libxkbcommon");
        assert!(kb.set_keymap(&compiled_keymap("us")));
        let a = kb.press(30).expect("a");
        assert_eq!(a.key, Key::Char('a'));
        assert_eq!(a.text.as_ref().map(Secret::expose), Some("a"));
        assert!(a.repeats);
        kb.update_modifiers(1, 0, 0, 0);
        assert!(kb.modifiers().shift);
        assert_eq!(
            kb.press(30)
                .and_then(|p| p.text)
                .as_ref()
                .map(Secret::expose),
            Some("A")
        );
        kb.update_modifiers(4, 0, 0, 0);
        assert!(kb.modifiers().ctrl);
        let ctrl_a = kb.press(30).expect("ctrl a");
        assert_eq!(ctrl_a.text, None);
        kb.update_modifiers(0, 0, 0, 0);
        assert_eq!(kb.press(28).map(|p| p.key), Some(Key::Enter));
        assert_eq!(kb.press(14).and_then(|p| p.text), None);
        assert_eq!(kb.key(15), Some(Key::Tab));
        assert!(kb.press(u32::MAX).is_none());
        assert!(!kb.set_keymap(b"xkb_keymap { garbage"));
        assert_eq!(kb.press(30).map(|p| p.key), Some(Key::Char('a')));
        assert!(kb.set_keymap(&compiled_keymap("lt")));
        assert_eq!(
            kb.press(3)
                .and_then(|p| p.text)
                .as_ref()
                .map(Secret::expose),
            Some("č")
        );
    }

    #[test]
    fn hostile_keymaps_are_refused_without_a_crash() {
        let Some(mut kb) = Keyboard::new() else {
            panic!("libxkbcommon is not installed on this machine");
        };
        assert!(!kb.set_keymap(b""));
        assert!(!kb.set_keymap(b"\0xkb_keymap {"));
        assert!(!kb.set_keymap(b"xkb_keymap { garbage"));
        assert!(!kb.set_keymap(&vec![b'{'; MAX_KEYMAP_BYTES + 1]));
        assert!(kb.press(30).is_none());
        assert_eq!(kb.modifiers(), Modifiers::default());
    }
}
