//! キーの正規化、キー表 (Emacs / Windows)、状態機械、ヘルプの文面。
//! 元の memo の `memo/keymap.py` と、`window.py` のヘルプ生成、`tkui/keys.py` の
//! `should_swallow` を移したもの。GUI には依存しない。
//!
//! 入力は OS に依存しない [`KeyInput`] で、[`normalize`] が Emacs 表記の文字列にする。
//! [`Keymap::feed`] がコマンド名、C-x 待ち、ESC 待ち、未定義、UI への委譲のいずれかを返す。
//!
//! 割り当ての種類は 2 つ ([`Scheme`]): Emacs 風と Windows 風。[`Keymap`] が現在の種類の表を引く。
//!
//! Emacs 風だけ、ESC は Meta として扱う: ESC の後に押したキー K は [`add_meta`] で `M-` を付けた
//! キーとして表を引く (ESC w = M-w)。ESC の後の C-g と ESC は取り消し。C-x は待ちのキー。
//! Windows 風では C-x / ESC は表のとおり (kill-region / keyboard-quit) で、待ちは無い。
//!
//! Ctrl/Alt 付きの英字で Shift があるキーは `C-S-s` のように `S-` を残す。表に無ければ
//! [`Keymap::feed`] が `S-` を除いて引き直す (Emacs 風の Ctrl+Shift+N は C-n と同じ)。
//!
//! # S11 (Slint の `KeyEvent` から [`KeyInput`] を作る処理) への注意
//!
//! - 文字キーは Slint の `text` (すでに Shift が反映済み。`?` や `S`) をそのまま
//!   `Key::Char` に入れる。Ctrl が付くと制御文字 (`\u{1}` など) が届く環境があるので、
//!   `U+0020` 未満や `U+007F` の文字を `Char` にしてはいけない。論理キーの文字を使う。
//! - 空白は `Key::Char(' ')`。Tab (`\t`)、Return (`\n`)、Backspace (`\u{8}`)、Escape (`\u{1b}`)、
//!   Delete (`\u{7f}`) は `Key::Named` に直す。Backtab は `NamedKey::BackTab` (または
//!   `Tab` + shift)。テンキーの数字・`+`・`-` は `Char`、テンキーの Enter は `Return`、
//!   PageUp / Home などはテンキー側でも通常の `NamedKey` にする。
//! - Ctrl+Shift+`/` は `Char('/')` と `Char('?')` のどちらで届いてもよい (どちらも `C-?`)。
//!   Ctrl+`=` は `Char('=')` で `C-+` になる。Ctrl+Shift+`;` のように `+` の位置が配列で違う
//!   場合は、届いた文字をそのまま入れる。
//! - 修飾キーだけの押下は `Key::Modifier` (正規化の結果は空文字で、状態を変えない)。
//! - IME が処理中のキーは、このモジュールに渡さず UI 側で除く。
//! - AltGr は Windows では Ctrl+Alt として届く。`ctrl` と `alt` の両方を true にし、文字は
//!   `Key::Char` に入れる ([`should_swallow`] が入力を捨てない)。

/// C-x の待ち。
pub const PREFIX: &str = "C-x";
/// ESC の待ち (Meta の代替)。
const ESC: &str = "ESC";

/// 割り当ての種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Emacs,
    Windows,
}

impl Scheme {
    pub const ALL: [Scheme; 2] = [Scheme::Emacs, Scheme::Windows];
    pub const DEFAULT: Scheme = Scheme::Emacs;

    /// 設定ファイルに保存する名前 ("emacs" / "windows")。
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Emacs => "emacs",
            Scheme::Windows => "windows",
        }
    }

    /// 表示用の名前 (`SCHEME_LABELS`)。
    pub fn label(self) -> &'static str {
        match self {
            Scheme::Emacs => "Emacs",
            Scheme::Windows => "Windows",
        }
    }

    /// 割り当ての表 (キー列 → コマンド名)。並びが意味を持つ。
    pub fn bindings(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Scheme::Emacs => EMACS_BINDINGS,
            Scheme::Windows => WINDOWS_BINDINGS,
        }
    }

    /// 検索・置換のミニバッファで見るキー。
    pub fn minibuffer_keys(self) -> &'static MinibufferKeys {
        match self {
            Scheme::Emacs => &EMACS_MINIBUFFER_KEYS,
            Scheme::Windows => &WINDOWS_MINIBUFFER_KEYS,
        }
    }
}

/// 割り当ての種類の名前を検証する。不正な値は既定の Emacs 風。
pub fn normalize_scheme(value: &str) -> Scheme {
    Scheme::ALL
        .into_iter()
        .find(|s| s.as_str() == value)
        .unwrap_or(Scheme::DEFAULT)
}

/// キー列 (空白区切り) → コマンド名。
pub const EMACS_BINDINGS: &[(&str, &str)] = &[
    ("C-n", "next-line"),
    ("C-p", "previous-line"),
    ("C-f", "forward-char"),
    ("C-b", "backward-char"),
    ("C-a", "beginning-of-line"),
    ("C-e", "end-of-line"),
    ("C-m", "newline"),
    ("C-k", "kill-line"),
    ("C-d", "delete-char"),
    ("C-h", "delete-backward-char"),
    ("C-i", "insert-tab"),
    ("C-v", "scroll-up"),
    ("C-z", "scroll-down"),
    ("M-v", "scroll-down"),
    ("M-<", "beginning-of-buffer"),
    ("M->", "end-of-buffer"),
    ("C-s", "isearch-forward"),
    ("C-r", "isearch-backward"),
    ("C-M-r", "query-replace"),
    ("C-x C-s", "save"),
    ("C-x C-f", "find-file"),
    ("C-x C-w", "write-file"),
    ("C-l", "reload-file"),
    ("F5", "reload-file"),
    ("C-x k", "close-tab"),
    ("C-x h", "select-all"),
    ("C-x C-c", "quit"),
    ("C-SPC", "set-mark"),
    ("C-w", "kill-region"),
    ("M-w", "copy-region"),
    ("M-p", "preview-markdown"),
    ("C-y", "yank"),
    ("C-g", "keyboard-quit"),
    ("C-/", "undo"),
    ("C-_", "undo"),
    ("C-?", "redo"),
    ("C-t", "new-tab"),
    ("C-TAB", "next-tab"),
    ("C-PGDN", "next-tab"),
    ("C-S-TAB", "previous-tab"),
    ("C-PGUP", "previous-tab"),
    ("C-+", "zoom-in"),
    ("C--", "zoom-out"),
    ("C-0", "zoom-reset"),
];

