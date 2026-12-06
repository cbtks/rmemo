//! 画面の状態と、キーの振り分け、コマンドの実行 (コントローラ)。
//!
//! - [`App`] が、開いているタブ (文書 `Editor` と表示行のキャッシュ)、キーマップ、クリップボード、
//!   外観などの状態を持つ。Slint のコールバックは [`App::install`] で `App` のメソッドに結ぶ。
//! - 画面への反映は `view.rs` (編集領域)、`tabs.rs` (タブの帯)、マウスは `mouse.rs`。
//! - キーを受ける順は元の `window.py` と同じ: 修飾キーだけは何もしない → 変換中 (preedit) は IME に
//!   任せる → ミニバッファ (S13 が使う) → エコーを消す → `Keymap::feed` (待ち / 未定義 / コマンド /
//!   passthrough)。passthrough は割り当ての無い文字や矢印キーで、ここで既定の編集をする。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use memo_core::editor::{CommandCtx, Editor, Outcome};
use memo_core::keymap::{Key, KeyInput, Keymap, NamedKey, ResultKind, Scheme};
use memo_core::keymap::{command_label, normalize, should_swallow};
use memo_core::layout::{Layout, Scroll};
use memo_core::osdep;
use memo_core::selection;
use memo_core::storage::{ZOOM_MAX, ZOOM_MIN};
use memo_core::theme::{Appearance, DARK, LIGHT, Palette, Rgb};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};

use crate::clipboard::Clipboard;
use crate::keys::key_input;
use crate::metrics::Metrics;
use crate::{MainWindow, Pal, RowData, TabItem};

/// 基準の文字の大きさ (pt)。ズームはこれに足す。
pub const BASE_PT: i32 = 11;
/// pt から論理 px への倍率 (96 dpi)。
const PX_PER_PT: f32 = 96.0 / 72.0;
/// 本文の左右の余白 (px)。
pub const PAD: f32 = 6.0;
/// スクロールバーの幅 (px)。
pub const BAR_W: f32 = 12.0;

/// 起動時の設定 (S12 が session.json から作る)。
#[derive(Debug, Clone)]
pub struct Settings {
    pub font: String,
    pub zoom: i32,
    pub wrap: bool,
    pub appearance: Appearance,
    pub scheme: Scheme,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            font: osdep::default_font_here().to_string(),
            zoom: 0,
            wrap: false,
            appearance: Appearance::System,
            scheme: Scheme::DEFAULT,
        }
    }
}

/// 1 つのタブ。文書と、その表示の状態。
pub struct Tab {
    pub ed: Editor,
    pub layout: Layout,
    /// 一番上に出す表示行。
    pub top: Scroll,
    /// 横スクロール (折り返しなしのとき)。
    pub hscroll: f32,
    /// 上下の移動で保つ x (表示行の左端から)。
    pub goal_x: Option<f32>,
    /// これまでに見た表示行の幅の最大 (横スクロールバーの長さの見積もり)。
    pub max_row_w: f32,
    /// 検索の一致の強調 (S13 が設定する)。
    pub hit: Option<(usize, usize)>,
}

impl Tab {
    pub fn new(ed: Editor) -> Self {
        Tab {
            ed,
            layout: Layout::new(),
            top: Scroll::default(),
            hscroll: 0.0,
            goal_x: None,
            max_row_w: 0.0,
            hit: None,
        }
    }
}

/// IME の変換中の文字。`sel` は winit の `Ime::Preedit` が渡す範囲 (`text` の中のバイト位置)。
#[derive(Debug, Clone, Default)]
pub struct Preedit {
    pub text: String,
    pub sel: Option<(usize, usize)>,
}

/// ドラッグの粒度 (クリックの回数)。
#[derive(Debug, Clone, Copy)]
pub enum Drag {
    /// 文字単位。`anchor` が固定する側。
    Char { anchor: usize },
    /// 単語単位 (ダブルクリック)。
    Word { lo: usize, hi: usize },
    /// 行単位 (トリプルクリック)。
    Line { lo: usize, hi: usize },
}

