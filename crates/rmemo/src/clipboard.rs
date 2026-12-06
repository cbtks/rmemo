//! クリップボード (arboard)。
//!
//! - Wayland (data-control) と X11 では、`arboard::Clipboard` を作った側が内容を配る。
//!   インスタンスを捨てると貼り付けられなくなるので、アプリが終わるまで [`Clipboard`] を持ち続ける。
//! - Windows では、書くときに LF を CRLF にし、読むときに CRLF を LF に戻す (Windows の慣習)。
//!   Ubuntu はそのまま。変換は [`encode`] / [`decode`] で、どちらの OS の動きも Linux 上で試せる。
//! - テストでは、実際のクリップボードに触れない [`Clipboard::memory`] を使う。

use std::borrow::Cow;

use memo_core::osdep::Os;

/// クリップボードに書く文字列。Windows は LF を CRLF にする (すでに CRLF のものは崩さない)。
pub fn encode(text: &str, os: Os) -> Cow<'_, str> {
    match os {
        Os::Windows if text.contains('\n') => {
            Cow::Owned(text.replace("\r\n", "\n").replace('\n', "\r\n"))
        }
        _ => Cow::Borrowed(text),
    }
}

/// クリップボードから読んだ文字列。Windows は CRLF を LF に戻す。
pub fn decode(text: &str, os: Os) -> Cow<'_, str> {
    match os {
        Os::Windows if text.contains("\r\n") => Cow::Owned(text.replace("\r\n", "\n")),
        _ => Cow::Borrowed(text),
    }
}

enum Backend {
    System(Box<arboard::Clipboard>),
    /// 作れなかった (表示先が無いなど)。理由を持つ。
    Unavailable(String),
    /// テスト用。
    #[cfg(test)]
    Memory(Option<String>),
}

pub struct Clipboard {
    backend: Backend,
    os: Os,
}

impl Clipboard {
    /// 実際のクリップボード。作れなければ、使うたびにエラーを返す。
    pub fn system() -> Self {
        let backend = match arboard::Clipboard::new() {
            Ok(c) => Backend::System(Box::new(c)),
            Err(e) => Backend::Unavailable(e.to_string()),
        };
        Clipboard {
            backend,
            os: Os::current(),
        }
    }

    /// 実際のクリップボードに触れない、メモリ上のクリップボード (テスト用)。
    #[cfg(test)]
    pub fn memory(os: Os) -> Self {
        Clipboard {
            backend: Backend::Memory(None),
            os,
        }
    }

    /// 文字列を書く。
    pub fn set_text(&mut self, text: &str) -> Result<(), String> {
        let text = encode(text, self.os);
        match &mut self.backend {
            Backend::System(c) => c.set_text(text.into_owned()).map_err(|e| e.to_string()),
            Backend::Unavailable(e) => Err(e.clone()),
            #[cfg(test)]
            Backend::Memory(m) => {
                *m = Some(text.into_owned());
                Ok(())
            }
        }
    }

    /// 文字列を読む。空・文字列でない内容は `Ok(None)`。
    pub fn get_text(&mut self) -> Result<Option<String>, String> {
        let raw = match &mut self.backend {
            Backend::System(c) => match c.get_text() {
                Ok(t) => Some(t),
                Err(arboard::Error::ContentNotAvailable) => None,
                Err(e) => return Err(e.to_string()),
            },
            Backend::Unavailable(e) => return Err(e.clone()),
            #[cfg(test)]
            Backend::Memory(m) => m.clone(),
        };
        Ok(raw
            .map(|t| decode(&t, self.os).into_owned())
            .filter(|t| !t.is_empty()))
    }

    /// テスト用: 書かれた生の内容 (変換後)。
    #[cfg(test)]
    pub fn raw(&self) -> Option<String> {
        match &self.backend {
            Backend::Memory(m) => m.clone(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_converts_newlines() {
        assert_eq!(encode("a\nb\n", Os::Windows), "a\r\nb\r\n");
        assert_eq!(encode("a\r\nb", Os::Windows), "a\r\nb");
        assert_eq!(decode("a\r\nb\r\n", Os::Windows), "a\nb\n");
        assert_eq!(decode("a\nb", Os::Windows), "a\nb");
    }

    #[test]
    fn linux_keeps_newlines() {
        assert_eq!(encode("a\nb", Os::Linux), "a\nb");
        assert_eq!(decode("a\r\nb", Os::Linux), "a\r\nb");
    }

    #[test]
    fn memory_roundtrip() {
        let mut c = Clipboard::memory(Os::Windows);
        assert_eq!(c.get_text(), Ok(None));
        c.set_text("x\ny").unwrap();
        assert_eq!(c.raw().as_deref(), Some("x\r\ny"));
        assert_eq!(c.get_text(), Ok(Some("x\ny".to_string())));
        c.set_text("").unwrap();
        assert_eq!(c.get_text(), Ok(None));
    }
}