/// Windows 風 (Windows 11 のメモ帳に合わせる)。表に無いキーは passthrough。
/// [`key_for`] は表の並びで最初のキーを返すので、メニューに出したいキーを先に置く。
pub const WINDOWS_BINDINGS: &[(&str, &str)] = &[
    ("C-n", "new-tab"),
    ("C-t", "new-tab"),
    ("C-o", "find-file"),
    ("C-s", "save"),
    ("C-S-s", "write-file"),
    ("F5", "reload-file"),
    ("C-w", "close-tab"),
    ("C-F4", "close-tab"),
    ("C-z", "undo"),
    ("C-y", "redo"),
    ("C-S-z", "redo"),
    ("C-x", "kill-region"),
    ("C-c", "copy-region"),
    ("C-v", "yank"),
    ("C-a", "select-all"),
    ("C-f", "isearch-forward"),
    ("F3", "isearch-forward"),
    ("S-F3", "isearch-backward"),
    ("C-h", "query-replace"),
    ("ESC", "keyboard-quit"),
    ("C-TAB", "next-tab"),
    ("C-PGDN", "next-tab"),
    ("C-S-TAB", "previous-tab"),
    ("C-PGUP", "previous-tab"),
    ("C-+", "zoom-in"),
    ("C--", "zoom-out"),
    ("C-0", "zoom-reset"),
    ("M-p", "preview-markdown"),
];

/// 検索・置換のミニバッファで見るキー (種類ごと)。
///
/// - `next` / `prev`: 次 / 前の一致
/// - `cancel`: 取り消し (入力の取り消しも)
/// - `finish`: 確定
/// - `back`: 直前の状態へ戻る
/// - `confirm_quit`: 置換の確認の終了 (q は文字なので別扱い)
/// - `edit`: isearch 中も検索を終えず、入力欄の編集 (貼り付けなど) に任せるキー
#[derive(Debug)]
pub struct MinibufferKeys {
    pub next: &'static [&'static str],
    pub prev: &'static [&'static str],
    pub cancel: &'static [&'static str],
    pub finish: &'static [&'static str],
    pub back: &'static [&'static str],
    pub confirm_quit: &'static [&'static str],
    pub edit: &'static [&'static str],
}

static EMACS_MINIBUFFER_KEYS: MinibufferKeys = MinibufferKeys {
    next: &["C-s"],
    prev: &["C-r"],
    cancel: &["C-g"],
    finish: &["RET", "C-m"],
    back: &["DEL", "C-h"],
    confirm_quit: &["RET", "C-g"],
    edit: &[],
};

static WINDOWS_MINIBUFFER_KEYS: MinibufferKeys = MinibufferKeys {
    next: &["F3", "C-f"],
    prev: &["S-F3"],
    cancel: &["ESC", "C-g"],
    finish: &["RET"],
    back: &["DEL"],
    confirm_quit: &["RET", "ESC", "C-g"],
    edit: &["C-v", "C-c", "C-x", "C-a", "C-z", "C-y"],
};

/// 実行中のリモートの操作を取り消すキーか。Emacs 風では `keyboard-quit` (C-g) が兼ねる。
/// Windows 風の表に C-g の割り当ては無いが、実行中のリモートの操作だけは C-g でも取り消せる
/// (元の `window.py` の `_on_key` と同じ)。表 (`bindings`) には入れない。
pub fn cancels_remote(scheme: Scheme, key: &str) -> bool {
    match scheme {
        Scheme::Emacs => false, // keyboard-quit のコマンドで取り消す
        Scheme::Windows => key == "C-g",
    }
}

/// コマンド名 → 表示名 (ヘルプとメニュー用)。元の `COMMAND_LABELS` と同じ並び。
/// `newline` と `kill-line` には表示名が無い (元の版も同じ。ヘルプではコマンド名を出す)。
pub const COMMAND_LABELS: &[(&str, &str)] = &[
    ("next-line", "下の行へ移動"),
    ("previous-line", "上の行へ移動"),
    ("forward-char", "1 文字進む"),
    ("backward-char", "1 文字戻る"),
    ("beginning-of-line", "行頭へ移動"),
    ("end-of-line", "行末へ移動"),
    ("scroll-up", "1 画面先へ進む"),
    ("scroll-down", "1 画面前へ戻る"),
    ("beginning-of-buffer", "バッファの先頭へ移動"),
    ("end-of-buffer", "バッファの最後へ移動"),
    ("isearch-forward", "インクリメンタルサーチ"),
    ("isearch-backward", "後方インクリメンタルサーチ"),
    ("query-replace", "置換"),
    ("save", "保存"),
    ("find-file", "ファイルを開く"),
    ("write-file", "名前を付けて保存"),
    ("reload-file", "再読み込み"),
    ("close-tab", "タブを閉じる"),
    ("quit", "終了"),
    ("select-all", "すべて選択"),
    ("set-mark", "マークを設定"),
    ("kill-region", "リージョンを切り取り"),
    ("copy-region", "リージョンをコピー"),
    ("yank", "貼り付け"),
    ("keyboard-quit", "中断"),
    ("undo", "元に戻す"),
    ("redo", "やり直し"),
    ("new-tab", "新しいタブ"),
    ("next-tab", "次のタブ"),
    ("previous-tab", "前のタブ"),
    ("zoom-in", "拡大"),
    ("zoom-out", "縮小"),
    ("zoom-reset", "既定のサイズ"),
    ("delete-char", "1 文字削除"),
    ("delete-backward-char", "直前の 1 文字を削除"),
    ("insert-tab", "TAB を入力"),
    ("preview-markdown", "Markdown をプレビュー"),
];

/// ヘルプのマウスの節。
pub const MOUSE_HELP: &[&str] = &[
    "左ボタンで選択を終えると、選択範囲がクリップボードにコピーされる",
    "右クリックでクリップボードの文字列をカーソル位置に貼り付ける",
];

/// コマンドの表示名。無ければコマンド名そのもの。
pub fn command_label(command: &str) -> &str {
    COMMAND_LABELS
        .iter()
        .find(|(c, _)| *c == command)
        .map_or(command, |(_, l)| l)
}

/// キー操作の一覧の文面 (ヘルプのダイアログ用)。
pub fn help_text(scheme: Scheme) -> String {
    let mut lines: Vec<String> = Vec::new();
    if scheme == Scheme::Emacs {
        lines.push("キー操作 (Emacs: C- = Ctrl, M- = Alt)".into());
        lines.push("M-<キー> は、ESC+<キー> で代替可能です。".into());
        lines.push(String::new());
    } else {
        lines.push(format!(
            "キー操作 ({}: C- = Ctrl, M- = Alt, S- = Shift)",
            scheme.label()
        ));
        lines.push(String::new());
    }
    for (keys, cmd) in scheme.bindings() {
        lines.push(format!("{keys:<10} {}", command_label(cmd)));
    }
    lines.push(String::new());
    lines.push("マウス".into());
    for m in MOUSE_HELP {
        lines.push(format!("  {m}"));
    }
    lines.join("\n")
}

