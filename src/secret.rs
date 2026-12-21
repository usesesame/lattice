use zeroize::Zeroize;

#[derive(Default)]
pub struct Secret {
    text: String,
}

impl Secret {
    pub fn new() -> Secret {
        Secret::default()
    }

    pub fn with_capacity(capacity: usize) -> Secret {
        Secret {
            text: String::with_capacity(capacity),
        }
    }

    pub fn from_utf8(bytes: Vec<u8>) -> Option<Secret> {
        match String::from_utf8(bytes) {
            Ok(text) => Some(Secret { text }),
            Err(e) => {
                e.into_bytes().zeroize();
                None
            }
        }
    }

    pub fn expose(&self) -> &str {
        &self.text
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.text.capacity()
    }

    pub fn push_str(&mut self, more: &str) {
        let need = self.text.len().saturating_add(more.len());
        if need > self.text.capacity() {
            let mut grown = String::with_capacity(need.max(self.text.capacity().saturating_mul(2)));
            grown.push_str(&self.text);
            self.text.zeroize();
            self.text = grown;
        }
        self.text.push_str(more);
    }

    pub fn push(&mut self, c: char) {
        let mut buf = [0u8; 4];
        self.push_str(c.encode_utf8(&mut buf));
        buf.zeroize();
    }

    pub fn truncate(&mut self, at: usize) {
        if at >= self.text.len() {
            return;
        }
        let mut kept = String::with_capacity(at);
        kept.push_str(&self.text[..at]);
        self.text.zeroize();
        self.text = kept;
    }

    pub fn spliced(&self, from: usize, to: usize, with: &str) -> Secret {
        let mut out = Secret::with_capacity(self.text.len() - (to - from) + with.len());
        out.push_str(&self.text[..from]);
        out.push_str(with);
        out.push_str(&self.text[to..]);
        out
    }

    pub fn wipe(&mut self) {
        self.text.zeroize();
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn extend_wiped(bytes: &mut Vec<u8>, more: &[u8]) {
    let need = bytes.len().saturating_add(more.len());
    if need > bytes.capacity() {
        let mut grown = Vec::with_capacity(need.max(bytes.capacity().saturating_mul(2)));
        grown.extend_from_slice(bytes);
        bytes.zeroize();
        *bytes = grown;
    }
    bytes.extend_from_slice(more);
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.text.zeroize();
    }
}

impl Clone for Secret {
    fn clone(&self) -> Secret {
        Secret::from(self.expose())
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Secret) -> bool {
        self.text == other.text
    }
}

impl Eq for Secret {}

impl From<&str> for Secret {
    fn from(text: &str) -> Secret {
        let mut out = Secret::with_capacity(text.len());
        out.push_str(text);
        out
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Secret {
        Secret { text }
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growth_and_truncation_keep_the_text() {
        let mut s = Secret::from("ab");
        assert_eq!(s.capacity(), 2);
        s.push_str("cdef");
        s.push('g');
        assert_eq!(s.expose(), "abcdefg");
        s.truncate(3);
        assert_eq!((s.expose(), s.capacity()), ("abc", 3));
        s.truncate(9);
        assert_eq!(s.expose(), "abc");
        assert_eq!(s.spliced(1, 2, "XY").expose(), "aXYc");
        assert_eq!(s.spliced(1, 2, "XY").capacity(), 4);
        s.wipe();
        assert!(s.is_empty());
    }

    #[test]
    fn debug_never_shows_the_text() {
        let s = Secret::from("hunter2");
        assert_eq!(format!("{s:?}"), "Secret(..)");
        assert_eq!(format!("{:?}", Some(s)), "Some(Secret(..))");
    }

    #[test]
    fn invalid_utf8_is_refused() {
        assert!(Secret::from_utf8(vec![b'a', 0xff]).is_none());
        assert_eq!(Secret::from_utf8(b"ok".to_vec()).map(|s| s.len()), Some(2));
    }
}
