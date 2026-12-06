//! 折り返しと表示行 (折り返した後の 1 行)、表示行を単位にした移動とスクロール。
//!
//! GUI に依存しない。文字の幅は呼び出し側が `FnMut(char) -> f32` で渡す (UI は Slint の `Text` で
//! 測った値、テストは固定の値)。位置はすべて [`Editor`] と同じ文字 (Unicode スカラ値) の位置で、
//! 行内の位置は「桁」(行頭からの文字数) と呼ぶ。
//!
//! # 折り返しの規則
//!
//! 1. 改行できる位置は UAX #14 (`unicode-linebreak`) の「改行してよい位置」から選ぶ。
//!    英単語は途中で切らず、日本語は文字の間で切れる。
//! 2. 禁則処理 (日本語)。次の表で、UAX #14 の結果から位置を取り除く。
//!    - [`NO_LINE_START`] (行頭禁止): `、。」）ぁっー` など。これらの文字の前では改行しない。
//!    - [`NO_LINE_END`] (行末禁止): `「（` など。これらの文字の後では改行しない。
//! 3. 行の幅に収まる位置まで貪欲に詰める。単語 1 つが行の幅を超えるときは、文字の単位で切る。
//!    このときも、行頭禁止と行末禁止の文字を避けて、切る位置を最大 3 文字手前に戻す
//!    (ぶら下げはしない)。
//! 4. 行末の半角空白と TAB は、行の幅を超えても次の行に送らない (ぶら下げる)。
//! 5. TAB は表示行の左端から数えた `tab_px` の倍数の位置まで進む (`Editor::tab_width` = 8 桁分)。
//!
//! 折り返しは論理行ごとに [`Layout`] がキャッシュする。キャッシュは行の番号と本文のハッシュで引くので、
//! 編集した行 (と、行番号がずれた行) だけが計算し直しになる。非常に長い 1 行 (数十万字) は
//! 1 回の計算に数十 ms かかる (最適化していない)。折り返しなしのときは表示行 = 論理行。

use std::collections::HashMap;
use std::rc::Rc;

use crate::editor::Editor;

/// 行頭禁止の文字 (日本語の禁則処理)。句読点、閉じ括弧、小書きの仮名、長音符、繰り返し記号など。
pub const NO_LINE_START: &str = "、。，．・：；？！゛゜ヽヾゝゞ々ー）〕］｝〉》」』】〙〗｠»ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶ゠‐–〜～…‥";

/// 行末禁止の文字 (日本語の禁則処理)。開き括弧など。
pub const NO_LINE_END: &str = "（〔［｛〈《「『【〘〖｟«";

pub fn is_no_line_start(c: char) -> bool {
    NO_LINE_START.contains(c)
}

pub fn is_no_line_end(c: char) -> bool {
    NO_LINE_END.contains(c)
}

/// 折り返しの条件。`max_w` が有限でなければ (折り返しなし)、どの論理行も 1 つの表示行。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WrapOpts {
    /// 表示行の最大の幅。`f32::INFINITY` は折り返しなし。
    pub max_w: f32,
    /// TAB 1 つぶんの幅 (タブ位置の間隔)。
    pub tab_px: f32,
}

impl WrapOpts {
    /// 折り返しなし。
    pub fn no_wrap(tab_px: f32) -> Self {
        WrapOpts {
            max_w: f32::INFINITY,
            tab_px,
        }
    }

    pub fn wraps(&self) -> bool {
        self.max_w.is_finite()
    }
}

impl Default for WrapOpts {
    fn default() -> Self {
        WrapOpts::no_wrap(0.0)
    }
}

/// 表示する文字。制御文字 (TAB 以外) は代替の文字 U+FFFD で表す。
pub fn display_char(c: char) -> char {
    if (c < ' ' && c != '\t') || c == '\u{7f}' {
        '\u{fffd}'
    } else {
        c
    }
}

type Width<'a> = &'a mut dyn FnMut(char) -> f32;

/// TAB の送り幅。行頭から数えた x の次のタブ位置まで、空白の幅の整数倍で進む
/// (描くときは TAB を空白に置き換えるので、描いた幅と一致する)。
fn tab_advance(x: f32, tab_px: f32, w: Width) -> f32 {
    let sp = w(' ').max(0.01);
    let r = x % tab_px;
    let rest = if r < 1e-3 { tab_px } else { tab_px - r };
    (rest / sp - 1e-3).ceil().max(1.0) * sp
}