pub struct App {
    pub(crate) ui: Weak<MainWindow>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) cur: usize,
    pub(crate) keymap: Keymap,
    pub(crate) clipboard: Clipboard,
    pub(crate) metrics: Metrics,
    pub(crate) model: Rc<VecModel<RowData>>,
    pub(crate) tab_model: Rc<VecModel<TabItem>>,
    pub(crate) all_tab_model: Rc<VecModel<TabItem>>,
    /// エコーエリアのメッセージ。
    pub(crate) echo: String,
    pub(crate) font: String,
    pub(crate) zoom: i32,
    pub(crate) wrap: bool,
    pub(crate) appearance: Appearance,
    pub(crate) preedit: Preedit,
    /// 表示している行 (クリックの位置の判定用)。
    pub(crate) visible: Vec<memo_core::layout::RowSpan>,
    /// 今の一覧の最初の表示行の y (px)。
    pub(crate) gutter_w: f32,
    pub(crate) drag: Option<Drag>,
    pub(crate) last_click: Option<(Instant, f32, f32, u8)>,
    // タブの帯
    pub(crate) strip_first: usize,
    pub(crate) strip_follow: bool,
    pub(crate) tab_widths: HashMap<String, f32>,
    pub(crate) last_tabs: Vec<(String, u32, bool, usize)>,
    // ミニバッファ (S13 が使う)
    pub(crate) mb_visible: bool,
    /// 終了が求められた (S12 が確認の後で閉じる)。
    pub quit_requested: bool,
}

/// 文字を打つ以外のキー (変換中の文字を受けるときなど) で、制御文字を除いた文字列。
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

