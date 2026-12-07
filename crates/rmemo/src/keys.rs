//! Slint のキーイベント (文字列と修飾キー) を `memo-core::keymap` の [`KeyInput`] にする。
//!
//! 変換の規則は `memo_core::keymap` のモジュール doc に従う。

use memo_core::keymap::{Key, KeyInput, NamedKey};
use slint::platform::Key as SKey;

fn is(c: char, k: SKey) -> bool {
    c == char::from(k)
}

/// 修飾キーそのものの文字か。
fn is_modifier(c: char) -> bool {
    [
        SKey::Control,
        SKey::ControlR,
        SKey::Alt,
        SKey::AltGr,
        SKey::Shift,
        SKey::ShiftR,
        SKey::Meta,
        SKey::MetaR,
        SKey::CapsLock,
    ]
    .into_iter()
    .any(|k| is(c, k))
}

fn named(c: char) -> Option<NamedKey> {
    let table = [
        (SKey::Backspace, NamedKey::BackSpace),
        (SKey::Tab, NamedKey::Tab),
        (SKey::Backtab, NamedKey::BackTab),
        (SKey::Return, NamedKey::Return),
        (SKey::Escape, NamedKey::Escape),
        (SKey::Delete, NamedKey::Delete),
        (SKey::PageUp, NamedKey::PageUp),
        (SKey::PageDown, NamedKey::PageDown),
        (SKey::Home, NamedKey::Home),
        (SKey::End, NamedKey::End),
        (SKey::Insert, NamedKey::Insert),
        (SKey::LeftArrow, NamedKey::Left),
        (SKey::RightArrow, NamedKey::Right),
        (SKey::UpArrow, NamedKey::Up),
        (SKey::DownArrow, NamedKey::Down),
        (SKey::F1, NamedKey::F(1)),
        (SKey::F2, NamedKey::F(2)),
        (SKey::F3, NamedKey::F(3)),
        (SKey::F4, NamedKey::F(4)),
        (SKey::F5, NamedKey::F(5)),
        (SKey::F6, NamedKey::F(6)),
        (SKey::F7, NamedKey::F(7)),
        (SKey::F8, NamedKey::F(8)),
        (SKey::F9, NamedKey::F(9)),
        (SKey::F10, NamedKey::F(10)),
        (SKey::F11, NamedKey::F(11)),
        (SKey::F12, NamedKey::F(12)),
        (SKey::F13, NamedKey::F(13)),
        (SKey::F14, NamedKey::F(14)),
        (SKey::F15, NamedKey::F(15)),
        (SKey::F16, NamedKey::F(16)),
        (SKey::F17, NamedKey::F(17)),
        (SKey::F18, NamedKey::F(18)),
        (SKey::F19, NamedKey::F(19)),
        (SKey::F20, NamedKey::F(20)),
        (SKey::F21, NamedKey::F(21)),
        (SKey::F22, NamedKey::F(22)),
        (SKey::F23, NamedKey::F(23)),
        (SKey::F24, NamedKey::F(24)),
    ];
    table.into_iter().find(|(k, _)| is(c, *k)).map(|(_, n)| n)
}

