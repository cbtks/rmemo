//! smart case の検索、ISearch、QueryReplace。
//!
//! 元の `memo/search.py` の移植。位置はすべて文字単位 (Unicode スカラ値の個数) で、
//! Python の `str` の添字と同じ意味を持つ。バイト位置は内部の計算にだけ使い、
//! 公開 API には出さない。
//!
//! # 入力の型
//!
//! 検索対象は `&str` で受け取る。文書全体、または呼び出し側が選んだ部分文字列を渡す
//! (返る位置はその文字列の先頭からの文字数)。ropey の `Rope` を使う呼び出し側は
//! `rope.to_string()` を一度作って渡すか、検索中だけ保持する。
//!
//! # 計算量
//!
//! 文書長を n、検索語の長さを m (文字) とする。
//!
//! - [`smart_case_find`] は 1 回あたり O(n) (文字と UTF-8 バイトの相互変換が O(n))。
//!   大文字を含む検索語は元の文字列をそのまま `str::find` / `rfind` で探す。
//!   大文字を含まない検索語は文書全体を小文字化 (O(n) の確保) して探す。
//!   小文字化で文字数が変わる文字 (İ など) を含む場合だけ、窓ごとの比較で O(n·m) になる。
//! - [`ISearch`] の各操作は 1 回の検索につき O(n)。キー入力 1 回に 1 回しか呼ばれない。
//! - [`QueryReplace`] は検索の準備 (小文字化) を 1 回だけ行い、以後の一致探索と文字列の
//!   組み立ては前方へ進むだけなので、置換の全体で O(n + 置換後の長さ) である。
//!   (元の Python の版は置換のたびに文書全体を作り直していて O(n · 置換数) だった。)

/// ISearch のプロンプト (前方)。
pub const PROMPT_FORWARD: &str = "I-search: ";
/// ISearch のプロンプト (後方)。
pub const PROMPT_BACKWARD: &str = "I-search backward: ";
/// query-replace で検索語を尋ねるプロンプト。
pub const PROMPT_QR_NEEDLE: &str = "置換する文字列: ";
/// query-replace で置換後の文字列を尋ねるプロンプト。
pub const PROMPT_QR_REPLACEMENT: &str = "置換後の文字列: ";
/// 検索や置換の入力を中断したときのエコー領域のメッセージ。
pub const MSG_ABORTED: &str = "中断";

/// 置換の終了時に出すメッセージ ("N 箇所を置換しました")。
pub fn replaced_message(count: usize) -> String {
    format!("{count} 箇所を置換しました")
}

/// 文字位置と、同じ場所の UTF-8 バイト位置の組。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Pos {
    chars: usize,
    bytes: usize,
}

/// `from` から `target_chars` 文字目まで前方へ進めた位置。末尾を越える場合は末尾。
fn advance(text: &str, from: Pos, target_chars: usize) -> Pos {
    let mut p = from;
    if target_chars <= p.chars {
        return p;
    }
    for c in text[p.bytes..].chars() {
        if p.chars == target_chars {
            break;
        }
        p.chars += 1;
        p.bytes += c.len_utf8();
    }
    p
}

/// Python の `c != c.lower()` と同じ判定。
fn has_upper(s: &str) -> bool {
    s.chars().any(|c| {
        let mut l = c.to_lowercase();
        !(l.next() == Some(c) && l.next().is_none())
    })
}

enum Kind {
    /// 元の文字列をそのまま探す (大文字を含む検索語)。
    Direct,
    /// 小文字化した文字列を探す。小文字化の前後で文字数が同じ場合だけ使う。
    Lowered(String),
    /// 小文字化で文字数が変わる場合。窓ごとに小文字化して比較する。
    Windows(Vec<char>),
}

/// 1 つの (文書, 検索語) に対する検索の準備。
struct Searcher {
    /// 検索語の文字数。
    n: usize,
    /// Direct では元の検索語、Lowered では小文字化した検索語、Windows では小文字化した検索語。
    q: String,
    kind: Kind,
}