fn rgb(c: Rgb) -> slint::Color {
    slint::Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl App {
    /// `ui` に結んで、最初の空のタブを開く。
    pub fn install(ui: &MainWindow, clipboard: Clipboard, settings: Settings) -> Rc<RefCell<App>> {
        let model = Rc::new(VecModel::<RowData>::default());
        let tab_model = Rc::new(VecModel::<TabItem>::default());
        let all_tab_model = Rc::new(VecModel::<TabItem>::default());
        ui.set_rows(ModelRc::from(model.clone()));
        ui.set_tabs(ModelRc::from(tab_model.clone()));
        ui.set_all_tabs(ModelRc::from(all_tab_model.clone()));
        let metrics = Metrics::new(ui);
        let app = Rc::new(RefCell::new(App {
            ui: ui.as_weak(),
            tabs: vec![Tab::new(Editor::new_blank())],
            cur: 0,
            keymap: Keymap::new(settings.scheme),
            clipboard,
            metrics,
            model,
            tab_model,
            all_tab_model,
            echo: String::new(),
            font: settings.font.clone(),
            zoom: settings.zoom.clamp(ZOOM_MIN as i32, ZOOM_MAX as i32),
            wrap: settings.wrap,
            appearance: settings.appearance,
            preedit: Preedit::default(),
            visible: Vec::new(),
            gutter_w: 40.0,
            drag: None,
            last_click: None,
            strip_first: 0,
            strip_follow: true,
            tab_widths: HashMap::new(),
            last_tabs: Vec::new(),
            mb_visible: false,
            quit_requested: false,
        }));
        {
            let mut a = app.borrow_mut();
            a.apply_font(ui);
            a.apply_palette(ui);
        }
        Self::connect(ui, &app);
        ui.invoke_focus_editor();
        app.borrow_mut().refresh(true);
        app
    }

    /// Slint のコールバックを結ぶ。
    fn connect(ui: &MainWindow, app: &Rc<RefCell<App>>) {
        macro_rules! on {
            ($setter:ident, |$a:ident $(, $p:ident)*| $body:expr) => {{
                let app = app.clone();
                ui.$setter(move |$($p),*| {
                    if let Ok(mut $a) = app.try_borrow_mut() {
                        $body
                    }
                });
            }};
        }
        {
            let app = app.clone();
            ui.on_key(move |text, ctrl, alt, shift, meta| {
                app.try_borrow_mut()
                    .map_or(true, |mut a| a.on_key(&text, ctrl, alt, shift, meta))
            });
        }
        on!(on_typed, |a, t| a.on_typed(&t));
        on!(on_left_pressed, |a, x, y, shift| a
            .on_left_pressed(x, y, shift));
        on!(on_dragged, |a, x, y| a.on_dragged(x, y));
        on!(on_left_released, |a| a.on_left_released());
        on!(on_right_pressed, |a| a.on_right_pressed());
        on!(on_wheel, |a, dx, dy| a.on_wheel(dx, dy));
        on!(on_vscroll_to, |a, p| a.on_vscroll_to(p));
        on!(on_hscroll_to, |a, p| a.on_hscroll_to(p));
        on!(on_vpage, |a, d| a.on_vpage(d));
        on!(on_hpage, |a, d| a.on_hpage(d));
        on!(on_viewport_changed, |a| a.refresh(false));
        on!(on_tab_select, |a, i| a.select_tab(i as usize));
        on!(on_tab_close, |a, i| a.close_tab(i as usize));
        on!(on_tab_new, |a| a.new_tab());
        on!(on_tab_scroll_left, |a| a.scroll_tabs(-1));
        on!(on_tab_scroll_right, |a| a.scroll_tabs(1));
        on!(on_tab_wheel, |a, dy| a.scroll_tabs(if dy > 0.0 {
            -1
        } else {
            1
        }));
        on!(on_tab_resized, |a| {
            a.strip_follow = true;
            a.refresh(false)
        });
        on!(on_system_dark_changed, |a| a.on_system_dark_changed());
        on!(on_command, |a, name| a.run_command(&name));
        on!(on_set_appearance, |a, n| a.set_appearance(match n {
            1 => Appearance::Light,
            2 => Appearance::Dark,
            _ => Appearance::System,
        }));
        on!(on_mb_edited, |a| a.on_minibuffer_edited());
    }

    // ---- 現在のタブ ----

    #[cfg(test)]
    pub fn tab(&self) -> &Tab {
        &self.tabs[self.cur]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.cur]
    }

    pub fn ed(&self) -> &Editor {
        &self.tabs[self.cur].ed
    }

    #[cfg(test)]
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    #[cfg(test)]
    pub fn current_index(&self) -> usize {
        self.cur
    }

    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn echo_message(&self) -> &str {
        &self.echo
    }

    pub fn set_echo(&mut self, msg: impl Into<String>) {
        self.echo = msg.into();
    }

    // ---- 設定 ----

    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn font(&self) -> &str {
        &self.font
    }

    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn zoom(&self) -> i32 {
        self.zoom
    }

    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn wrap(&self) -> bool {
        self.wrap
    }

    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn scheme(&self) -> Scheme {
        self.keymap.scheme()
    }

    /// キーアサインを切り替える (S14 のメニューが使う)。
    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn set_scheme(&mut self, scheme: Scheme) {
        self.keymap.set_scheme(scheme);
    }

    /// 文字の大きさ (論理 px)。
    fn font_px(&self) -> f32 {
        (BASE_PT + self.zoom) as f32 * PX_PER_PT
    }

    /// 選んだフォントが入っていなければ等幅フォントで代用する (保存してある名前は書き換えない)。
    fn effective_font(&self, ui: &MainWindow) -> String {
        let is_mono = |name: &str| -> bool {
            ui.set_font_name(name.into());
            ui.set_measure_text("iiiiiiiiii".into());
            let a = ui.get_m_w();
            ui.set_measure_text("WWWWWWWWWW".into());
            let b = ui.get_m_w();
            (a - b).abs() < 0.5
        };
        if is_mono(&self.font) {
            self.font.clone()
        } else if is_mono("monospace") {
            "monospace".to_string()
        } else {
            self.font.clone()
        }
    }

    /// フォントと大きさを画面に反映し、文字幅のキャッシュを捨てる。
    pub(crate) fn apply_font(&mut self, ui: &MainWindow) {
        ui.set_font_px(self.font_px());
        let family = self.effective_font(ui);
        ui.set_font_name(family.into());
        self.metrics.reset();
        ui.set_lh(self.metrics.lh);
        for t in &mut self.tabs {
            t.layout.clear();
            t.max_row_w = 0.0;
        }
    }

    /// フォントのファミリーを変える (S14 のダイアログが使う)。
    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn set_font(&mut self, font: &str) {
        self.font = font.to_string();
        if let Some(ui) = self.ui.upgrade() {
            self.apply_font(&ui);
        }
        self.refresh(true);
    }

    /// ズームを変える (範囲は -5..=20)。
    pub fn set_zoom(&mut self, zoom: i32) {
        self.zoom = zoom.clamp(ZOOM_MIN as i32, ZOOM_MAX as i32);
        if let Some(ui) = self.ui.upgrade() {
            self.apply_font(&ui);
        }
        self.refresh(true);
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
        self.tab_mut().hscroll = 0.0;
        self.refresh(true);
    }

    /// 外観を変える (システムに合わせる / ライト / ダーク)。
    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        if let Some(ui) = self.ui.upgrade() {
            self.apply_palette(&ui);
        }
    }

    /// 今の外観が暗いか。
    pub fn is_dark(&self) -> bool {
        let sys = self.ui.upgrade().map(|ui| ui.get_system_dark());
        self.appearance.resolve_dark(sys)
    }

    fn on_system_dark_changed(&mut self) {
        if self.appearance == Appearance::System
            && let Some(ui) = self.ui.upgrade()
        {
            self.apply_palette(&ui);
        }
    }

    pub(crate) fn apply_palette(&mut self, ui: &MainWindow) {
        let p: Palette = if self.is_dark() { DARK } else { LIGHT };
        let g = ui.global::<Pal>();
        g.set_bg(rgb(p.bg));
        g.set_fg(rgb(p.fg));
        g.set_sel_bg(rgb(p.sel_bg));
        g.set_cursor(rgb(p.cursor));
        g.set_ln_bg(rgb(p.ln_bg));
        g.set_ln_fg(rgb(p.ln_fg));
        g.set_ln_cur_bg(rgb(p.ln_cur_bg));
        g.set_ln_cur_fg(rgb(p.ln_cur_fg));
        g.set_bar_bg(rgb(p.bar_bg));
        g.set_bar_fg(rgb(p.bar_fg));
        g.set_tab_bg(rgb(p.tab_bg));
        g.set_tab_sel_bg(rgb(p.tab_sel_bg));
        g.set_tab_fg(rgb(p.tab_fg));
        g.set_trough(rgb(p.trough));
        g.set_scroll(rgb(p.scroll));
        g.set_scroll_active(rgb(p.scroll_active));
        g.set_border(rgb(p.border));
        g.set_entry_bg(rgb(p.entry_bg));
        g.set_close_fg(rgb(p.close_fg));
        g.set_close_hot_fg(rgb(p.close_hot_fg));
        g.set_close_hot_bg(rgb(p.close_hot_bg));
        g.set_hit_bg(rgb(p.search_hit_bg));
        g.set_pre_bg(rgb(p.preedit_bg));
    }

    // ---- キー ----

    /// `FocusScope` の `capture-key-pressed` から呼ぶ。処理した (または捨てた) なら true。
    /// false なら Slint の既定の処理 (見えない `TextInput` と IME) に任せる。
    pub fn on_key(&mut self, text: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> bool {
        let Some(input) = key_input(text, ctrl, alt, shift) else {
            return false;
        };
        if input.key == Key::Modifier {
            return true;
        }
        // 変換中は IME にそのまま通す
        if !self.preedit.text.is_empty() {
            return false;
        }
        // Super キーとの組み合わせは OS のもの。文字を入れない
        if meta {
            return true;
        }
        let key = normalize(input);
        if self.mb_visible {
            return self.minibuffer_key(&key, input);
        }
        self.echo.clear();
        let res = self.keymap.feed(&key);
        match res.kind {
            ResultKind::Prefix => self.set_echo(format!("{}-", res.keys)),
            ResultKind::Undefined => self.set_echo(format!("{} は未定義です", res.keys)),
            ResultKind::Command => {
                if let Some(c) = res.command {
                    self.run_command(c);
                }
            }
            ResultKind::Passthrough => self.passthrough(input, &key, text),
        }
        self.refresh(false);
        true
    }

    /// ミニバッファを使っているときのキー (S13 が置き換える)。いまは C-g / ESC で閉じるだけで、
    /// そのほかは入力欄の編集に任せる。
    pub(crate) fn minibuffer_key(&mut self, key: &str, _input: KeyInput) -> bool {
        if self.keymap.scheme().minibuffer_keys().cancel.contains(&key) {
            self.hide_minibuffer();
            return true;
        }
        false
    }

    fn on_minibuffer_edited(&mut self) {}

    /// ミニバッファを出す。入力欄にフォーカスが移る。
    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn show_minibuffer(&mut self, label: &str, text: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mb_label(label.into());
            ui.set_mb_text(text.into());
            ui.set_mb_visible(true);
        }
        self.mb_visible = true;
    }

    /// ミニバッファを隠して、編集領域にフォーカスを戻す。
    pub fn hide_minibuffer(&mut self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mb_visible(false);
            ui.invoke_focus_editor();
        }
        self.mb_visible = false;
    }

    #[cfg(test)]
    pub fn minibuffer_visible(&self) -> bool {
        self.mb_visible
    }

    /// キーマップに割り当ての無いキー。既定の編集をする。
    fn passthrough(&mut self, input: KeyInput, key: &str, text: &str) {
        if should_swallow(key, input) {
            return;
        }
        match input.key {
            Key::Char(_) => {
                if key == "C-c" {
                    // Emacs 風の C-c は、選択のコピー (編集領域の既定の動作)
                    if let Some(t) = self.ed().selected_text() {
                        self.copy_to_clipboard(&t);
                    }
                    return;
                }
                let t = printable(text);
                if !t.is_empty() {
                    self.edit_type(&t);
                }
            }
            Key::Named(n) => self.named_key(n, input),
            Key::Modifier => {}
        }
    }

    /// 文字を入れる (キー入力と IME の確定)。
    pub(crate) fn edit_type(&mut self, text: &str) {
        self.tab_mut().ed.reset_kill_append();
        self.tab_mut().goal_x = None;
        self.tab_mut().ed.type_text(text);
        self.refresh(true);
    }

    /// IME の確定した文字 (見えない `TextInput` の `edited`)。
    pub(crate) fn on_typed(&mut self, text: &str) {
        let t: String = text.chars().filter(|&c| c != '\r' && c != '\0').collect();
        if t.is_empty() {
            return;
        }
        self.echo.clear();
        self.edit_type(&t);
    }

    fn named_key(&mut self, n: NamedKey, input: KeyInput) {
        let (shift, ctrl) = (input.shift, input.ctrl);
        match n {
            NamedKey::Left | NamedKey::Right => {
                let right = n == NamedKey::Right;
                let ed = &mut self.tabs[self.cur].ed;
                ed.reset_kill_append();
                if !shift
                    && !ctrl
                    && let Some((s, e)) = ed.selection()
                {
                    ed.set_cursor(if right { e } else { s });
                } else {
                    let p = if ctrl {
                        if right {
                            selection::word_end(ed, ed.cursor())
                        } else {
                            selection::word_start(ed, ed.cursor())
                        }
                    } else if right {
                        ed.next_boundary(ed.cursor())
                    } else {
                        ed.prev_boundary(ed.cursor())
                    };
                    ed.move_to(p, shift);
                }
                self.tab_mut().goal_x = None;
                self.refresh(true);
            }
            NamedKey::Up | NamedKey::Down => {
                self.move_vertical(n == NamedKey::Down, shift);
            }
            NamedKey::Home | NamedKey::End => {
                let end = n == NamedKey::End;
                let p = if ctrl {
                    if end { self.ed().len() } else { 0 }
                } else {
                    self.row_edge(end)
                };
                self.move_cursor(p, shift);
            }
            NamedKey::PageUp | NamedKey::PageDown => {
                self.page(n == NamedKey::PageDown, shift);
            }
            NamedKey::BackSpace => self.run_editor_command("delete-backward-char"),
            NamedKey::Delete => {
                if self.tab_mut().ed.delete_selection() {
                    self.tab_mut().goal_x = None;
                    self.refresh(true);
                } else {
                    self.run_editor_command("delete-char");
                }
            }
            NamedKey::Return => self.edit_type("\n"),
            NamedKey::Tab => self.run_editor_command("insert-tab"),
            NamedKey::Escape | NamedKey::BackTab | NamedKey::Insert | NamedKey::F(_) => {}
        }
    }

    /// 現在の表示行の先頭 / 末尾 (Home / End)。
    fn row_edge(&mut self, end: bool) -> usize {
        let App {
            tabs, cur, metrics, ..
        } = self;
        let t = &mut tabs[*cur];
        let mut w = |c: char| metrics.w(c);
        let sp = t.layout.locate(&t.ed, t.ed.cursor(), &mut w);
        if !end {
            sp.start
        } else if sp.last || sp.end <= sp.start {
            sp.end
        } else {
            sp.end - 1
        }
    }

    pub(crate) fn move_cursor(&mut self, pos: usize, extend: bool) {
        let t = self.tab_mut();
        t.ed.reset_kill_append();
        t.ed.move_to(pos, extend);
        t.goal_x = None;
        self.refresh(true);
    }

    /// 表示行を 1 つ上 / 下へ (C-n / C-p / ↑ / ↓)。
    pub(crate) fn move_vertical(&mut self, down: bool, extend: bool) {
        let App {
            tabs, cur, metrics, ..
        } = self;
        let t = &mut tabs[*cur];
        let mut w = |c: char| metrics.w(c);
        t.ed.reset_kill_append();
        let (p, gx) = t
            .layout
            .move_vertical(&t.ed, t.ed.cursor(), t.goal_x, down, &mut w);
        t.ed.move_to(p, extend);
        t.goal_x = Some(gx);
        self.refresh(true);
    }

    /// 1 ページぶん動く (C-v / M-v / PageDown / PageUp)。画面の中での位置を保つ。
    pub(crate) fn page(&mut self, down: bool, extend: bool) {
        let nrows = self.visible_rows();
        let n = nrows.saturating_sub(1).max(1);
        let App {
            tabs, cur, metrics, ..
        } = self;
        let t = &mut tabs[*cur];
        let mut w = |c: char| metrics.w(c);
        t.ed.reset_kill_append();
        let mut pos = t.ed.cursor();
        let mut gx = t.goal_x;
        for _ in 0..n {
            let (p, g) = t.layout.move_vertical(&t.ed, pos, gx, down, &mut w);
            if p == pos {
                break;
            }
            pos = p;
            gx = Some(g);
        }
        let delta = if down { n as i64 } else { -(n as i64) };
        t.top = t.layout.step(&t.ed, t.top, delta, &mut w);
        t.top = t.layout.clamp_top(&t.ed, t.top, nrows, &mut w);
        t.ed.move_to(pos, extend);
        t.goal_x = gx;
        self.refresh(false);
        // カーソルが画面の外に出たら (端で止まったとき) 見える位置に直す
        self.refresh(true);
    }

    /// 画面に出る表示行の数。
    pub(crate) fn visible_rows(&self) -> usize {
        self.ui.upgrade().map_or(20, |ui| {
            let h = ui.get_view_h();
            ((h / self.metrics.lh).floor() as usize).max(1)
        })
    }

    // ---- コマンド ----

    fn copy_to_clipboard(&mut self, text: &str) {
        if let Err(e) = self.clipboard.set_text(text) {
            self.set_echo(format!("クリップボードに書けません: {e}"));
        }
    }

    /// キーマップのコマンド名で実行する (キーとメニューの両方から)。
    pub fn run_command(&mut self, name: &str) {
        if self.keymap.pending() {
            // メニューから実行したときに C-x / ESC 待ちとその表示を残さない
            self.keymap.reset();
            self.echo.clear();
        }
        if name != "kill-line" {
            self.tab_mut().ed.reset_kill_append();
        }
        let extend = self.ed().mark_active();
        match name {
            "next-line" => return self.move_vertical(true, extend),
            "previous-line" => return self.move_vertical(false, extend),
            "scroll-up" => return self.page(true, extend),
            "scroll-down" => return self.page(false, extend),
            "new-tab" => self.new_tab(),
            "next-tab" => self.switch_tab(1),
            "previous-tab" => self.switch_tab(-1),
            // TODO(S12): 変更があれば保存の確認を出す
            "close-tab" => self.close_tab(self.cur),
            "zoom-in" => self.set_zoom(self.zoom + 1),
            "zoom-out" => self.set_zoom(self.zoom - 1),
            "zoom-reset" => self.set_zoom(0),
            "toggle-wrap" => self.set_wrap(!self.wrap),
            "keyboard-quit" => {
                // ミニバッファを使っているなら閉じる (検索の取り消しは S13)
                if self.mb_visible {
                    self.hide_minibuffer();
                }
                self.run_editor_command(name);
            }
            // TODO(S12): 変更があれば確認を出してから閉じる
            "quit" => {
                self.quit_requested = true;
                let _ = slint::quit_event_loop();
            }
            // 後のステップで実装するもの
            "save" | "find-file" | "write-file" | "reload-file" | "isearch-forward"
            | "isearch-backward" | "query-replace" | "preview-markdown" | "help" | "font" => {
                self.set_echo(format!("{} は未実装です", command_label(name)));
            }
            _ => self.run_editor_command(name),
        }
        self.refresh(true);
    }

    /// `Editor` が持つコマンドを実行して、結果 (メッセージ、クリップボード) を反映する。
    pub(crate) fn run_editor_command(&mut self, name: &str) {
        let scheme = self.keymap.scheme();
        let clip: Option<String> = if name == "yank" {
            match self.clipboard.get_text() {
                Ok(t) => t,
                Err(e) => {
                    self.set_echo(format!("クリップボードを読めません: {e}"));
                    return;
                }
            }
        } else {
            None
        };
        let ctx = CommandCtx::new(scheme).with_clipboard(clip.as_deref());
        let outcome = self.tabs[self.cur].ed.run_command(name, &ctx);
        let Some(o) = outcome else {
            return;
        };
        self.tab_mut().goal_x = None;
        let scroll = o.scroll;
        self.apply_outcome(o);
        self.refresh(scroll);
    }

    pub(crate) fn apply_outcome(&mut self, o: Outcome) {
        if let Some(m) = o.message {
            self.set_echo(m);
        }
        if let Some(t) = o.clipboard {
            self.copy_to_clipboard(&t);
        }
    }

    // ---- タブ ----

    pub fn new_tab(&mut self) {
        self.tabs.push(Tab::new(Editor::new_blank()));
        self.cur = self.tabs.len() - 1;
        self.after_tab_change();
    }

    /// 開いているタブに文書を足して選ぶ (S12 のファイルを開く処理が使う)。
    #[allow(dead_code)] // S12 / S13 / S14 が使う
    pub fn add_tab(&mut self, ed: Editor) {
        self.tabs.push(Tab::new(ed));
        self.cur = self.tabs.len() - 1;
        self.after_tab_change();
    }

    pub fn select_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.cur = i;
            self.after_tab_change();
        }
    }

    fn switch_tab(&mut self, delta: isize) {
        let n = self.tabs.len() as isize;
        self.cur = (self.cur as isize + delta).rem_euclid(n) as usize;
        self.after_tab_change();
    }

    /// タブを閉じる。最後のタブなら空のタブを作る。
    pub fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(Editor::new_blank()));
            self.cur = 0;
        } else if self.cur > i || self.cur >= self.tabs.len() {
            self.cur = self.cur.saturating_sub(1).min(self.tabs.len() - 1);
        }
        self.after_tab_change();
    }

    fn after_tab_change(&mut self) {
        self.strip_follow = true;
        self.drag = None;
        self.echo.clear();
        self.refresh(true);
        if let Some(ui) = self.ui.upgrade() {
            ui.invoke_focus_editor();
        }
    }

    // ---- IME ----

    /// winit の `Ime::Preedit` を受ける。空の文字列で変換中でなくなる。
    pub fn set_preedit(&mut self, text: String, sel: Option<(usize, usize)>) {
        if self.preedit.text == text && self.preedit.sel == sel {
            return;
        }
        self.preedit = Preedit { text, sel };
        self.refresh(true);
    }

    pub fn preedit_active(&self) -> bool {
        !self.preedit.text.is_empty()
    }
}