/// 文字の送り幅。TAB は行頭から数えた x の次のタブ位置まで。
fn advance(c: char, x: f32, tab_px: f32, w: Width) -> f32 {
    if c == '\t' {
        if tab_px > 0.0 {
            tab_advance(x, tab_px, w)
        } else {
            w(' ')
        }
    } else {
        w(display_char(c))
    }
}

/// 位置 `i` の前で改行してよいか (`result[i]`)。長さは `chars.len() + 1`。
fn break_allowed(chars: &[char]) -> Vec<bool> {
    let n = chars.len();
    let mut allowed = vec![false; n + 1];
    let s: String = chars.iter().collect();
    let (mut ci, mut bpos) = (0usize, 0usize);
    for (b, _) in unicode_linebreak::linebreaks(&s) {
        while bpos < b && ci < n {
            bpos += chars[ci].len_utf8();
            ci += 1;
        }
        allowed[ci] = true;
    }
    allowed[0] = false;
    allowed[n] = false;
    for i in 1..n {
        if allowed[i] && (is_no_line_start(chars[i]) || is_no_line_end(chars[i - 1])) {
            allowed[i] = false;
        }
    }
    allowed
}

/// 1 つの論理行 `chars` を表示行に分ける。各表示行の先頭の桁を返す (先頭は必ず 0)。
pub fn wrap_chars(chars: &[char], opts: WrapOpts, w: Width) -> Vec<usize> {
    let mut starts = vec![0];
    let n = chars.len();
    if !opts.wraps() || n < 2 {
        return starts;
    }
    let allowed = break_allowed(chars);
    let (mut row_start, mut x) = (0usize, 0f32);
    let mut last_ok: Option<usize> = None;
    let mut i = 0;
    while i < n {
        if allowed[i] && i > row_start {
            last_ok = Some(i);
        }
        let c = chars[i];
        let adv = advance(c, x, opts.tab_px, w);
        let hang = c == ' ' || c == '\t';
        if !hang && x + adv > opts.max_w && i > row_start {
            let mut b = match last_ok {
                Some(b) if b > row_start => b,
                _ => {
                    // 文字の単位で切る。行頭禁止・行末禁止を避けて手前に戻す (最大 3 文字)。
                    let mut b = i;
                    let mut back = 0;
                    while back < 3
                        && b > row_start + 1
                        && (is_no_line_start(chars[b]) || is_no_line_end(chars[b - 1]))
                    {
                        b -= 1;
                        back += 1;
                    }
                    b
                }
            };
            if b <= row_start {
                b = i;
            }
            starts.push(b);
            row_start = b;
            last_ok = None;
            x = 0.0;
            for &cc in &chars[b..i] {
                x += advance(cc, x, opts.tab_px, w);
            }
            // 戻した分で、この文字がまた入らないことがあるので、同じ文字をもう一度見る。
            continue;
        }
        x += adv;
        i += 1;
    }
    starts
}

/// 文字の並び (表示行 1 つぶん) の幅。変換中の文字を差し込んだ行など、本文にない文字列用。
pub fn chars_width(chars: &[char], opts: WrapOpts, w: Width) -> f32 {
    let mut x = 0.0;
    for &c in chars {
        x += advance(c, x, opts.tab_px, w);
    }
    x
}

/// 文字の並び (表示行 1 つぶん) を描く文字列にする。TAB は空白、制御文字は代替文字。
pub fn chars_text(chars: &[char], opts: WrapOpts, w: Width) -> String {
    let sp = w(' ').max(0.01);
    let mut out = String::with_capacity(chars.len());
    let mut x = 0.0;
    for &c in chars {
        let adv = advance(c, x, opts.tab_px, w);
        if c == '\t' {
            out.extend(std::iter::repeat_n(
                ' ',
                (adv / sp).round().max(1.0) as usize,
            ));
        } else {
            out.push(display_char(c));
        }
        x += adv;
    }
    out
}

/// 長い表示行で、画面の外の文字を省くときの余白 (px)。
const CLIP_MARGIN: f32 = 200.0;
/// 表示行がこの文字数を超えると、`row_text` は画面の外の文字を省く。
const CLIP_MIN_CHARS: usize = 2000;

/// 描くための表示行の文字列。
#[derive(Debug, Clone, PartialEq)]
pub struct RowText {
    /// 描く文字列 (TAB は空白、制御文字は代替文字に置き換えてある)。
    pub text: String,
    /// 表示行の左端から、`text` の先頭までの幅。
    pub x_off: f32,
    /// `text` の先頭の文字の位置。
    pub from: usize,
}