impl Searcher {
    fn new(text: &str, query: &str) -> Option<Self> {
        let n = query.chars().count();
        if n == 0 {
            return None;
        }
        if has_upper(query) {
            return Some(Self {
                n,
                q: query.to_string(),
                kind: Kind::Direct,
            });
        }
        let t = text.to_lowercase();
        let q = query.to_lowercase();
        let same_len =
            (t.len() == text.len() && text.is_ascii()) || t.chars().count() == text.chars().count();
        if same_len && q.chars().count() == n {
            Some(Self {
                n,
                q,
                kind: Kind::Lowered(t),
            })
        } else {
            Some(Self {
                n,
                q,
                kind: Kind::Windows(text.chars().collect()),
            })
        }
    }

    /// 検索に使う文字列。文字位置は元の文字列と一致する。
    fn hay<'a>(&'a self, text: &'a str) -> &'a str {
        match &self.kind {
            Kind::Lowered(t) => t,
            _ => text,
        }
    }

    /// `from` (hay の座標) 以降の最初の一致。返す Pos も hay の座標。
    fn find_fwd(&self, text: &str, from: Pos) -> Option<(Pos, Pos)> {
        match &self.kind {
            Kind::Windows(chars) => {
                let len = chars.len();
                if len < self.n {
                    return None;
                }
                let mut s = from.chars;
                while s + self.n <= len {
                    if window_lower(&chars[s..s + self.n]) == self.q {
                        let sp = advance(text, from, s);
                        let ep = advance(text, sp, s + self.n);
                        return Some((sp, ep));
                    }
                    s += 1;
                }
                None
            }
            _ => {
                let hay = self.hay(text);
                let idx = hay[from.bytes..].find(self.q.as_str())?;
                let sb = from.bytes + idx;
                let sc = from.chars + hay[from.bytes..sb].chars().count();
                Some((
                    Pos {
                        chars: sc,
                        bytes: sb,
                    },
                    Pos {
                        chars: sc + self.n,
                        bytes: sb + self.q.len(),
                    },
                ))
            }
        }
    }

    /// `start` (文字位置) より前に終わる最後の一致 (文字位置)。
    fn find_bwd(&self, text: &str, start: usize) -> Option<(usize, usize)> {
        match &self.kind {
            Kind::Windows(chars) => {
                let start = start.min(chars.len());
                let mut s = start.checked_sub(self.n)?;
                loop {
                    if window_lower(&chars[s..s + self.n]) == self.q {
                        return Some((s, s + self.n));
                    }
                    if s == 0 {
                        return None;
                    }
                    s -= 1;
                }
            }
            _ => {
                let hay = self.hay(text);
                let end = advance(hay, Pos::default(), start).bytes;
                let idx = hay[..end].rfind(self.q.as_str())?;
                let s = hay[..idx].chars().count();
                Some((s, s + self.n))
            }
        }
    }
}

fn window_lower(w: &[char]) -> String {
    w.iter().collect::<String>().to_lowercase()
}

/// smart case で `query` を探し `(s, e)` (文字位置、半開区間) を返す。無ければ `None`。
///
/// `query` に大文字が無ければ大文字小文字を区別しない。
/// 前方 (`backward == false`) は `s >= start` の最初の一致、
/// 後方は `e <= start` の最後の一致。`start` は文書の長さに丸める。
/// 空の `query` は `None`。小文字化で長さが変わる文字を含んでいても、
/// 位置は常に元の `text` の文字位置である。O(n)。
pub fn smart_case_find(
    text: &str,
    query: &str,
    start: usize,
    backward: bool,
) -> Option<(usize, usize)> {
    let sr = Searcher::new(text, query)?;
    if backward {
        sr.find_bwd(text, start)
    } else {
        let from = advance(sr.hay(text), Pos::default(), start);
        let (s, e) = sr.find_fwd(text, from)?;
        Some((s.chars, e.chars))
    }
}

type History = (String, Option<(usize, usize)>, bool, bool, bool);

/// インクリメンタルサーチの状態。
///
/// 各操作は検索対象の `text` を引数で受け取る (検索中は文書が変化しない前提)。
#[derive(Clone, Debug)]
pub struct ISearch {
    pub origin: usize,
    pub backward: bool,
    pub last_query: String,
    pub query: String,
    pub r#match: Option<(usize, usize)>,
    pub failing: bool,
    pub wrapped: bool,
    history: Vec<History>,
}

impl ISearch {
    pub fn new(origin: usize, backward: bool, last_query: &str) -> Self {
        Self {
            origin,
            backward,
            last_query: last_query.to_string(),
            query: String::new(),
            r#match: None,
            failing: false,
            wrapped: false,
            history: Vec::new(),
        }
    }