/// Slint のキーイベントから [`KeyInput`] を作る。扱わないキー (Slint の私用領域の未知のキーなど) は `None`。
///
/// - 文字キーは `text` の文字をそのまま使う (Shift 反映済み)。Ctrl が付いて制御文字 (U+0001 など)
///   で届いたときは、対応する英字に直す。
/// - Backspace (`\u{8}`)、Tab (`\t`)、Return (`\n` / `\r`)、Escape (`\u{1b}`)、Delete (`\u{7f}`) は名前付きキー。
/// - 修飾キーだけの押下は `Key::Modifier`。
pub fn key_input(text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<KeyInput> {
    let mut chars = text.chars();
    let c = chars.next()?;
    let key = if is_modifier(c) {
        Key::Modifier
    } else if let Some(n) = named(c) {
        Key::Named(n)
    } else {
        match c {
            '\u{8}' => Key::Named(NamedKey::BackSpace),
            '\t' => Key::Named(NamedKey::Tab),
            '\n' | '\r' => Key::Named(NamedKey::Return),
            '\u{1b}' => Key::Named(NamedKey::Escape),
            '\u{7f}' => Key::Named(NamedKey::Delete),
            // Slint の特殊キー (U+0010..U+0019 の修飾キーなど) は上で処理済みなので、残りの制御文字だけ
            '\u{1}'..='\u{1a}' if ctrl => Key::Char((b'a' + (c as u8) - 1) as char),
            c if c.is_control() => return None,
            // Slint の私用領域 (未対応の特殊キー)
            '\u{f700}'..='\u{f8ff}' => return None,
            c => Key::Char(c),
        }
    };
    Some(KeyInput::new(key, ctrl, alt, shift))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ki(text: &str, ctrl: bool, alt: bool, shift: bool) -> Option<KeyInput> {
        key_input(text, ctrl, alt, shift)
    }

    #[test]
    fn chars_and_named() {
        assert_eq!(
            ki("a", false, false, false),
            Some(KeyInput::new(Key::Char('a'), false, false, false))
        );
        assert_eq!(
            ki(" ", true, false, false),
            Some(KeyInput::new(Key::Char(' '), true, false, false))
        );
        assert_eq!(
            ki("\n", false, false, false).map(|k| k.key),
            Some(Key::Named(NamedKey::Return))
        );
        assert_eq!(
            ki("\u{8}", false, false, false).map(|k| k.key),
            Some(Key::Named(NamedKey::BackSpace))
        );
        assert_eq!(
            ki(&char::from(SKey::Backtab).to_string(), false, false, true).map(|k| k.key),
            Some(Key::Named(NamedKey::BackTab))
        );
        assert_eq!(
            ki(&char::from(SKey::PageDown).to_string(), true, false, false).map(|k| k.key),
            Some(Key::Named(NamedKey::PageDown))
        );
        assert_eq!(
            ki(&char::from(SKey::F5).to_string(), false, false, false).map(|k| k.key),
            Some(Key::Named(NamedKey::F(5)))
        );
    }

    #[test]
    fn modifiers_and_control_chars() {
        for k in [
            SKey::Control,
            SKey::Shift,
            SKey::Alt,
            SKey::Meta,
            SKey::CapsLock,
        ] {
            assert_eq!(
                ki(&char::from(k).to_string(), false, false, false).map(|k| k.key),
                Some(Key::Modifier)
            );
        }
        // Ctrl 付きで制御文字として届いたキーは英字に直す
        assert_eq!(
            ki("\u{6}", true, false, false).map(|k| k.key),
            Some(Key::Char('f'))
        );
        assert_eq!(ki("", false, false, false), None);
        assert_eq!(ki("\u{0}", false, false, false), None);
    }

    /// winit は Ctrl 付きでも、論理キーの文字 (Linux は xkb のキーシム、Windows は Ctrl を除いた文字) を
    /// Slint に渡す。そのため C-h / C-i / C-m / C-[ は `h` / `i` / `m` / `[` + ctrl で届き、
    /// `\u{8}` などの制御文字になるのは本物の BackSpace / Tab / Return / Escape キーだけ。
    /// (Slint の `Key::Backspace` も `\u{8}` なので、制御文字を英字へ直すと C-BackSpace が C-h になってしまう。)
    #[test]
    fn ctrl_h_i_m_bracket_stay_letters_and_named_keys_stay_named() {
        use memo_core::keymap::normalize;
        let n = |t: &str| normalize(ki(t, true, false, false).unwrap());
        assert_eq!(n("h"), "C-h");
        assert_eq!(n("i"), "C-i");
        assert_eq!(n("m"), "C-m");
        assert_eq!(n("["), "C-[");
        assert_eq!(n("\u{8}"), "C-DEL");
        assert_eq!(n("\t"), "C-TAB");
        assert_eq!(n("\r"), "C-RET");
        assert_eq!(n("\u{1b}"), "C-ESC");
    }

    #[test]
    fn normalized_names() {
        use memo_core::keymap::normalize;
        let n = |t: &str, c, a, s| normalize(ki(t, c, a, s).unwrap());
        assert_eq!(n("x", true, false, false), "C-x");
        assert_eq!(n("w", false, true, false), "M-w");
        assert_eq!(n(" ", true, false, false), "C-SPC");
        assert_eq!(n("=", true, false, false), "C-+");
        assert_eq!(n("\t", true, false, false), "C-TAB");
        assert_eq!(n("あ", false, false, false), "あ");
    }
}