/// 表示行 1 つの範囲 (本文全体での文字の位置)。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSpan {
    /// 論理行 (0 起点)。
    pub line: usize,
    /// 論理行の中での表示行の番号 (0 起点)。
    pub index: usize,
    /// 表示行の先頭の位置。
    pub start: usize,
    /// 表示行の末尾 (この位置の文字は含まない)。論理行の最後の表示行では、改行の手前。
    pub end: usize,
    /// 論理行の最初の表示行か。
    pub first: bool,
    /// 論理行の最後の表示行か。
    pub last: bool,
}

/// 表示行の先頭を指す位置 (一番上に出す表示行)。順序は (論理行, 表示行の番号)。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Scroll {
    pub line: usize,
    pub row: usize,
}

struct Entry {
    key: u64,
    starts: Rc<Vec<usize>>,
}

/// 折り返しのキャッシュと、表示行を単位にした操作。
pub struct Layout {
    opts: WrapOpts,
    cache: HashMap<usize, Entry>,
    single: Rc<Vec<usize>>,
}

/// キャッシュする行数の上限。超えたら捨てる。
const CACHE_LIMIT: usize = 20_000;

impl Default for Layout {
    fn default() -> Self {
        Layout::new()
    }
}

impl Layout {
    pub fn new() -> Self {
        Layout {
            opts: WrapOpts::default(),
            cache: HashMap::new(),
            single: Rc::new(vec![0]),
        }
    }

    pub fn opts(&self) -> WrapOpts {
        self.opts
    }

    /// 折り返しの条件を変える。変わったらキャッシュを捨てる。
    pub fn set_opts(&mut self, opts: WrapOpts) {
        if self.opts != opts {
            self.opts = opts;
            self.cache.clear();
        }
    }

    /// キャッシュを捨てる (フォントやズームが変わったとき)。
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// キャッシュしている行の数 (テスト用)。
    pub fn cached_lines(&self) -> usize {
        self.cache.len()
    }

    fn line_chars(ed: &Editor, line: usize) -> Vec<char> {
        let (s, e) = (ed.line_start(line), ed.line_end(line));
        ed.rope().slice(s..e).chars().collect()
    }