    fn push(&mut self) {
        self.history.push((
            self.query.clone(),
            self.r#match,
            self.failing,
            self.wrapped,
            self.backward,
        ));
    }

    fn apply(&mut self, m: Option<(usize, usize)>) {
        match m {
            None => self.failing = true,
            Some(m) => {
                self.r#match = Some(m);
                self.failing = false;
            }
        }
    }

    /// 検索語に 1 文字足して探し直す。
    pub fn add_char(&mut self, text: &str, ch: char) {
        self.push();
        self.query.push(ch);
        let pos = match self.r#match {
            None => self.origin,
            // 一致の先頭を保ったまま伸ばせるよう、新しいクエリ長分だけ末尾側から探す。
            Some((s, _)) if self.backward => s + self.query.chars().count(),
            Some((s, _)) => s,
        };
        let m = smart_case_find(text, &self.query, pos, self.backward);
        self.apply(m);
    }

    fn advance_search(&mut self, text: &str, backward: bool) {
        self.push();
        self.backward = backward;
        if self.query.is_empty() {
            if self.last_query.is_empty() {
                return;
            }
            self.query = self.last_query.clone();
        }
        if self.failing {
            let pos = if backward { text.chars().count() } else { 0 };
            if let Some(m) = smart_case_find(text, &self.query, pos, backward) {
                self.r#match = Some(m);
                self.failing = false;
                self.wrapped = true;
            }
            return;
        }
        let pos = match self.r#match {
            None => self.origin,
            Some((s, _)) if backward => s,
            Some((_, e)) => e,
        };
        let m = smart_case_find(text, &self.query, pos, backward);
        self.apply(m);
    }

    /// 次の一致へ (C-s)。失敗中なら先頭から巻き戻して探す。
    pub fn next(&mut self, text: &str) {
        self.advance_search(text, false);
    }

    /// 前の一致へ (C-r)。失敗中なら末尾から巻き戻して探す。
    pub fn prev(&mut self, text: &str) {
        self.advance_search(text, true);
    }

    /// 直前の状態に戻す。履歴が無ければ何もしない。
    pub fn backspace(&mut self) {
        if let Some((q, m, f, w, b)) = self.history.pop() {
            self.query = q;
            self.r#match = m;
            self.failing = f;
            self.wrapped = w;
            self.backward = b;
        }
    }

    /// 検索語が `prefix` になるまで、履歴を 1 つずつ戻す (`next` / `prev` の履歴も戻す)。
    /// 入力欄で複数の文字をまとめて消したときに使う。`prefix` に届かないまま履歴が尽きたら、そこで止める。
    pub fn backspace_to(&mut self, prefix: &str) {
        while self.query != prefix && !self.history.is_empty() {
            self.backspace();
        }
    }

    /// 検索を取り消す。戻り先のカーソル位置 (開始時の位置) を返す。
    pub fn cancel(&self) -> usize {
        self.origin
    }

    /// 検索を確定する。カーソルを置く位置を返し、`last_query` を更新する。
    pub fn finish(&mut self) -> usize {
        if !self.query.is_empty() {
            self.last_query = self.query.clone();
        }
        match self.r#match {
            None => self.origin,
            Some((s, _)) if self.backward => s,
            Some((_, e)) => e,
        }
    }

    /// ミニバッファに出すプロンプト。
    pub fn prompt(&self) -> &'static str {
        match (self.failing, self.wrapped, self.backward) {
            (true, _, false) => "Failing I-search: ",
            (true, _, true) => "Failing I-search backward: ",
            (false, true, false) => "Wrapped I-search: ",
            (false, true, true) => "Wrapped I-search backward: ",
            (false, false, false) => PROMPT_FORWARD,
            (false, false, true) => PROMPT_BACKWARD,
        }
    }
}

/// query-replace の状態。開始位置から文書の末尾までを対象にし、巻き戻さない。
///
/// 位置はすべて「その時点の (置換済みの) 文書」の文字位置。
pub struct QueryReplace {
    pub needle: String,
    pub replacement: String,
    pub count: usize,
    pub done: bool,
    /// 現在の一致 (置換済みの文書での文字位置)。
    pub current: Option<(usize, usize)>,
    orig: String,
    searcher: Option<Searcher>,
    /// 処理済みの部分 (開始位置より前 + 置換・スキップ済み)。
    out: String,
    out_chars: usize,
    /// orig のうち out に取り込み済みの位置。
    consumed: Pos,
    /// consumed と同じ文字位置の、検索用文字列 (hay) 上の位置。
    hay_pos: Pos,
    /// 現在の一致の hay 上の位置。
    cur: Option<(Pos, Pos)>,
}