/// scheme の表で command に割り当てたキーのうち、表の並びで最初のもの。無ければ None。
pub fn key_for(scheme: Scheme, command: &str) -> Option<&'static str> {
    scheme
        .bindings()
        .iter()
        .find(|(_, cmd)| *cmd == command)
        .map(|(seq, _)| *seq)
}

/// 名前付きキー。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NamedKey {
    Tab,
    /// Shift+Tab を表す (GTK の ISO_Left_Tab、Slint の Backtab)。常に `S-` が付く。
    BackTab,
    /// Return とテンキーの Enter。
    Return,
    BackSpace,
    Delete,
    Escape,
    PageUp,
    PageDown,
    Home,
    End,
    Insert,
    Left,
    Right,
    Up,
    Down,
    /// F1 から F24 (数字は 1 以上)。
    F(u8),
}

/// キーの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    /// 印字できる文字 (Shift の反映済み。空白は `Char(' ')`)。テンキーの数字・`+`・`-` も含む。
    Char(char),
    Named(NamedKey),
    /// 修飾キーだけの押下 (Control、Shift、Alt、Super、AltGr、CapsLock など)。
    Modifier,
}

/// OS に依存しないキーの入力。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyInput {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl KeyInput {
    pub fn new(key: Key, ctrl: bool, alt: bool, shift: bool) -> Self {
        Self {
            key,
            ctrl,
            alt,
            shift,
        }
    }
}

fn named_name(k: NamedKey) -> String {
    match k {
        NamedKey::Tab | NamedKey::BackTab => "TAB".into(),
        NamedKey::Return => "RET".into(),
        NamedKey::BackSpace => "DEL".into(),
        NamedKey::Delete => "Delete".into(),
        NamedKey::Escape => "ESC".into(),
        NamedKey::PageUp => "PGUP".into(),
        NamedKey::PageDown => "PGDN".into(),
        NamedKey::Home => "Home".into(),
        NamedKey::End => "End".into(),
        NamedKey::Insert => "Insert".into(),
        NamedKey::Left => "Left".into(),
        NamedKey::Right => "Right".into(),
        NamedKey::Up => "Up".into(),
        NamedKey::Down => "Down".into(),
        NamedKey::F(n) => format!("F{n}"),
    }
}

/// キー入力を Emacs 表記の文字列にする。
///
/// 規則:
/// - 修飾キーだけの押下は空文字 "" を返す。
/// - 修飾子の順序は `C-` → `M-` → `S-`。
/// - 名前の変換: 空白→SPC、Tab→TAB、PageDown→PGDN、PageUp→PGUP、Return→RET、
///   BackSpace→DEL、Escape→ESC。
///   Ctrl 付きの `=` は `+` とみなす (C-= を C-+ として扱う)。
/// - BackTab は Shift+Tab を表すので、常に `S-` が付く (C-S-TAB)。
/// - ctrl/alt が付く英字は小文字にする。shift があれば `S-` を残す (C-S-s、C-M-S-r)。
///   [`Keymap::feed`] は表に無ければ `S-` を除いて引き直す。
/// - ctrl/alt が付く印字記号と数字では shift を落とす (shift は文字に反映済み)。
///   ただし `/` + ctrl + shift は `?` とみなす (配列による違いを吸収し、C-S-/ = C-?)。
/// - 名前付きキー (SPC TAB PGDN PGUP RET DEL ESC) と、Left や F1 など上記以外の名前付き
///   キーでは shift があれば `S-` を付ける。
/// - ctrl/alt が無い印字文字は、その文字自体を返す (shift は文字に反映済み)。
pub fn normalize(input: KeyInput) -> String {
    let KeyInput {
        key,
        ctrl,
        alt,
        mut shift,
    } = input;
    let name: String;
    match key {
        Key::Modifier => return String::new(),
        Key::Char(' ') => name = "SPC".into(),
        Key::Char(c) => {
            let c = if ctrl && c == '=' {
                '+'
            } else if ctrl && shift && c == '/' {
                '?'
            } else {
                c
            };
            if !(ctrl || alt) {
                return c.to_string();
            }
            name = c.to_lowercase().collect();
            if !c.is_alphabetic() {
                shift = false;
            }
        }
        Key::Named(k) => {
            if k == NamedKey::BackTab {
                shift = true;
            }
            name = named_name(k);
        }
    }
    let mut out = String::new();
    if ctrl {
        out.push_str("C-");
    }
    if alt {
        out.push_str("M-");
    }
    if shift {
        out.push_str("S-");
    }
    out.push_str(&name);
    out
}

/// キーに Meta を付けたキーを返す。既に `M-` を含むなら None。
///
/// `C-` で始まれば直後に `M-` を挿入 (C-r → C-M-r)、そうでなければ先頭に付ける
/// (w → M-w)。1 文字のキーは小文字にする (W → M-w)。
pub fn add_meta(key: &str) -> Option<String> {
    if key.contains("M-") {
        return None;
    }
    let key = if key.chars().count() == 1 {
        key.to_lowercase()
    } else {
        key.to_string()
    };
    if let Some(rest) = key.strip_prefix("C-") {
        return Some(format!("C-M-{rest}"));
    }
    Some(format!("M-{key}"))
}

/// C-S-s → C-s のように、英字のキーから `S-` を除く。除くものが無ければ None。
pub fn strip_shift(key: &str) -> Option<String> {
    let chars: Vec<char> = key.chars().collect();
    let n = chars.len();
    if n < 3 || chars[n - 2] != '-' || !chars[n - 1].is_alphabetic() {
        return None;
    }
    let mods: String = chars[..n - 1].iter().collect();
    if !mods.contains("S-") {
        return None;
    }
    Some(format!("{}{}", mods.replace("S-", ""), chars[n - 1]))
}

/// 修飾子 (`C-` `M-` `S-`) を除いたキー名。
fn base_key(mut key: &str) -> &str {
    for p in ["C-", "M-", "S-"] {
        if let Some(rest) = key.strip_prefix(p) {
            key = rest;
        }
    }
    key
}