    fn line_key(ed: &Editor, line: usize) -> u64 {
        let (s, e) = (ed.line_start(line), ed.line_end(line));
        let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ (e - s) as u64;
        for c in ed.rope().slice(s..e).chars() {
            h = (h ^ c as u64).wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    /// 論理行 `line` の、表示行の先頭の桁の一覧 (先頭は 0)。
    pub fn row_starts(&mut self, ed: &Editor, line: usize, w: Width) -> Rc<Vec<usize>> {
        if !self.opts.wraps() {
            return self.single.clone();
        }
        let key = Self::line_key(ed, line);
        if let Some(e) = self.cache.get(&line)
            && e.key == key
        {
            return e.starts.clone();
        }
        let chars = Self::line_chars(ed, line);
        let starts = Rc::new(wrap_chars(&chars, self.opts, w));
        if self.cache.len() >= CACHE_LIMIT {
            self.cache.clear();
        }
        self.cache.insert(
            line,
            Entry {
                key,
                starts: starts.clone(),
            },
        );
        starts
    }

    /// 論理行の `index` 番目の表示行。
    pub fn span(&mut self, ed: &Editor, line: usize, index: usize, w: Width) -> RowSpan {
        let starts = self.row_starts(ed, line, w);
        Self::span_of(ed, line, &starts, index)
    }

    fn span_of(ed: &Editor, line: usize, starts: &[usize], index: usize) -> RowSpan {
        let ls = ed.line_start(line);
        let index = index.min(starts.len() - 1);
        let end = if index + 1 < starts.len() {
            ls + starts[index + 1]
        } else {
            ed.line_end(line)
        };
        RowSpan {
            line,
            index,
            start: ls + starts[index],
            end,
            first: index == 0,
            last: index + 1 == starts.len(),
        }
    }

    /// 位置 `pos` を含む表示行。折り返しの位置ちょうどは次の表示行の先頭。
    pub fn locate(&mut self, ed: &Editor, pos: usize, w: Width) -> RowSpan {
        let line = ed.line_of(pos);
        let starts = self.row_starts(ed, line, w);
        let col = pos.min(ed.len()) - ed.line_start(line);
        let index = starts.partition_point(|&s| s <= col).saturating_sub(1);
        Self::span_of(ed, line, &starts, index)
    }

    /// 表示行の左端から位置 `pos` までの幅。
    pub fn x_of(&self, ed: &Editor, span: &RowSpan, pos: usize, w: Width) -> f32 {
        let tab = self.opts.tab_px;
        let pos = pos.clamp(span.start, span.end);
        let mut x = 0.0;
        for c in ed.rope().slice(span.start..pos).chars() {
            x += advance(c, x, tab, w);
        }
        x
    }

    /// 描くための表示行の文字列。`clip` は見える x の範囲 (表示行の左端から)。
    /// 行が長いとき (2000 文字より多い) だけ、範囲の外 (余白 200px を除く) の文字を省く。
    pub fn row_text(
        &self,
        ed: &Editor,
        span: &RowSpan,
        clip: Option<(f32, f32)>,
        w: Width,
    ) -> RowText {
        let tab = self.opts.tab_px;
        let clip = clip.filter(|_| span.end - span.start > CLIP_MIN_CHARS);
        let sp = w(' ').max(0.01);
        let mut out = String::new();
        let (mut x, mut x_off, mut from) = (0.0f32, 0.0f32, span.start);
        let mut p = span.start;
        for c in ed.rope().slice(span.start..span.end).chars() {
            let adv = advance(c, x, tab, w);
            if let Some((l, r)) = clip {
                if x > r + CLIP_MARGIN {
                    break;
                }
                if x + adv < l - CLIP_MARGIN {
                    x += adv;
                    p += 1;
                    continue;
                }
            }
            if out.is_empty() {
                x_off = x;
                from = p;
            }
            if c == '\t' {
                let n = (adv / sp).round().max(1.0) as usize;
                out.extend(std::iter::repeat_n(' ', n));
            } else {
                out.push(display_char(c));
            }
            x += adv;
            p += 1;
        }
        RowText {
            text: out,
            x_off,
            from,
        }
    }

    /// 表示行の中で、左端から `x` に一番近い文字の境界。折り返しで終わる行の末尾 (次の表示行の先頭と
    /// 同じ位置) は選ばない。
    pub fn pos_at_x(&self, ed: &Editor, span: &RowSpan, x: f32, w: Width) -> usize {
        self.pos_at_x_by(ed, span, x, w, true)
    }

    /// 表示行の x の位置にある文字 (その文字の箱が x を含む) の位置。ダブル / トリプルクリック用。
    /// 行の右端より右なら、行の末尾の位置 (`pos_at_x` と同じ)。
    pub fn char_at_x(&self, ed: &Editor, span: &RowSpan, x: f32, w: Width) -> usize {
        self.pos_at_x_by(ed, span, x, w, false)
    }

    fn pos_at_x_by(&self, ed: &Editor, span: &RowSpan, x: f32, w: Width, nearest: bool) -> usize {
        let tab = self.opts.tab_px;
        let max = if span.last || span.end <= span.start {
            span.end
        } else {
            span.end - 1
        };
        let (mut acc, mut p) = (0.0f32, span.start);
        for c in ed.rope().slice(span.start..max).chars() {
            let adv = advance(c, acc, tab, w);
            let limit = if nearest { acc + adv / 2.0 } else { acc + adv };
            if x < limit {
                return p;
            }
            acc += adv;
            p += 1;
        }
        max
    }

    /// 表示行を 1 つ上 / 下へ動く。`goal` は目標の x (連続して動くとき、最初の x を持ち回る)。
    /// 戻り値は (新しい位置, 目標の x)。先頭の行で上へ、最後の行で下へ動くと、バッファの端へ動く。
    pub fn move_vertical(
        &mut self,
        ed: &Editor,
        pos: usize,
        goal: Option<f32>,
        down: bool,
        w: Width,
    ) -> (usize, f32) {
        let span = self.locate(ed, pos, w);
        let gx = goal.unwrap_or_else(|| self.x_of(ed, &span, pos, w));
        let target = if down {
            if !span.last {
                Some(self.span(ed, span.line, span.index + 1, w))
            } else if span.line + 1 < ed.line_count() {
                Some(self.span(ed, span.line + 1, 0, w))
            } else {
                None
            }
        } else if span.index > 0 {
            Some(self.span(ed, span.line, span.index - 1, w))
        } else if span.line > 0 {
            let n = self.row_starts(ed, span.line - 1, w).len();
            Some(self.span(ed, span.line - 1, n - 1, w))
        } else {
            None
        };
        match target {
            Some(t) => (self.pos_at_x(ed, &t, gx, w), gx),
            None => (if down { ed.len() } else { 0 }, gx),
        }
    }

    /// `top` から `delta` 表示行ずらす (端で止まる)。
    pub fn step(&mut self, ed: &Editor, top: Scroll, delta: i64, w: Width) -> Scroll {
        let (mut line, mut row) = (top.line.min(ed.line_count() - 1), top.row);
        let mut n = self.row_starts(ed, line, w).len();
        row = row.min(n - 1);
        if delta >= 0 {
            for _ in 0..delta {
                if row + 1 < n {
                    row += 1;
                } else if line + 1 < ed.line_count() {
                    line += 1;
                    row = 0;
                    n = self.row_starts(ed, line, w).len();
                } else {
                    break;
                }
            }
        } else {
            for _ in 0..-delta {
                if row > 0 {
                    row -= 1;
                } else if line > 0 {
                    line -= 1;
                    n = self.row_starts(ed, line, w).len();
                    row = n - 1;
                } else {
                    break;
                }
            }
        }
        Scroll { line, row }
    }

    /// 一番上に出せる表示行の最大 (最後の表示行が一番下に来る位置)。本文が短ければ先頭。
    pub fn clamp_top(&mut self, ed: &Editor, top: Scroll, nrows: usize, w: Width) -> Scroll {
        let last_line = ed.line_count() - 1;
        let n = self.row_starts(ed, last_line, w).len();
        let last = Scroll {
            line: last_line,
            row: n - 1,
        };
        let max_top = self.step(ed, last, -(nrows.max(1) as i64 - 1), w);
        let top = Scroll {
            line: top.line.min(last_line),
            row: top.row,
        };
        top.min(max_top)
    }

    /// 位置 `pos` が見えるように `top` を直す。近ければ最小限だけ動かし、遠ければ中央に置く。
    pub fn ensure_visible(
        &mut self,
        ed: &Editor,
        top: Scroll,
        pos: usize,
        nrows: usize,
        w: Width,
    ) -> Scroll {
        let nrows = nrows.max(1);
        let span = self.locate(ed, pos, w);
        let cur = Scroll {
            line: span.line,
            row: span.index,
        };
        let center = |s: &mut Self, w: Width| s.step(ed, cur, -(nrows as i64 / 2), w);
        if cur < top {
            let back = self.step(ed, cur, nrows as i64 - 1, w);
            // cur から nrows - 1 行下が top 以上なら、cur が先頭の位置で足りる。
            return if back >= top { cur } else { center(self, w) };
        }
        // top から cur までの表示行数を、nrows * 2 まで数える。
        let limit = nrows * 2;
        let mut s = top;
        let mut idx = 0usize;
        while s < cur && idx <= limit {
            let next = self.step(ed, s, 1, w);
            if next == s {
                break;
            }
            s = next;
            idx += 1;
        }
        if s < cur {
            return center(self, w);
        }
        if idx < nrows {
            top
        } else {
            self.step(ed, cur, -(nrows as i64 - 1), w)
        }
    }

    /// `top` から `nrows` 行ぶんの表示行 (本文の最後まで)。
    pub fn visible(&mut self, ed: &Editor, top: Scroll, nrows: usize, w: Width) -> Vec<RowSpan> {
        let mut out = Vec::with_capacity(nrows);
        let mut line = top.line.min(ed.line_count() - 1);
        let mut index = top.row;
        while out.len() < nrows && line < ed.line_count() {
            let starts = self.row_starts(ed, line, w);
            while index < starts.len() && out.len() < nrows {
                out.push(Self::span_of(ed, line, &starts, index));
                index += 1;
            }
            line += 1;
            index = 0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 半角 (ASCII) は 1、それ以外は 2 の幅。
    fn w(c: char) -> f32 {
        if c.is_ascii() { 1.0 } else { 2.0 }
    }

    fn opts(max_w: f32) -> WrapOpts {
        WrapOpts { max_w, tab_px: 8.0 }
    }

    fn rows(s: &str, max_w: f32) -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        let starts = wrap_chars(&chars, opts(max_w), &mut w);
        let mut out = vec![];
        for (i, &a) in starts.iter().enumerate() {
            let b = starts.get(i + 1).copied().unwrap_or(chars.len());
            out.push(chars[a..b].iter().collect());
        }
        out
    }

    #[test]
    fn no_wrap_is_single_row() {
        let chars: Vec<char> = "abc def".chars().collect();
        assert_eq!(wrap_chars(&chars, WrapOpts::no_wrap(8.0), &mut w), vec![0]);
        assert_eq!(wrap_chars(&[], opts(5.0), &mut w), vec![0]);
    }

    #[test]
    fn breaks_at_word_boundaries() {
        assert_eq!(rows("hello world foo", 8.0), ["hello ", "world ", "foo"]);
        assert_eq!(rows("hello world", 11.0), ["hello world"]);
    }

    #[test]
    fn long_word_is_split_by_char() {
        assert_eq!(rows("abcdefghij", 4.0), ["abcd", "efgh", "ij"]);
    }

    #[test]
    fn trailing_spaces_hang() {
        // 末尾の空白は幅を超えても次の行に送らない。
        assert_eq!(rows("abcd    efgh", 4.0), ["abcd    ", "efgh"]);
    }

    #[test]
    fn japanese_breaks_between_chars() {
        assert_eq!(rows("あいうえおかき", 6.0), ["あいう", "えおか", "き"]);
    }

    #[test]
    fn kinsoku_no_line_start() {
        // 「。」は行頭に来ない (UAX #14 と禁則の表)。
        let r = rows("あいうえ。おか", 8.0);
        assert!(r.iter().all(|s| !s.starts_with('。')), "{r:?}");
        let r = rows("あいうえー", 8.0);
        assert!(r.iter().all(|s| !s.starts_with('ー')), "{r:?}");
        // 小書きの仮名と閉じ括弧
        let r = rows("あいうぁえ」お", 6.0);
        assert!(
            r.iter()
                .all(|s| !s.starts_with('ぁ') && !s.starts_with('」')),
            "{r:?}"
        );
    }

    #[test]
    fn kinsoku_no_line_end() {
        let r = rows("あいうえ「おか", 10.0);
        assert!(r.iter().all(|s| !s.ends_with('「')), "{r:?}");
    }

    #[test]
    fn forced_split_avoids_kinsoku() {
        // 区切りの無い長い列 (ASCII の連続) でも、行頭禁止の文字が先頭に来ない。
        let chars: Vec<char> = "aaaaaaaaaaー".chars().collect();
        let starts = wrap_chars(&chars, opts(10.0), &mut w);
        for &s in &starts {
            assert_ne!(chars.get(s), Some(&'ー'), "{starts:?}");
        }
    }

    #[test]
    fn tab_stops() {
        // tab_px = 8: "ab" の後の TAB は 8 まで (幅 6)、次の文字は x=8。
        let chars: Vec<char> = "ab\tc".chars().collect();
        let tab = 8.0;
        let mut x = 0.0;
        let mut xs = vec![];
        for &c in &chars {
            xs.push(x);
            x += advance(c, x, tab, &mut w);
        }
        assert_eq!(xs, [0.0, 1.0, 2.0, 8.0]);
        assert_eq!(x, 9.0);
        // 8 の倍数ちょうどの位置の TAB は 8 進む。
        assert_eq!(advance('\t', 8.0, 8.0, &mut w), 8.0);
    }

    #[test]
    fn tab_in_wrap() {
        // TAB の後は改行してよい (UAX #14)。"abc" の後の TAB は x=8 まで進み、
        // 続く単語 (7 文字) は入らないので次の行へ。
        assert_eq!(rows("abc\tdefghij", 10.0), ["abc\t", "defghij"]);
        // 単語が収まる幅なら同じ行。
        assert_eq!(rows("abc\tde", 10.0), ["abc\tde"]);
    }

    fn doc(s: &str) -> Editor {
        Editor::with_text(s)
    }

    #[test]
    fn locate_and_x() {
        let ed = doc("hello world foo\nbar");
        let mut l = Layout::new();
        l.set_opts(opts(8.0));
        let sp = l.locate(&ed, 0, &mut w);
        assert_eq!((sp.line, sp.index, sp.start, sp.end), (0, 0, 0, 6));
        // 折り返しの位置ちょうどは次の表示行の先頭。
        let sp = l.locate(&ed, 6, &mut w);
        assert_eq!((sp.index, sp.start, sp.end), (1, 6, 12));
        assert_eq!(l.x_of(&ed, &sp, 9, &mut w), 3.0);
        // 論理行の末尾は最後の表示行。
        let sp = l.locate(&ed, 15, &mut w);
        assert_eq!((sp.index, sp.last, sp.end), (2, true, 15));
        let sp = l.locate(&ed, 19, &mut w);
        assert_eq!((sp.line, sp.start, sp.end), (1, 16, 19));
    }

    #[test]
    fn pos_at_x_nearest_and_wrap_end() {
        let ed = doc("hello world foo");
        let mut l = Layout::new();
        l.set_opts(opts(8.0));
        let sp = l.span(&ed, 0, 0, &mut w);
        assert_eq!(l.pos_at_x(&ed, &sp, 0.4, &mut w), 0);
        assert_eq!(l.pos_at_x(&ed, &sp, 0.6, &mut w), 1);
        assert_eq!(l.pos_at_x(&ed, &sp, 100.0, &mut w), 5); // 折り返しの手前 (6 は次の行の先頭)
        let last = l.span(&ed, 0, 2, &mut w);
        assert_eq!(l.pos_at_x(&ed, &last, 100.0, &mut w), 15);
    }

    #[test]
    fn move_vertical_goal_x() {
        let ed = doc("abcdef\nab\nabcdef");
        let mut l = Layout::new();
        let (p, gx) = l.move_vertical(&ed, 5, None, true, &mut w);
        assert_eq!((p, gx), (9, 5.0)); // 2 行目は短いので行末
        let (p, gx) = l.move_vertical(&ed, p, Some(gx), true, &mut w);
        assert_eq!((p, gx), (15, 5.0)); // 目標の x が保たれる
        let (p, _) = l.move_vertical(&ed, p, Some(gx), false, &mut w);
        assert_eq!(p, 9);
        // 先頭の行で上へ → 先頭、最後の行で下へ → 末尾
        let (p, _) = l.move_vertical(&ed, 3, None, false, &mut w);
        assert_eq!(p, 0);
        let (p, _) = l.move_vertical(&ed, 12, None, true, &mut w);
        assert_eq!(p, ed.len());
    }

    #[test]
    fn move_vertical_wrapped_rows() {
        let ed = doc("hello world foo\nbar");
        let mut l = Layout::new();
        l.set_opts(opts(8.0));
        // 同じ論理行の次の表示行 ("world " の 'r' = 位置 9)
        let (p, _) = l.move_vertical(&ed, 3, None, true, &mut w);
        assert_eq!(p, 9);
        let (p, _) = l.move_vertical(&ed, p, None, false, &mut w);
        assert_eq!(p, 3);
        // 論理行の最後の表示行から次の論理行へ
        let (p, _) = l.move_vertical(&ed, 13, None, true, &mut w);
        assert_eq!(p, 17);
    }

    #[test]
    fn step_and_clamp() {
        let ed = doc("hello world foo\nbar\nbaz");
        let mut l = Layout::new();
        l.set_opts(opts(8.0));
        let t = l.step(&ed, Scroll::default(), 3, &mut w);
        assert_eq!(t, Scroll { line: 1, row: 0 });
        let t = l.step(&ed, t, -1, &mut w);
        assert_eq!(t, Scroll { line: 0, row: 2 });
        let t = l.step(&ed, t, 100, &mut w);
        assert_eq!(t, Scroll { line: 2, row: 0 });
        let t = l.step(&ed, t, -100, &mut w);
        assert_eq!(t, Scroll::default());
        // 全部で 5 表示行。nrows = 3 なら一番上は 3 行目まで。
        let c = l.clamp_top(&ed, Scroll { line: 2, row: 0 }, 3, &mut w);
        assert_eq!(c, Scroll { line: 0, row: 2 });
        let c = l.clamp_top(&ed, Scroll { line: 2, row: 0 }, 10, &mut w);
        assert_eq!(c, Scroll::default());
    }

    #[test]
    fn ensure_visible_minimal_and_far() {
        let text: String = (0..1000).map(|i| format!("line{i}\n")).collect();
        let ed = doc(&text);
        let mut l = Layout::new();
        let top = Scroll::default();
        // 見えているなら動かさない
        assert_eq!(
            l.ensure_visible(&ed, top, ed.line_start(5), 10, &mut w),
            top
        );
        // 1 行はみ出したら、その行が一番下に来る
        let t = l.ensure_visible(&ed, top, ed.line_start(10), 10, &mut w);
        assert_eq!(t, Scroll { line: 1, row: 0 });
        // 遠くなら中央
        let t = l.ensure_visible(&ed, top, ed.line_start(500), 10, &mut w);
        assert_eq!(t, Scroll { line: 495, row: 0 });
        // 上へ 1 行はみ出したら、その行が先頭
        let t = l.ensure_visible(
            &ed,
            Scroll { line: 20, row: 0 },
            ed.line_start(19),
            10,
            &mut w,
        );
        assert_eq!(t, Scroll { line: 19, row: 0 });
        let t = l.ensure_visible(
            &ed,
            Scroll { line: 500, row: 0 },
            ed.line_start(0),
            10,
            &mut w,
        );
        assert_eq!(t, Scroll { line: 0, row: 0 });
    }

    #[test]
    fn visible_rows() {
        let ed = doc("hello world foo\nbar");
        let mut l = Layout::new();
        l.set_opts(opts(8.0));
        let v = l.visible(&ed, Scroll { line: 0, row: 1 }, 10, &mut w);
        assert_eq!(v.len(), 3);
        assert_eq!(
            (v[0].start, v[0].end, v[0].first, v[0].last),
            (6, 12, false, false)
        );
        assert_eq!((v[2].line, v[2].start, v[2].end), (1, 16, 19));
        let v = l.visible(&ed, Scroll::default(), 2, &mut w);
        assert_eq!(v.len(), 2);
    }

    #[test]
    fn cache_invalidates_only_edited_lines() {
        let mut ed = doc("aaa bbb ccc\nsecond line here\nthird");
        let mut l = Layout::new();
        l.set_opts(opts(5.0));
        let calls = std::cell::Cell::new(0usize);
        let mut cw = |c: char| {
            calls.set(calls.get() + 1);
            w(c)
        };
        let a = l.row_starts(&ed, 0, &mut cw);
        let b = l.row_starts(&ed, 1, &mut cw);
        let first = calls.get();
        assert!(first > 0);
        // 同じ内容ならキャッシュから (幅の関数は呼ばれない)
        let a2 = l.row_starts(&ed, 0, &mut cw);
        assert_eq!(calls.get(), first);
        assert!(Rc::ptr_eq(&a, &a2));
        // 1 行目を編集 → 1 行目だけ計算し直し
        ed.set_cursor(0);
        ed.type_text("x");
        let a3 = l.row_starts(&ed, 0, &mut cw);
        assert!(!Rc::ptr_eq(&a, &a3));
        let b2 = l.row_starts(&ed, 1, &mut cw);
        assert!(Rc::ptr_eq(&b, &b2));
        // 条件を変えるとキャッシュを捨てる
        l.set_opts(opts(6.0));
        assert_eq!(l.cached_lines(), 0);
    }

    #[test]
    fn row_text_expands_tabs_and_controls() {
        let ed = doc("ab\tc\u{1}d");
        let mut l = Layout::new();
        l.set_opts(opts(100.0));
        let sp = l.span(&ed, 0, 0, &mut w);
        let t = l.row_text(&ed, &sp, None, &mut w);
        assert_eq!(t.text, "ab      c\u{fffd}d");
        assert_eq!(t.x_off, 0.0);
        // 描いた文字列の幅 = 位置の x
        let total: f32 = t.text.chars().map(w).sum();
        assert_eq!(l.x_of(&ed, &sp, sp.end, &mut w), total);
    }

    #[test]
    fn row_text_clips_long_rows() {
        let s: String = "a".repeat(10_000);
        let ed = doc(&s);
        let mut l = Layout::new();
        l.set_opts(WrapOpts::no_wrap(8.0));
        let sp = l.span(&ed, 0, 0, &mut w);
        let t = l.row_text(&ed, &sp, Some((5000.0, 5100.0)), &mut w);
        assert!(t.text.len() < 600, "{}", t.text.len());
        assert_eq!(t.x_off, t.from as f32);
        assert!(t.from <= 4800 && t.from + t.text.len() >= 5300);
        // 短い行は clip しない
        let ed = doc("short");
        let sp = l.span(&ed, 0, 0, &mut w);
        assert_eq!(
            l.row_text(&ed, &sp, Some((5000.0, 5100.0)), &mut w).text,
            "short"
        );
    }

    #[test]
    fn long_line_does_not_hang() {
        let s: String = "あ".repeat(200_000);
        let ed = doc(&s);
        let mut l = Layout::new();
        l.set_opts(opts(80.0));
        let starts = l.row_starts(&ed, 0, &mut w);
        assert_eq!(starts.len(), 5000);
    }
}