impl QueryReplace {
    /// `text` の文字位置 `start` 以降を対象にする。`start` は文書の長さに丸める。
    pub fn new(text: &str, start: usize, needle: &str, replacement: &str) -> Self {
        let consumed = advance(text, Pos::default(), start);
        let searcher = Searcher::new(text, needle);
        let hay_pos = match &searcher {
            Some(s) if !matches!(s.kind, Kind::Windows(_)) => {
                advance(s.hay(text), Pos::default(), consumed.chars)
            }
            _ => consumed,
        };
        let mut q = Self {
            needle: needle.to_string(),
            replacement: replacement.to_string(),
            count: 0,
            done: false,
            current: None,
            orig: text.to_string(),
            searcher,
            out: text[..consumed.bytes].to_string(),
            out_chars: consumed.chars,
            consumed,
            hay_pos,
            cur: None,
        };
        q.seek();
        q
    }

    fn seek(&mut self) {
        let found = self
            .searcher
            .as_ref()
            .and_then(|s| s.find_fwd(&self.orig, self.hay_pos));
        match found {
            None => {
                self.done = true;
                self.current = None;
                self.cur = None;
            }
            Some((s, e)) => {
                let base = self.out_chars + s.chars - self.consumed.chars;
                self.current = Some((base, base + (e.chars - s.chars)));
                self.cur = Some((s, e));
            }
        }
    }

    /// 現在の一致の直後まで out に取り込み、`text` を `mid` に置き換える。
    fn consume(&mut self, mid: &str, mid_chars: usize) {
        let (hs, he) = self.cur.expect("current match");
        let ms = advance(&self.orig, self.consumed, hs.chars);
        let me = advance(&self.orig, ms, he.chars);
        self.out.push_str(&self.orig[self.consumed.bytes..ms.bytes]);
        self.out.push_str(mid);
        self.out_chars += (hs.chars - self.consumed.chars) + mid_chars;
        self.consumed = me;
        self.hay_pos = match &self.searcher {
            Some(s) if !matches!(s.kind, Kind::Windows(_)) => {
                advance(s.hay(&self.orig), self.hay_pos, me.chars)
            }
            _ => me,
        };
        self.seek();
    }

    /// 現在の一致を置換し `(s, e, replacement)` を返す。終了後は `None`。
    /// `s`, `e` は置換前の文書での文字位置。
    pub fn replace(&mut self) -> Option<(usize, usize, String)> {
        if self.done {
            return None;
        }
        let (s, e) = self.current?;
        let r = self.replacement.clone();
        self.count += 1;
        self.consume(&r, r.chars().count());
        Some((s, e, r))
    }

    /// 現在の一致を置換せずに次へ進む。
    pub fn skip(&mut self) {
        if self.done {
            return;
        }
        let (hs, he) = self.cur.expect("current match");
        let n = he.chars - hs.chars;
        let ms = advance(&self.orig, self.consumed, hs.chars);
        let me = advance(&self.orig, ms, he.chars);
        let mid = self.orig[ms.bytes..me.bytes].to_string();
        self.consume(&mid, n);
    }

    /// 残りをすべて置換し、`replace` の戻り値を順に並べて返す。
    /// 各編集の位置は、前の編集をすべて適用した後の文書での位置。
    pub fn replace_all(&mut self) -> Vec<(usize, usize, String)> {
        let mut edits = Vec::new();
        while let Some(e) = self.replace() {
            edits.push(e);
        }
        edits
    }

    /// 置換を打ち切る。
    pub fn quit(&mut self) {
        self.done = true;
        self.current = None;
        self.cur = None;
    }

    /// 置換済みの文書全体。O(n)。
    pub fn text(&self) -> String {
        let mut t = String::with_capacity(self.out.len() + self.orig.len() - self.consumed.bytes);
        t.push_str(&self.out);
        t.push_str(&self.orig[self.consumed.bytes..]);
        t
    }