/// keymap に割り当ての無いキー (passthrough) を、編集領域に渡さず捨てるか。
///
/// 方針: Ctrl または Alt (M-) と、文字・記号・数字・SPC を組み合わせた割り当ての無いキーは
/// 捨てる (両方の OS で同じ)。編集領域の標準の割り当て (Ctrl+A の全選択、Ctrl+O など) が
/// rmemo の動作と衝突しないようにするため。Alt+文字が本文に入ることもない。例外:
///
/// - C-c は編集領域の「コピー」にそのまま任せる (README: C-c によるコピー)。これは Emacs 風
///   だけで意味を持つ。Windows 風では C-c が copy-region の割り当てで、keymap が先に処理する
///   ので、ここには来ない。
/// - Ctrl+Alt の文字入力 (AltGr で打つ記号など。印字できる文字) は捨てない。
/// - 矢印、Home / End、Delete、BackSpace、Return、F キーなどの名前付きキーは、Ctrl や Alt が
///   付いても編集領域の既定の動作に任せる (Ctrl+矢印、Ctrl+Home など)。
/// - 修飾子なし (Shift だけを含む) の文字は、入力として任せる。ただし S-TAB (字下げ解除) は
///   未対応なので捨てる。
///
/// `key` は `input` を [`normalize`] した結果。
pub fn should_swallow(key: &str, input: KeyInput) -> bool {
    if !(input.ctrl || input.alt) {
        return key == "S-TAB";
    }
    if key == "C-c" {
        return false;
    }
    let base = base_key(key);
    if !(base.chars().count() == 1 || base == "SPC") {
        return false;
    }
    if input.ctrl
        && input.alt
        && matches!(input.key, Key::Char(c) if !c.is_control() && !c.is_whitespace())
    {
        return false;
    }
    true
}

/// [`Keymap::feed`] の結果の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultKind {
    /// `command` を実行する。
    Command,
    /// C-x 待ちまたは ESC 待ち。`keys` が "C-x" か "ESC"。
    Prefix,
    /// 未定義の C-x 系・ESC 系。`keys` に "C-x <key>" か "ESC <key>"。
    Undefined,
    /// UI に任せる。
    Passthrough,
}

/// [`Keymap::feed`] の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedResult {
    pub kind: ResultKind,
    pub command: Option<&'static str>,
    pub keys: String,
}

impl FeedResult {
    fn new(kind: ResultKind, command: Option<&'static str>, keys: impl Into<String>) -> Self {
        Self {
            kind,
            command,
            keys: keys.into(),
        }
    }
}

/// キーマップの状態機械。
#[derive(Debug, Clone)]
pub struct Keymap {
    scheme: Scheme,
    prefix: Option<&'static str>,
}

impl Default for Keymap {
    fn default() -> Self {
        Self::new(Scheme::DEFAULT)
    }
}

