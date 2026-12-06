//! 単語・行の選択と、単語単位の移動 (ダブルクリック、トリプルクリック、Ctrl+左右)。
//! GUI に依存しない。位置は [`Editor`] と同じ文字の位置。

use crate::editor::Editor;

/// 文字の種類。同じ種類が続く範囲を 1 つの単語として扱う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Hiragana,
    Katakana,
    Han,
    /// 英数字と `_` (どの言語の文字でも、上の 3 つ以外の文字・数字)。
    Alnum,
    /// 句読点や記号。
    Other,
}

fn class(c: char) -> Class {
    match c {
        c if c.is_whitespace() => Class::Space,
        '\u{3040}'..='\u{309f}' => Class::Hiragana,
        '\u{30a0}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}' | '\u{31f0}'..='\u{31ff}' => {
            Class::Katakana
        }
        '\u{3005}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}' => Class::Han,
        c if c.is_alphanumeric() || c == '_' => Class::Alnum,
        _ => Class::Other,
    }
}

fn is_word(c: Class) -> bool {
    !matches!(c, Class::Space | Class::Other)
}

/// 長音符 `ー` は、前後の仮名と同じ単語にする。
fn joins(run: Class, c: char) -> bool {
    class(c) == run || (c == 'ー' && matches!(run, Class::Hiragana | Class::Katakana))
}

/// `at` の文字の「種類」。長音符 `ー` は、手前が仮名ならその仮名の種類 (ひらがなの後の `ー` は
/// ひらがなの単語に入る)。手前が仮名でなければ、`ー` 自身の種類 (カタカナ)。
fn run_of(ed: &Editor, at: usize) -> Class {
    let c = ed.rope().char(at);
    if c == 'ー' && at > 0 {
        let prev = class(ed.rope().char(at - 1));
        if matches!(prev, Class::Hiragana | Class::Katakana) {
            return prev;
        }
    }
    class(c)
}

/// `pos` の位置にある単語の範囲 (ダブルクリック)。空白や記号は、同じ種類が続く範囲。
/// 本文の末尾なら直前の文字を見る。改行の上や空の本文では空の範囲。
pub fn word_range(ed: &Editor, pos: usize) -> (usize, usize) {
    let len = ed.len();
    if len == 0 {
        return (0, 0);
    }
    let pos = pos.min(len);
    let at = if pos < len && ed.rope().char(pos) != '\n' {
        pos
    } else if pos > 0 && ed.rope().char(pos - 1) != '\n' {
        pos - 1
    } else {
        return (pos, pos);
    };
    let run = run_of(ed, at);
    let (mut s, mut e) = (at, at + 1);
    while s > 0 {
        let c = ed.rope().char(s - 1);
        // 長音符は、前の文字が同じ種類のときだけ (前の単語の末尾の長音符を取り込まない)
        let ok = if c == 'ー' {
            s >= 2 && class(ed.rope().char(s - 2)) == run
        } else {
            class(c) == run
        };
        if c == '\n' || !ok {
            break;
        }
        s -= 1;
    }
    while e < len {
        let c = ed.rope().char(e);
        if c == '\n' || !joins(run, c) {
            break;
        }
        e += 1;
    }
    (s, e)
}

/// `pos` のある論理行の範囲 (トリプルクリック)。改行も含める (最後の行は本文の末尾まで)。
pub fn line_range(ed: &Editor, pos: usize) -> (usize, usize) {
    let line = ed.line_of(pos);
    let s = ed.line_start(line);
    let e = if line + 1 < ed.line_count() {
        ed.line_start(line + 1)
    } else {
        ed.len()
    };
    (s, e)
}

/// 次の単語の末尾 (Ctrl+右)。単語でない文字を飛ばしてから、単語の終わりまで。
pub fn word_end(ed: &Editor, pos: usize) -> usize {
    let len = ed.len();
    let mut p = pos.min(len);
    while p < len && !is_word(class(ed.rope().char(p))) {
        p += 1;
    }
    if p >= len {
        return len;
    }
    let run = run_of(ed, p);
    while p < len && joins(run, ed.rope().char(p)) {
        p += 1;
    }
    p
}

/// 前の単語の先頭 (Ctrl+左)。
pub fn word_start(ed: &Editor, pos: usize) -> usize {
    let mut p = pos.min(ed.len());
    while p > 0 && !is_word(class(ed.rope().char(p - 1))) {
        p -= 1;
    }
    if p == 0 {
        return 0;
    }
    let run = run_of(ed, p - 1);
    while p > 0 && joins(run, ed.rope().char(p - 1)) {
        p -= 1;
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Editor {
        Editor::with_text(s)
    }

    #[test]
    fn word_range_ascii_and_space() {
        let e = d("foo bar_1 baz");
        assert_eq!(word_range(&e, 1), (0, 3));
        assert_eq!(word_range(&e, 3), (3, 4)); // 空白
        assert_eq!(word_range(&e, 5), (4, 9));
        assert_eq!(word_range(&e, 13), (10, 13)); // 末尾は直前の文字
    }

    #[test]
    fn word_range_japanese() {
        let e = d("これは漢字カタカナーひらがな。");
        assert_eq!(word_range(&e, 0), (0, 3)); // これは
        assert_eq!(word_range(&e, 4), (3, 5)); // 漢字
        assert_eq!(word_range(&e, 6), (5, 10)); // カタカナー
        assert_eq!(word_range(&e, 11), (10, 14)); // ひらがな
        assert_eq!(word_range(&e, 14), (14, 15)); // 。
    }

    #[test]
    fn word_range_long_vowel_mark_after_hiragana() {
        // ひらがなの後の ー をダブルクリックしても、ひらがなの単語全体
        let e = d("あいうーえお。");
        for pos in 0..6 {
            assert_eq!(word_range(&e, pos), (0, 6), "pos {pos}");
        }
        // 手前が仮名でなければ ー 自身の種類 (カタカナ)
        let e = d("漢ーカ");
        assert_eq!(word_range(&e, 1), (1, 3));
        // Ctrl+左 / Ctrl+右 も同じ
        let e = d("あいうー え");
        assert_eq!(word_start(&e, 4), 0);
        assert_eq!(word_end(&e, 3), 4);
    }

    #[test]
    fn word_range_newline_and_empty() {
        let e = d("ab\n\ncd");
        assert_eq!(word_range(&e, 2), (0, 2)); // 改行の上は直前の単語
        assert_eq!(word_range(&e, 3), (3, 3)); // 空行
        assert_eq!(word_range(&d(""), 0), (0, 0));
    }

    #[test]
    fn line_range_includes_newline() {
        let e = d("ab\ncd\nef");
        assert_eq!(line_range(&e, 1), (0, 3));
        assert_eq!(line_range(&e, 4), (3, 6));
        assert_eq!(line_range(&e, 7), (6, 8));
    }

    #[test]
    fn word_moves() {
        let e = d("foo, bar  baz");
        assert_eq!(word_end(&e, 0), 3);
        assert_eq!(word_end(&e, 3), 8);
        assert_eq!(word_end(&e, 13), 13);
        assert_eq!(word_start(&e, 13), 10);
        assert_eq!(word_start(&e, 10), 5);
        assert_eq!(word_start(&e, 5), 0);
        assert_eq!(word_start(&e, 0), 0);
    }
}