    /// 確認中のプロンプト ("X を Y に置換しますか? (y/n/!/q)")。
    pub fn confirm_prompt(&self) -> String {
        format!(
            "{} を {} に置換しますか? (y/n/!/q)",
            self.needle, self.replacement
        )
    }

    /// 終了時のメッセージ。
    pub fn message(&self) -> String {
        replaced_message(self.count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str, s: &str, origin: usize, backward: bool, last: &str) -> ISearch {
        let mut i = ISearch::new(origin, backward, last);
        for ch in s.chars() {
            i.add_char(text, ch);
        }
        i
    }

    fn f(t: &str, q: &str, start: usize) -> Option<(usize, usize)> {
        smart_case_find(t, q, start, false)
    }
    fn b(t: &str, q: &str, start: usize) -> Option<(usize, usize)> {
        smart_case_find(t, q, start, true)
    }

    // test_find_forward_backward
    #[test]
    fn find_forward_backward() {
        let t = "abc abc abc";
        assert_eq!(f(t, "abc", 0), Some((0, 3)));
        assert_eq!(f(t, "abc", 1), Some((4, 7)));
        assert_eq!(b(t, "abc", 11), Some((8, 11)));
        assert_eq!(b(t, "abc", 7), Some((4, 7)));
        assert_eq!(b(t, "abc", 6), Some((0, 3)));
        assert_eq!(f(t, "zzz", 0), None);
        assert_eq!(f(t, "", 0), None);
    }

    // test_smart_case
    #[test]
    fn smart_case() {
        assert_eq!(f("Foo", "foo", 0), Some((0, 3)));
        assert_eq!(f("foo", "Foo", 0), None);
        assert_eq!(f("xFOO", "foo", 0), Some((1, 4)));
        assert_eq!(f("foo Foo", "Foo", 0), Some((4, 7)));
    }

    // test_length_changing_lower
    #[test]
    fn length_changing_lower() {
        // "İ".to_lowercase() は 2 文字 ("i" + U+0307)。位置は元の文字列基準。
        assert_eq!("İ".to_lowercase().chars().count(), 2);
        let t = "İab";
        assert_eq!(f(t, "ab", 0), Some((1, 3)));
        assert_eq!(b(t, "ab", 3), Some((1, 3)));
    }

    // Python 版にない追加: 窓比較の経路 (İ を含む文書) の前後方向・境界・日本語の混在。
    #[test]
    fn length_changing_lower_extra() {
        let t = "İab İAB あİab";
        assert_eq!(f(t, "ab", 0), Some((1, 3)));
        assert_eq!(f(t, "ab", 2), Some((5, 7)));
        assert_eq!(f(t, "ab", 6), Some((10, 12)));
        assert_eq!(f(t, "ab", 11), None);
        assert_eq!(b(t, "ab", 13), Some((10, 12)));
        assert_eq!(b(t, "ab", 10), Some((5, 7)));
        assert_eq!(b(t, "ab", 2), None);
        assert_eq!(b(t, "ab", 1), None);
        assert_eq!(b(t, "ab", 100), Some((10, 12)));
        assert_eq!(f(t, "ab", 100), None);
        // 検索語側が小文字化で伸びる場合 (İ を含む検索語は大文字扱いで Direct)。
        assert_eq!(f("xİy", "İ", 0), Some((1, 2)));
        assert_eq!(f("xi\u{307}y", "İ", 0), None);
    }

    // 小文字化で文字数が変わる文字は、文書全体ではなく窓単位の比較になる (Python と同じ)。
    #[test]
    fn lowering_matches_python_on_nonascii() {
        // 'Ⱥ' (U+023A) は小文字化で 3 バイト -> 2 バイトになるが文字数は同じ。
        assert_eq!(f("ȺBc ȺbC", "bc", 0), Some((1, 3)));
        assert_eq!(f("ȺBc ȺbC", "bc", 2), Some((5, 7)));
        assert_eq!(b("ȺBc ȺbC", "bc", 7), Some((5, 7)));
        assert_eq!(f("ÀÉ àé", "àé", 1), Some((3, 5)));
    }

    // test_japanese_offsets
    #[test]
    fn japanese_offsets() {
        let t = "こんにちは世界、こんにちは";
        assert_eq!(f(t, "こんにちは", 1), Some((8, 13)));
        assert_eq!(f(t, "世界", 0), Some((5, 7)));
        let mut i = typed(t, "世界", 0, false, "");
        assert_eq!(i.r#match, Some((5, 7)));
        assert_eq!(i.finish(), 7);
    }

    // test_isearch_incremental_grows_in_place
    #[test]
    fn isearch_incremental_grows_in_place() {
        let t = "xx abc abd";
        let mut i = ISearch::new(0, false, "");
        i.add_char(t, 'a');
        assert_eq!(i.r#match, Some((3, 4)));
        i.add_char(t, 'b');
        i.add_char(t, 'd');
        assert_eq!(i.r#match, Some((7, 10)));
        assert!(!i.failing);
    }

    // test_isearch_next_and_prev
    #[test]
    fn isearch_next_and_prev() {
        let t = "ab ab ab";
        let mut i = typed(t, "ab", 0, false, "");
        assert_eq!(i.r#match, Some((0, 2)));
        i.next(t);
        assert_eq!(i.r#match, Some((3, 5)));
        i.next(t);
        assert_eq!(i.r#match, Some((6, 8)));
        i.prev(t);
        assert!(i.backward);
        assert_eq!(i.r#match, Some((3, 5)));
        assert_eq!(i.prompt(), "I-search backward: ");
    }

    // test_backward_search_and_finish
    #[test]
    fn backward_search_and_finish() {
        let t = "ab ab ab";
        let mut i = typed(t, "ab", 8, true, "");
        assert_eq!(i.r#match, Some((6, 8)));
        assert_eq!(i.finish(), 6);
        let mut i2 = typed(t, "ab", 0, false, "");
        assert_eq!(i2.finish(), 2);
    }

    // test_failing_then_wrapping
    #[test]
    fn failing_then_wrapping() {
        let t = "ab cd ab";
        let mut i = typed(t, "ab", 3, false, "");
        assert_eq!(i.r#match, Some((6, 8)));
        i.next(t);
        assert!(i.failing);
        assert_eq!(i.r#match, Some((6, 8)));
        assert_eq!(i.prompt(), "Failing I-search: ");
        i.next(t);
        assert!(!i.failing && i.wrapped);
        assert_eq!(i.r#match, Some((0, 2)));
        assert_eq!(i.prompt(), "Wrapped I-search: ");
    }

    // test_failing_then_wrapping_backward
    #[test]
    fn failing_then_wrapping_backward() {
        let t = "ab cd ab";
        let mut i = typed(t, "ab", 5, true, "");
        assert_eq!(i.r#match, Some((0, 2)));
        i.prev(t);
        assert!(i.failing);
        assert_eq!(i.prompt(), "Failing I-search backward: ");
        i.prev(t);
        assert!(i.wrapped);
        assert_eq!(i.r#match, Some((6, 8)));
        assert_eq!(i.prompt(), "Wrapped I-search backward: ");
    }

    // test_add_char_failing_keeps_match
    #[test]
    fn add_char_failing_keeps_match() {
        let t = "abc";
        let mut i = typed(t, "ab", 0, false, "");
        i.add_char(t, 'z');
        assert!(i.failing);
        assert_eq!(i.r#match, Some((0, 2)));
        assert_eq!(i.query, "abz");
    }

    // test_backspace_restores
    #[test]
    fn backspace_restores() {
        let t = "abc abd";
        let mut i = ISearch::new(0, false, "");
        i.add_char(t, 'a');
        i.add_char(t, 'b');
        i.add_char(t, 'd');
        assert_eq!(i.r#match, Some((4, 7)));
        i.backspace();
        assert_eq!(i.query, "ab");
        assert_eq!(i.r#match, Some((0, 2)));
        i.add_char(t, 'z');
        assert!(i.failing);
        i.backspace();
        assert!(!i.failing);
        assert_eq!(i.query, "ab");
        i.backspace();
        i.backspace();
        assert_eq!(i.query, "");
        assert_eq!(i.r#match, None);
        i.backspace(); // no-op
        assert_eq!(i.query, "");
    }

    // test_backspace_restores_state_after_next
    #[test]
    fn backspace_restores_state_after_next() {
        let t = "ab ab";
        let mut i = typed(t, "ab", 0, false, "");
        i.next(t);
        assert_eq!(i.r#match, Some((3, 5)));
        i.backspace();
        assert_eq!(i.r#match, Some((0, 2)));
        assert_eq!(i.query, "ab");
        i.next(t);
        i.next(t);
        assert!(i.failing);
        i.backspace();
        assert!(!i.failing);
        assert_eq!(i.r#match, Some((3, 5)));
    }

    #[test]
    fn backspace_to_unwinds_next_entries() {
        let t = "ab ab";
        let mut i = typed(t, "ab", 0, false, "");
        i.next(t);
        i.backspace_to("");
        assert_eq!(i.query, "");
        assert_eq!(i.r#match, None);
        let mut i = typed(t, "ab", 0, false, "");
        i.next(t);
        i.backspace_to("a");
        assert_eq!(i.query, "a");
        i.backspace_to("a"); // 既に一致していれば何もしない
        assert_eq!(i.query, "a");
    }

    // test_cancel_returns_origin
    #[test]
    fn cancel_returns_origin() {
        let i = typed("abc abc", "abc", 2, false, "");
        assert_eq!(i.cancel(), 2);
    }

    // test_finish_no_match_returns_origin
    #[test]
    fn finish_no_match_returns_origin() {
        let mut i = typed("abc", "zz", 1, false, "");
        assert_eq!(i.finish(), 1);
    }

    // test_empty_query_reuses_last
    #[test]
    fn empty_query_reuses_last() {
        let t = "foo bar foo";
        let mut i = ISearch::new(0, false, "foo");
        i.next(t);
        assert_eq!(i.query, "foo");
        assert_eq!(i.r#match, Some((0, 3)));
        i.next(t);
        assert_eq!(i.r#match, Some((8, 11)));
        let mut j = ISearch::new(11, true, "foo");
        j.prev(t);
        assert_eq!(j.r#match, Some((8, 11)));
    }

    // test_empty_query_without_last_noop
    #[test]
    fn empty_query_without_last_noop() {
        let mut i = ISearch::new(0, false, "");
        i.next("abc");
        assert_eq!(i.query, "");
        assert_eq!(i.r#match, None);
        assert!(!i.failing);
    }

    // test_finish_records_last_query
    #[test]
    fn finish_records_last_query() {
        let t = "abc";
        let mut i = typed(t, "bc", 0, false, "");
        i.finish();
        assert_eq!(i.last_query, "bc");
        let mut k = ISearch::new(0, false, "bc");
        k.finish();
        assert_eq!(k.last_query, "bc");
    }

    fn e(s: usize, e: usize, r: &str) -> (usize, usize, String) {
        (s, e, r.to_string())
    }

    // test_query_replace_y_n_all
    #[test]
    fn query_replace_y_n_all() {
        let mut q = QueryReplace::new("a a a a", 0, "a", "X");
        assert_eq!(q.current, Some((0, 1)));
        assert_eq!(q.replace(), Some(e(0, 1, "X")));
        assert_eq!(q.current, Some((2, 3)));
        q.skip();
        assert_eq!(q.current, Some((4, 5)));
        assert_eq!(q.replace(), Some(e(4, 5, "X")));
        assert_eq!(q.text(), "X a X a");
        assert_eq!(q.current, Some((6, 7)));
        let edits = q.replace_all();
        assert_eq!(edits, vec![e(6, 7, "X")]);
        assert_eq!(q.text(), "X a X X");
        assert_eq!(q.count, 3);
        assert!(q.done);
        assert_eq!(q.current, None);
    }

    // test_query_replace_sequential_edits_valid
    #[test]
    fn query_replace_sequential_edits_valid() {
        let orig = "foo foo foo";
        let mut q = QueryReplace::new(orig, 0, "foo", "hello");
        let edits = q.replace_all();
        let mut t: Vec<char> = orig.chars().collect();
        for (s, e, r) in edits {
            t.splice(s..e, r.chars());
        }
        let t: String = t.into_iter().collect();
        assert_eq!(t, q.text());
        assert_eq!(t, "hello hello hello");
        assert_eq!(q.count, 3);
    }

    // test_query_replace_contains_needle_terminates
    #[test]
    fn query_replace_contains_needle_terminates() {
        let mut q = QueryReplace::new("aaa", 0, "a", "aa");
        q.replace_all();
        assert_eq!(q.text(), "aaaaaa");
        assert_eq!(q.count, 3);
        let mut q2 = QueryReplace::new("a", 0, "a", "aa");
        q2.replace();
        assert!(q2.done);
        assert_eq!(q2.count, 1);
        assert_eq!(q2.text(), "aa");
    }

    // test_query_replace_start_smart_case_quit_japanese
    #[test]
    fn query_replace_start_smart_case_quit_japanese() {
        let mut q = QueryReplace::new("Foo foo 日本語 foo", 4, "foo", "bar");
        assert_eq!(q.current, Some((4, 7)));
        q.replace();
        assert_eq!(q.current, Some((12, 15)));
        q.quit();
        assert!(q.done);
        assert_eq!(q.current, None);
        assert_eq!(q.count, 1);
        assert_eq!(q.replace(), None);
        assert_eq!(q.text(), "Foo bar 日本語 foo");
        let mut q2 = QueryReplace::new("Foo foo", 0, "Foo", "x");
        q2.replace_all();
        assert_eq!(q2.text(), "x foo");
        let mut q3 = QueryReplace::new("日本語日本語", 0, "本", "");
        q3.replace_all();
        assert_eq!(q3.text(), "日語日語");
        assert_eq!(q3.count, 2);
    }

    // test_query_replace_no_match
    #[test]
    fn query_replace_no_match() {
        let q = QueryReplace::new("abc", 0, "z", "y");
        assert!(q.done);
        assert_eq!(q.current, None);
        assert_eq!(q.count, 0);
    }

    // 追加: 窓比較の経路 (İ を含む) と、置換が文字位置で正しく進むこと。
    #[test]
    fn query_replace_windows_path_and_chars() {
        let mut q = QueryReplace::new("İab あab İAB", 0, "ab", "日");
        assert_eq!(q.current, Some((1, 3)));
        q.skip();
        assert_eq!(q.current, Some((5, 7)));
        assert_eq!(q.replace(), Some(e(5, 7, "日")));
        assert_eq!(q.current, Some((8, 10)));
        q.replace();
        assert_eq!(q.text(), "İab あ日 İ日");
        assert!(q.done);
        // 開始位置が文書の長さを超えても丸める。
        let q = QueryReplace::new("abc", 99, "a", "b");
        assert!(q.done);
    }

    // 追加: 開始位置より前は対象外、スキップ後の text() が元のまま。
    #[test]
    fn query_replace_start_and_skip_text() {
        let mut q = QueryReplace::new("あa あa", 2, "a", "b");
        assert_eq!(q.current, Some((4, 5)));
        q.skip();
        assert!(q.done);
        assert_eq!(q.text(), "あa あa");
        assert_eq!(q.count, 0);
    }

    // test_search_ui.py の純粋なロジック部分 (プロンプトとメッセージ)。
    #[test]
    fn ui_prompts_and_messages() {
        assert_eq!(PROMPT_FORWARD, "I-search: ");
        assert_eq!(PROMPT_BACKWARD, "I-search backward: ");
        assert_eq!(PROMPT_QR_NEEDLE, "置換する文字列: ");
        assert_eq!(PROMPT_QR_REPLACEMENT, "置換後の文字列: ");
        assert_eq!(MSG_ABORTED, "中断");
        assert_eq!(replaced_message(4), "4 箇所を置換しました");
        assert_eq!(replaced_message(0), "0 箇所を置換しました");
        let q = QueryReplace::new("a1 a2", 0, "a", "b");
        assert_eq!(q.confirm_prompt(), "a を b に置換しますか? (y/n/!/q)");
        let mut q = q;
        q.replace_all();
        assert_eq!(q.message(), "2 箇所を置換しました");
    }

    // 大きい文書でも置換が線形時間で終わること。
    #[test]
    fn query_replace_large_document() {
        let text = "foo bar あ ".repeat(100_000);
        let mut q = QueryReplace::new(&text, 0, "foo", "quux");
        let edits = q.replace_all();
        assert_eq!(edits.len(), 100_000);
        assert_eq!(q.text(), "quux bar あ ".repeat(100_000));
        // 大文字小文字を区別しない非 ASCII 経路。
        let text = "Ab あ ".repeat(100_000);
        let mut q = QueryReplace::new(&text, 0, "ab", "X");
        q.replace_all();
        assert_eq!(q.count, 100_000);
        // 窓比較の経路。
        let text = "İab ".repeat(2_000);
        let mut q = QueryReplace::new(&text, 0, "ab", "X");
        q.replace_all();
        assert_eq!(q.count, 2_000);
    }
}