impl Keymap {
    pub fn new(scheme: Scheme) -> Self {
        Self {
            scheme,
            prefix: None,
        }
    }

    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// 現在の種類の割り当ての表。
    pub fn bindings(&self) -> &'static [(&'static str, &'static str)] {
        self.scheme.bindings()
    }

    /// 種類を切り替える。C-x / ESC の待ちは取り消す。
    pub fn set_scheme(&mut self, scheme: Scheme) {
        self.scheme = scheme;
        self.prefix = None;
    }

    /// C-x または ESC の後で次のキーを待っている間 true。
    pub fn pending(&self) -> bool {
        self.prefix.is_some()
    }

    /// 待ちの種類 ("C-x" / "ESC")。待っていなければ None。
    pub fn prefix(&self) -> Option<&'static str> {
        self.prefix
    }

    pub fn reset(&mut self) {
        self.prefix = None;
    }

    fn get(&self, key: &str) -> Option<&'static str> {
        self.bindings()
            .iter()
            .find(|(seq, _)| *seq == key)
            .map(|(_, cmd)| *cmd)
    }

    /// 表を引いて (コマンド名, 一致したキー) を返す。無ければ `S-` を除いて引き直す。
    fn lookup(&self, key: &str) -> Option<(&'static str, String)> {
        if let Some(cmd) = self.get(key) {
            return Some((cmd, key.to_string()));
        }
        let plain = strip_shift(key)?;
        let cmd = self.get(&plain)?;
        Some((cmd, plain))
    }

    /// 正規化したキー ([`normalize`] の結果) を 1 つ与える。
    pub fn feed(&mut self, key: &str) -> FeedResult {
        use ResultKind::*;
        if key.is_empty() {
            // 修飾キーのみ。状態を変えない
            return FeedResult::new(Passthrough, None, "");
        }
        if self.prefix == Some(ESC) {
            self.prefix = None;
            let seq = format!("ESC {key}");
            if key == "C-g" || key == "ESC" {
                return FeedResult::new(Command, Some("keyboard-quit"), seq);
            }
            let hit = add_meta(key).and_then(|m| self.lookup(&m));
            return match hit {
                Some((cmd, k)) => FeedResult::new(Command, Some(cmd), k),
                None => FeedResult::new(Undefined, None, seq),
            };
        }
        if self.prefix == Some(PREFIX) {
            self.prefix = None;
            if key == "C-g" {
                return FeedResult::new(Command, Some("keyboard-quit"), "C-x C-g");
            }
            let seq = format!("{PREFIX} {key}");
            return match self.lookup(&seq) {
                Some((cmd, k)) => FeedResult::new(Command, Some(cmd), k),
                None => FeedResult::new(Undefined, None, seq),
            };
        }
        let mut key = key.to_string();
        if self.scheme == Scheme::Emacs {
            // Ctrl+Shift+X も C-x 待ち (S- を落としていた頃と同じ)
            if strip_shift(&key).as_deref() == Some(PREFIX) {
                key = PREFIX.to_string();
            }
            if key == PREFIX || key == ESC {
                let p = if key == PREFIX { PREFIX } else { ESC };
                self.prefix = Some(p);
                return FeedResult::new(Prefix, None, p);
            }
        }
        match self.lookup(&key) {
            Some((cmd, k)) => FeedResult::new(Command, Some(cmd), k),
            None => FeedResult::new(Passthrough, None, key),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn remote_cancel_key_is_c_g_only_on_windows_scheme() {
        assert!(cancels_remote(Scheme::Windows, "C-g"));
        assert!(!cancels_remote(Scheme::Windows, "ESC"));
        assert!(!cancels_remote(Scheme::Emacs, "C-g")); // keyboard-quit が受ける
        // 表には C-g を足さない
        assert!(!Scheme::Windows.bindings().iter().any(|(k, _)| *k == "C-g"));
    }

    use super::*;

    fn ch(c: char, ctrl: bool, alt: bool, shift: bool) -> KeyInput {
        KeyInput::new(Key::Char(c), ctrl, alt, shift)
    }

    fn nk(k: NamedKey, ctrl: bool, alt: bool, shift: bool) -> KeyInput {
        KeyInput::new(Key::Named(k), ctrl, alt, shift)
    }

    fn feed(km: &mut Keymap, key: &str) -> (ResultKind, Option<&'static str>, String) {
        let r = km.feed(key);
        (r.kind, r.command, r.keys)
    }

    #[test]
    fn test_normalize() {
        use NamedKey::*;
        // (入力, 期待値)。元の test_normalize の 40 件の順。
        let cases: Vec<(KeyInput, &str)> = vec![
            (ch(' ', true, false, false), "C-SPC"),
            (ch('r', true, true, false), "C-M-r"),
            (ch('R', true, true, true), "C-M-S-r"),
            (ch('S', true, false, true), "C-S-s"),
            (ch('Z', true, false, true), "C-S-z"),
            (ch('n', true, false, false), "C-n"),
            (ch('x', true, false, false), "C-x"),
            (ch('k', false, false, false), "k"),
            (ch('K', false, false, true), "K"),
            (ch('w', false, true, false), "M-w"),
            (nk(Tab, true, false, false), "C-TAB"),
            (nk(BackTab, true, false, true), "C-S-TAB"),
            (nk(Tab, true, false, true), "C-S-TAB"),
            (nk(PageDown, true, false, false), "C-PGDN"),
            (nk(PageUp, true, false, false), "C-PGUP"),
            (ch('/', true, false, false), "C-/"),
            (ch('_', true, false, true), "C-_"),
            (ch('?', true, false, true), "C-?"),
            (ch('/', true, false, true), "C-?"),
            (ch('+', true, false, true), "C-+"),
            (ch('=', true, false, false), "C-+"),
            (ch('+', true, false, false), "C-+"), // KP_Add
            (ch('-', true, false, false), "C--"),
            (ch('-', true, false, false), "C--"), // KP_Subtract
            (ch('0', true, false, false), "C-0"),
            (ch('0', true, false, false), "C-0"), // KP_0
            (ch('g', true, false, false), "C-g"),
            (ch('h', true, false, false), "C-h"),
            (ch('I', true, false, true), "C-S-i"),
            (nk(Return, false, false, false), "RET"),
            (nk(Return, true, false, true), "C-S-RET"),
            (nk(BackSpace, false, false, false), "DEL"),
            (nk(Escape, false, false, false), "ESC"),
            (nk(Left, false, false, false), "Left"),
            (nk(Left, false, false, true), "S-Left"),
            (ch(' ', false, false, false), "SPC"),
            (ch('<', false, true, true), "M-<"),
            (ch('>', false, true, true), "M->"),
            (ch('<', false, false, true), "<"),
            (ch('>', false, false, true), ">"),
            (ch('<', true, true, true), "C-M-<"),
            // Rust 版で足した入力
            (nk(BackTab, false, false, false), "S-TAB"),
            (nk(BackTab, true, false, false), "C-S-TAB"),
            (ch('?', true, false, false), "C-?"),
            (nk(F(5), false, false, false), "F5"),
            (nk(F(3), false, false, true), "S-F3"),
            (nk(F(4), true, false, false), "C-F4"),
            (nk(Delete, false, false, false), "Delete"),
            (nk(Home, true, false, false), "C-Home"),
            (ch(' ', true, false, true), "C-S-SPC"),
            (ch('あ', false, false, false), "あ"),
        ];
        for (input, expected) in cases {
            assert_eq!(normalize(input), expected, "{input:?}");
        }
    }

    #[test]
    fn test_normalize_modifier_only() {
        for bits in 0..8 {
            let input = KeyInput::new(Key::Modifier, bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            assert_eq!(normalize(input), "");
        }
    }

    #[test]
    fn test_all_bindings() {
        for scheme in Scheme::ALL {
            let mut table: Vec<_> = scheme.bindings().to_vec();
            table.sort();
            for (seq, command) in table {
                let mut km = Keymap::new(scheme);
                let keys: Vec<&str> = seq.split(' ').collect();
                for k in &keys[..keys.len() - 1] {
                    assert_eq!(km.feed(k).kind, ResultKind::Prefix, "{seq}");
                    assert!(km.pending());
                }
                let r = km.feed(keys[keys.len() - 1]);
                assert_eq!(
                    (r.kind, r.command, r.keys.as_str()),
                    (ResultKind::Command, Some(command), seq)
                );
                assert!(!km.pending());
            }
        }
    }

    #[test]
    fn test_table_coverage_emacs() {
        let expected = [
            "C-n", "C-p", "C-f", "C-b", "C-a", "C-e", "C-v", "C-z", "M-v", "C-s", "C-r", "C-M-r",
            "C-x C-s", "C-x C-f", "C-x C-w", "C-x k", "C-x C-c", "C-SPC", "C-w", "M-w", "C-y",
            "C-g", "C-m", "C-k", "C-d", "C-h", "C-i", "C-/", "C-_", "C-?", "C-t", "C-TAB",
            "C-PGDN", "C-S-TAB", "C-PGUP", "C-+", "C--", "C-0", "M-p", "M-<", "M->", "C-x h",
            "C-l", "F5",
        ];
        let mut got: Vec<&str> = EMACS_BINDINGS.iter().map(|(k, _)| *k).collect();
        got.sort_unstable();
        let mut exp = expected.to_vec();
        exp.sort_unstable();
        assert_eq!(got, exp);
    }

    #[test]
    fn test_table_coverage_windows() {
        let mut expected = vec![
            ("C-n", "new-tab"),
            ("C-t", "new-tab"),
            ("C-o", "find-file"),
            ("C-s", "save"),
            ("C-S-s", "write-file"),
            ("C-w", "close-tab"),
            ("C-F4", "close-tab"),
            ("C-z", "undo"),
            ("C-y", "redo"),
            ("C-S-z", "redo"),
            ("C-x", "kill-region"),
            ("C-c", "copy-region"),
            ("C-v", "yank"),
            ("C-a", "select-all"),
            ("C-f", "isearch-forward"),
            ("F3", "isearch-forward"),
            ("S-F3", "isearch-backward"),
            ("C-h", "query-replace"),
            ("ESC", "keyboard-quit"),
            ("C-TAB", "next-tab"),
            ("C-PGDN", "next-tab"),
            ("C-S-TAB", "previous-tab"),
            ("C-PGUP", "previous-tab"),
            ("C-+", "zoom-in"),
            ("C--", "zoom-out"),
            ("C-0", "zoom-reset"),
            ("M-p", "preview-markdown"),
            ("F5", "reload-file"),
        ];
        let mut got = WINDOWS_BINDINGS.to_vec();
        got.sort_unstable();
        expected.sort_unstable();
        assert_eq!(got, expected);
    }

    #[test]
    fn test_scheme_constants() {
        assert_eq!(Scheme::DEFAULT, Scheme::Emacs);
        assert_eq!(Scheme::ALL.len(), 2);
        assert_eq!(Scheme::Emacs.as_str(), "emacs");
        assert_eq!(Scheme::Windows.as_str(), "windows");
        assert_eq!(Scheme::Emacs.label(), "Emacs");
        assert_eq!(Scheme::Windows.label(), "Windows");
        let w = Scheme::Windows.minibuffer_keys();
        assert_eq!(w.next, ["F3", "C-f"]);
        assert_eq!(w.prev, ["S-F3"]);
        assert_eq!(w.edit.len(), 6);
        let e = Scheme::Emacs.minibuffer_keys();
        assert_eq!(e.finish, ["RET", "C-m"]);
        assert_eq!(e.back, ["DEL", "C-h"]);
        assert!(e.edit.is_empty());
        assert_eq!(e.confirm_quit, ["RET", "C-g"]);
        assert_eq!(e.cancel, ["C-g"]);
        assert_eq!(w.cancel, ["ESC", "C-g"]);
        assert_eq!(w.confirm_quit, ["RET", "ESC", "C-g"]);
        assert_eq!(w.finish, ["RET"]);
        assert_eq!(w.back, ["DEL"]);
        assert_eq!(e.next, ["C-s"]);
        assert_eq!(e.prev, ["C-r"]);
    }

    #[test]
    fn test_emacs_m_v_scroll_down() {
        let mut km = Keymap::default();
        assert_eq!(
            km.feed(&normalize(ch('v', false, true, false))).command,
            Some("scroll-down")
        );
        assert_eq!(km.feed("C-z").command, Some("scroll-down"));
        assert_eq!(km.feed("ESC").kind, ResultKind::Prefix);
        assert_eq!(
            feed(&mut km, "v"),
            (ResultKind::Command, Some("scroll-down"), "M-v".into())
        );
    }

    #[test]
    fn test_windows_no_prefix_keys() {
        let mut km = Keymap::new(Scheme::Windows);
        let r = km.feed("C-x");
        assert_eq!(
            (r.kind, r.command),
            (ResultKind::Command, Some("kill-region"))
        );
        assert!(!km.pending());
        let r = km.feed("ESC");
        assert_eq!(
            (r.kind, r.command),
            (ResultKind::Command, Some("keyboard-quit"))
        );
        assert!(!km.pending());
        assert_eq!(km.feed("C-k").kind, ResultKind::Passthrough);
    }

    #[test]
    fn test_windows_shift_keys() {
        let mut km = Keymap::new(Scheme::Windows);
        assert_eq!(
            km.feed(&normalize(ch('S', true, false, true))).command,
            Some("write-file")
        );
        assert_eq!(
            km.feed(&normalize(ch('s', true, false, false))).command,
            Some("save")
        );
        assert_eq!(
            km.feed(&normalize(ch('Z', true, false, true))).command,
            Some("redo")
        );
        assert_eq!(
            km.feed(&normalize(nk(NamedKey::F(3), false, false, true)))
                .command,
            Some("isearch-backward")
        );
        assert_eq!(km.feed("F3").command, Some("isearch-forward"));
    }

    #[test]
    fn test_shift_refeed_emacs() {
        let mut km = Keymap::default();
        assert_eq!(km.feed("C-S-n").command, Some("next-line"));
        assert_eq!(
            km.feed(&normalize(ch('R', true, true, true))).command,
            Some("query-replace")
        );
        km.feed("ESC");
        assert_eq!(
            feed(&mut km, "C-S-r"),
            (ResultKind::Command, Some("query-replace"), "C-M-r".into())
        );
        km.feed("C-x");
        assert_eq!(
            feed(&mut km, "C-S-s"),
            (ResultKind::Command, Some("save"), "C-x C-s".into())
        );
    }

    #[test]
    fn test_shift_refeed_no_binding_passthrough() {
        assert_eq!(
            Keymap::default().feed("C-S-q").kind,
            ResultKind::Passthrough
        );
        assert_eq!(
            Keymap::new(Scheme::Windows).feed("C-S-k").kind,
            ResultKind::Passthrough
        );
    }

    #[test]
    fn test_add_meta_shifted() {
        assert_eq!(add_meta("C-S-r").as_deref(), Some("C-M-S-r"));
    }

    #[test]
    fn test_set_scheme_cancels_pending() {
        let mut km = Keymap::default();
        km.feed("C-x");
        assert!(km.pending());
        km.set_scheme(Scheme::Windows);
        assert_eq!(km.scheme(), Scheme::Windows);
        assert!(!km.pending());
        assert_eq!(km.bindings(), WINDOWS_BINDINGS);
        km.set_scheme(normalize_scheme("bogus"));
        assert_eq!(km.scheme(), Scheme::Emacs);
        assert_eq!(km.bindings(), EMACS_BINDINGS);
        km.feed("ESC");
        km.set_scheme(Scheme::Emacs);
        assert!(!km.pending());
    }

    #[test]
    fn test_normalize_scheme() {
        assert_eq!(normalize_scheme("windows"), Scheme::Windows);
        assert_eq!(normalize_scheme("emacs"), Scheme::Emacs);
        for bad in ["x", "", "Windows", "EMACS"] {
            assert_eq!(normalize_scheme(bad), Scheme::Emacs);
        }
    }

    #[test]
    fn test_key_for() {
        use Scheme::*;
        assert_eq!(key_for(Emacs, "undo"), Some("C-/"));
        assert_eq!(key_for(Emacs, "save"), Some("C-x C-s"));
        assert_eq!(key_for(Emacs, "scroll-down"), Some("C-z"));
        assert_eq!(key_for(Windows, "quit"), None);
        assert_eq!(key_for(Windows, "new-tab"), Some("C-n"));
        assert_eq!(key_for(Windows, "close-tab"), Some("C-w"));
        assert_eq!(key_for(Windows, "redo"), Some("C-y"));
        assert_eq!(key_for(Windows, "isearch-forward"), Some("C-f"));
        assert_eq!(key_for(Windows, "write-file"), Some("C-S-s"));
        assert_eq!(key_for(normalize_scheme("bogus"), "save"), Some("C-x C-s"));
    }

    #[test]
    fn test_prefix_state_and_undefined() {
        let mut km = Keymap::default();
        assert_eq!(km.feed("C-x").kind, ResultKind::Prefix);
        assert_eq!(
            feed(&mut km, "C-q"),
            (ResultKind::Undefined, None, "C-x C-q".into())
        );
        assert!(!km.pending());
        assert_eq!(km.feed("a").kind, ResultKind::Passthrough);
    }

    #[test]
    fn test_undefined_plain_key_after_prefix() {
        let mut km = Keymap::default();
        km.feed("C-x");
        let r = km.feed("a");
        assert_eq!((r.kind, r.keys.as_str()), (ResultKind::Undefined, "C-x a"));
    }

    #[test]
    fn test_cg_after_prefix_cancels() {
        let mut km = Keymap::default();
        km.feed("C-x");
        let r = km.feed("C-g");
        assert_eq!(
            (r.kind, r.command),
            (ResultKind::Command, Some("keyboard-quit"))
        );
        assert!(!km.pending());
    }

    #[test]
    fn test_passthrough() {
        for key in ["a", "C-c", "Left", "RET", "DEL", "M-x"] {
            let r = Keymap::default().feed(key);
            assert_eq!(r.kind, ResultKind::Passthrough, "{key}");
            assert_eq!(r.command, None);
        }
    }

    #[test]
    fn test_modifier_only_does_not_cancel_prefix() {
        let mut km = Keymap::default();
        km.feed("C-x");
        for _ in 0..3 {
            let r = km.feed(&normalize(KeyInput::new(Key::Modifier, true, false, false)));
            assert_eq!(r.kind, ResultKind::Passthrough);
            assert!(km.pending());
        }
        assert_eq!(km.feed("C-s").command, Some("save"));
    }

    #[test]
    fn test_modifier_only_passthrough_without_prefix() {
        let mut km = Keymap::default();
        assert_eq!(km.feed("").kind, ResultKind::Passthrough);
        assert!(!km.pending());
    }

    #[test]
    fn test_reset() {
        let mut km = Keymap::default();
        km.feed("C-x");
        km.reset();
        assert!(!km.pending());
        assert_eq!(km.feed("C-s").command, Some("isearch-forward"));
    }

    #[test]
    fn test_end_to_end_normalized() {
        let mut km = Keymap::default();
        assert_eq!(
            km.feed(&normalize(ch('x', true, false, false))).kind,
            ResultKind::Prefix
        );
        assert_eq!(
            km.feed(&normalize(ch('s', true, false, false))).command,
            Some("save")
        );
        // Slint は '/' でも '?' でも届きうる
        assert_eq!(
            km.feed(&normalize(ch('/', true, false, true))).command,
            Some("redo")
        );
        assert_eq!(
            km.feed(&normalize(ch('?', true, false, true))).command,
            Some("redo")
        );
        assert_eq!(
            km.feed(&normalize(ch('r', true, true, true))).command,
            Some("query-replace")
        );
    }

    #[test]
    fn test_newline_and_kill_line_bindings() {
        assert_eq!(normalize(ch('m', true, false, false)), "C-m");
        assert_eq!(normalize(ch('k', true, false, false)), "C-k");
        assert_eq!(normalize(nk(NamedKey::Return, false, false, false)), "RET");
        let mut km = Keymap::default();
        assert_eq!(km.feed("C-m").command, Some("newline"));
        assert_eq!(km.feed("C-k").command, Some("kill-line"));
        assert_eq!(km.feed("RET").kind, ResultKind::Passthrough);
    }

    #[test]
    fn test_add_meta() {
        let cases = [
            ("w", Some("M-w")),
            ("W", Some("M-w")),
            ("C-r", Some("C-M-r")),
            ("C-S-TAB", Some("C-M-S-TAB")),
            ("S-Left", Some("M-S-Left")),
            ("M-w", None),
            ("C-M-r", None),
        ];
        for (key, expected) in cases {
            assert_eq!(add_meta(key).as_deref(), expected, "{key}");
        }
    }

    #[test]
    fn test_strip_shift() {
        assert_eq!(strip_shift("C-S-s").as_deref(), Some("C-s"));
        assert_eq!(strip_shift("C-M-S-r").as_deref(), Some("C-M-r"));
        assert_eq!(strip_shift("C-s"), None);
        assert_eq!(strip_shift("S-F3"), None);
        assert_eq!(strip_shift("C-S-TAB"), None);
        assert_eq!(strip_shift("s"), None);
    }

    #[test]
    fn test_esc_enters_prefix() {
        let mut km = Keymap::default();
        assert_eq!(
            feed(&mut km, "ESC"),
            (ResultKind::Prefix, None, "ESC".into())
        );
        assert!(km.pending());
        assert_eq!(km.prefix(), Some("ESC"));
    }

    #[test]
    fn test_cx_prefix_property() {
        let mut km = Keymap::default();
        km.feed("C-x");
        assert_eq!(km.prefix(), Some("C-x"));
        km.feed("C-s");
        assert_eq!(km.prefix(), None);
    }

    #[test]
    fn test_esc_meta_command() {
        let cases = [
            ("w", "copy-region", "M-w"),
            ("W", "copy-region", "M-w"),
            ("C-r", "query-replace", "C-M-r"),
            ("p", "preview-markdown", "M-p"),
            ("P", "preview-markdown", "M-p"),
            ("<", "beginning-of-buffer", "M-<"),
            (">", "end-of-buffer", "M->"),
        ];
        for (key, command, keys) in cases {
            let mut km = Keymap::default();
            km.feed("ESC");
            assert_eq!(
                feed(&mut km, key),
                (ResultKind::Command, Some(command), keys.into())
            );
            assert!(!km.pending());
        }
    }

    #[test]
    fn test_esc_undefined() {
        let mut km = Keymap::default();
        km.feed("ESC");
        assert_eq!(
            feed(&mut km, "a"),
            (ResultKind::Undefined, None, "ESC a".into())
        );
        assert!(!km.pending());
    }

    #[test]
    fn test_esc_cancel() {
        for key in ["C-g", "ESC"] {
            let mut km = Keymap::default();
            km.feed("ESC");
            assert_eq!(
                feed(&mut km, key),
                (
                    ResultKind::Command,
                    Some("keyboard-quit"),
                    format!("ESC {key}")
                )
            );
            assert!(!km.pending());
        }
    }

    #[test]
    fn test_esc_then_meta_key_undefined() {
        let mut km = Keymap::default();
        km.feed("ESC");
        assert_eq!(
            feed(&mut km, "M-w"),
            (ResultKind::Undefined, None, "ESC M-w".into())
        );
        assert!(!km.pending());
    }

    #[test]
    fn test_modifier_only_does_not_cancel_esc() {
        let mut km = Keymap::default();
        km.feed("ESC");
        for _ in 0..3 {
            let r = km.feed(&normalize(KeyInput::new(Key::Modifier, true, true, true)));
            assert_eq!(r.kind, ResultKind::Passthrough);
            assert!(km.pending());
            assert_eq!(km.prefix(), Some("ESC"));
        }
        assert_eq!(km.feed("w").command, Some("copy-region"));
    }

    #[test]
    fn test_esc_after_cx_is_undefined() {
        let mut km = Keymap::default();
        km.feed("C-x");
        assert_eq!(
            feed(&mut km, "ESC"),
            (ResultKind::Undefined, None, "C-x ESC".into())
        );
        assert!(!km.pending());
    }

    #[test]
    fn test_reset_clears_esc() {
        let mut km = Keymap::default();
        km.feed("ESC");
        km.reset();
        assert!(!km.pending());
        assert_eq!(km.prefix(), None);
        assert_eq!(km.feed("w").kind, ResultKind::Passthrough);
    }

    #[test]
    fn test_cx_after_esc_is_not_prefix() {
        let mut km = Keymap::default();
        km.feed("ESC");
        assert_eq!(
            feed(&mut km, "C-x"),
            (ResultKind::Undefined, None, "ESC C-x".into())
        );
        assert!(!km.pending());
        assert_eq!(km.feed("C-s").command, Some("isearch-forward"));
    }

    #[test]
    fn test_feed_c_h_c_i() {
        for (key, cmd) in [("C-h", "delete-backward-char"), ("C-i", "insert-tab")] {
            let r = Keymap::default().feed(key);
            assert_eq!((r.kind, r.command), (ResultKind::Command, Some(cmd)));
        }
    }

    #[test]
    fn test_shift_ctrl_x_is_prefix_in_emacs() {
        let mut km = Keymap::default();
        let r = km.feed("C-S-x");
        assert_eq!((r.kind, r.keys.as_str()), (ResultKind::Prefix, "C-x"));
        assert_eq!(
            feed(&mut km, "C-S-s"),
            (ResultKind::Command, Some("save"), "C-x C-s".into())
        );
        let mut km = Keymap::new(Scheme::Windows);
        let r = km.feed("C-S-x");
        assert_eq!(
            (r.kind, r.command),
            (ResultKind::Command, Some("kill-region"))
        );
    }

    #[test]
    fn test_reload_file_bindings() {
        fn get(t: &'static [(&'static str, &'static str)], k: &str) -> Option<&'static str> {
            t.iter().find(|(s, _)| *s == k).map(|(_, c)| *c)
        }
        assert_eq!(get(EMACS_BINDINGS, "C-l"), Some("reload-file"));
        assert_eq!(get(EMACS_BINDINGS, "F5"), Some("reload-file"));
        assert_eq!(get(WINDOWS_BINDINGS, "F5"), Some("reload-file"));
    }

    // ---- should_swallow (tkui/keys.py の方針。両方の OS で同じ) ----

    fn swallow(input: KeyInput) -> bool {
        should_swallow(&normalize(input), input)
    }

    #[test]
    fn test_should_swallow() {
        use NamedKey::*;
        // 割り当ての無い Ctrl / Alt + 文字・記号・数字・SPC は捨てる
        assert!(swallow(ch('k', true, false, false)));
        assert!(swallow(ch('o', true, false, false)));
        assert!(swallow(ch('K', true, false, true)));
        assert!(swallow(ch('x', false, true, false)));
        assert!(swallow(ch(' ', false, true, false)));
        assert!(swallow(ch('5', true, false, false)));
        assert!(swallow(ch(';', true, false, false)));
        // C-c は編集領域のコピーに任せる
        assert!(!swallow(ch('c', true, false, false)));
        // AltGr (Ctrl+Alt の印字文字) は入力する
        assert!(!swallow(ch('@', true, true, false)));
        assert!(!swallow(ch('{', true, true, false)));
        // Ctrl+Alt でも空白と制御文字は捨てる
        assert!(swallow(ch(' ', true, true, false)));
        // 名前付きキーは Ctrl / Alt が付いても任せる
        assert!(!swallow(nk(Left, true, false, false)));
        assert!(!swallow(nk(Home, true, false, true)));
        assert!(!swallow(nk(Delete, true, false, false)));
        assert!(!swallow(nk(BackSpace, false, true, false)));
        assert!(!swallow(nk(Return, true, false, false)));
        assert!(!swallow(nk(F(2), false, true, false)));
        assert!(!swallow(nk(Tab, true, false, false)));
        // 修飾子なしは任せる。ただし S-TAB は捨てる
        assert!(!swallow(ch('a', false, false, false)));
        assert!(!swallow(ch('A', false, false, true)));
        assert!(!swallow(nk(Left, false, false, true)));
        assert!(!swallow(nk(Tab, false, false, false)));
        assert!(swallow(nk(Tab, false, false, true)));
        assert!(swallow(nk(BackTab, false, false, false)));
    }

    // ---- ヘルプ ----

    #[test]
    fn test_help_text() {
        let e = help_text(Scheme::Emacs);
        let lines: Vec<&str> = e.lines().collect();
        assert_eq!(lines[0], "キー操作 (Emacs: C- = Ctrl, M- = Alt)");
        assert_eq!(lines[1], "M-<キー> は、ESC+<キー> で代替可能です。");
        assert_eq!(lines[2], "");
        assert_eq!(lines[3], "C-n        下の行へ移動");
        // 表示名の無いコマンドはコマンド名を出す
        assert!(lines.contains(&"C-m        newline"));
        assert!(lines.contains(&"C-x C-s    保存"));
        assert_eq!(lines.len(), 3 + EMACS_BINDINGS.len() + 4);
        let n = lines.len();
        assert_eq!(lines[n - 4], "");
        assert_eq!(lines[n - 3], "マウス");
        assert_eq!(
            lines[n - 1],
            "  右クリックでクリップボードの文字列をカーソル位置に貼り付ける"
        );
        let w = help_text(Scheme::Windows);
        let lines: Vec<&str> = w.lines().collect();
        assert_eq!(
            lines[0],
            "キー操作 (Windows: C- = Ctrl, M- = Alt, S- = Shift)"
        );
        assert_eq!(lines[1], "");
        assert_eq!(lines[2], "C-n        新しいタブ");
        assert_eq!(lines.len(), 2 + WINDOWS_BINDINGS.len() + 4);
    }

    #[test]
    fn test_command_labels_cover_tables() {
        // 表にあるコマンドで表示名が無いのは、元の版と同じ newline と kill-line だけ
        for scheme in Scheme::ALL {
            for (_, cmd) in scheme.bindings() {
                if !matches!(*cmd, "newline" | "kill-line") {
                    assert_ne!(command_label(cmd), *cmd, "{cmd}");
                }
            }
        }
    }

    /// README.md のキー表が、この表 (`EMACS_BINDINGS` / `WINDOWS_BINDINGS`) と順序も含めて一致する。
    /// 表は「### Emacs 風 (既定)」「### Windows 風」の見出しの下にある `| キー | コマンド | 動作 |` の行。
    #[test]
    fn readme_key_tables_match_keymap() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../README.md");
        let readme = std::fs::read_to_string(path).expect("README.md");
        for (heading, scheme) in [
            ("### Emacs 風", Scheme::Emacs),
            ("### Windows 風", Scheme::Windows),
        ] {
            let section = readme
                .split(heading)
                .nth(1)
                .unwrap_or_else(|| panic!("README.md に {heading} が無い"))
                .split("\n#")
                .next()
                .unwrap();
            let rows: Vec<(String, String, String)> = section
                .lines()
                .filter(|l| l.starts_with("| ") && !l.starts_with("| キー"))
                .map(|l| {
                    let c: Vec<&str> = l.trim_matches('|').split('|').map(str::trim).collect();
                    assert_eq!(c.len(), 3, "{l}");
                    (c[0].to_string(), c[1].to_string(), c[2].to_string())
                })
                .collect();
            let want: Vec<(String, String, String)> = scheme
                .bindings()
                .iter()
                .map(|(k, c)| (k.to_string(), c.to_string(), command_label(c).to_string()))
                .collect();
            assert_eq!(rows, want, "README.md の {heading} の表が keymap と違う");
        }
    }
}
