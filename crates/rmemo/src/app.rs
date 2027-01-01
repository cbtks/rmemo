//! 画面の状態と、キーの振り分け、コマンドの実行 (コントローラ)。
//!
//! - [`App`] が、開いているタブ (文書 `Editor` と表示行のキャッシュ)、キーマップ、クリップボード、
//!   外観などの状態を持つ。Slint のコールバックは [`App::install`] で `App` のメソッドに結ぶ。
//! - 画面への反映は `view.rs` (編集領域)、`tabs.rs` (タブの帯)、マウスは `mouse.rs`。
//! - キーを受ける順は元の `window.py` と同じ: 修飾キーだけは何もしない → 変換中 (preedit) は IME に
//!   任せる → ミニバッファ (S13 が使う) → エコーを消す → `Keymap::feed` (待ち / 未定義 / コマンド /
//!   passthrough)。passthrough は割り当ての無い文字や矢印キーで、ここで既定の編集をする。

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak as RcWeak};
use std::time::Instant;

use memo_core::editor::{CommandCtx, Editor, Outcome};
use memo_core::instance::Server;
use memo_core::keymap::{Key, KeyInput, Keymap, NamedKey, ResultKind, Scheme};
use memo_core::keymap::{cancels_remote, normalize, should_swallow};
use memo_core::layout::{Layout, Scroll};
use memo_core::osdep::{self, Association, Env, Os};
use memo_core::selection;
use memo_core::storage::{self, HtmlMode, Storage, ZOOM_MAX, ZOOM_MIN};
use memo_core::theme::{Appearance, DARK, LIGHT, Palette, Rgb};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};

use crate::clipboard::Clipboard;
use crate::dialogs::Dialogs;
use crate::isearch_ui::SearchUi;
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

/// 起動時の設定 (session.json の復元 (`restore_session`) が上書きする)。
#[derive(Debug, Clone)]
pub struct Settings {
    pub font: String,
    pub zoom: i32,
    pub wrap: bool,
    pub appearance: Appearance,
    pub scheme: Scheme,
    pub preview_html: HtmlMode,
    pub preview_line_numbers: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            font: osdep::default_font_here().to_string(),
            zoom: 0,
            wrap: false,
            appearance: Appearance::System,
            scheme: Scheme::DEFAULT,
            preview_html: HtmlMode::Safe,
            preview_line_numbers: true,
        }
    }
}

/// URL をブラウザで開く関数 (本物は `osdep::open_url`)。
pub type UrlOpener = Rc<dyn Fn(&str) -> std::io::Result<()>>;

/// ファイルに関連付けられたアプリを調べる関数 (本物は `osdep::association`)。
pub type AssociationProbe = Rc<dyn Fn(&Path) -> Association>;

/// ファイルを関連付けられたアプリで開く関数 (本物は `osdep::open_associated`)。
pub type FileOpener = Rc<dyn Fn(&Path) -> std::io::Result<()>>;

/// `App` の外の世界との接点 (テストで差し替える)。
pub struct Services {
    pub clipboard: Clipboard,
    /// データの場所 (無名メモと session.json)。
    pub storage: Storage,
    pub dialogs: Rc<dyn Dialogs>,
    pub os: Os,
    /// 環境変数と home (mermaid.min.js の場所とプレビューの一時ディレクトリの場所を決める)。
    pub env: Env,
    /// ブラウザで URL を開く (テストでは差し替える。実際には `osdep::open_url`)。
    pub open_url: UrlOpener,
    /// 関連付けられたアプリを調べる (テストでは差し替える。実際には `osdep::association`)。
    pub association: AssociationProbe,
    /// 関連付けられたアプリで開く (テストでは差し替える。実際には `osdep::open_associated`)。
    pub open_associated: FileOpener,
    /// 導入済みのフォントのファミリーの一覧 (テストでは差し替える)。
    pub fonts: Rc<dyn Fn() -> Vec<crate::fontdlg::FontEntry>>,
    /// リモートの接続の設定 (ワーカーのスレッドは、初めてリモートを使うときに作る)。
    pub remote: memo_core::remote::RemoteOptions,
    /// 終了するときの窓の状態 (最大化かどうかと位置) を取る (本物は `placement::end_state`。テストでは差し替える)。
    pub end_state: crate::placement::EndStateProbe,
}

/// `App` を後から動かす手がかり。ダイアログの答えや timer のように、`App` を借りていない場所から
/// `App` の続きの処理を頼むのに使う。
///
/// `post` は処理を待ち行列に積み、`App` を借りられれば (`pump`) すぐ順に実行する。借りられない
/// (呼び出しの途中で同期に答えが返った) ときは積んだままにして、呼び出しが終わった後の `pump`
/// (Slint のコールバックの出口) で実行する。
#[derive(Clone)]
pub struct Link {
    app: Rc<RefCell<RcWeak<RefCell<App>>>>,
    queue: Rc<RefCell<VecDeque<Cont>>>,
}

impl std::fmt::Debug for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Link")
    }
}

/// 後で `App` に対して行う処理。
pub type Cont = Box<dyn FnOnce(&mut App)>;

impl Link {
    fn new() -> Link {
        Link {
            app: Rc::new(RefCell::new(RcWeak::new())),
            queue: Rc::new(RefCell::new(VecDeque::new())),
        }
    }

    pub fn post(&self, c: Cont) {
        self.queue.borrow_mut().push_back(c);
        self.pump();
    }

    /// 待っている処理を、`App` を借りられる限り実行する。
    pub fn pump(&self) {
        let Some(app) = self.app.borrow().upgrade() else {
            return;
        };
        loop {
            let Ok(mut a) = app.try_borrow_mut() else {
                return;
            };
            let next = self.queue.borrow_mut().pop_front();
            let Some(c) = next else { return };
            c(&mut a);
            a.refresh(false);
        }
    }
}

/// 1 つのタブ。文書と、その表示の状態。
pub struct Tab {
    /// タブを見分ける番号 (閉じた後に答えが返っても、別のタブと取り違えない)。
    pub id: u64,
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
    pub fn new(id: u64, ed: Editor) -> Self {
        Tab {
            id,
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
    pub(crate) last_tabs: Vec<(String, u32, bool, usize, String)>,
    // ミニバッファと、それを使う検索・置換 (isearch_ui.rs)
    pub(crate) mb_visible: bool,
    pub(crate) search: SearchUi,
    // ファイル操作とセッション (fileops.rs、session.rs)
    pub(crate) link: Link,
    pub(crate) dialogs: Rc<dyn Dialogs>,
    pub(crate) storage: Storage,
    pub(crate) os: Os,
    pub(crate) env: Env,
    pub(crate) open_url: UrlOpener,
    pub(crate) association: AssociationProbe,
    pub(crate) open_associated: FileOpener,
    pub(crate) fonts: Rc<dyn Fn() -> Vec<crate::fontdlg::FontEntry>>,
    /// リモートの操作 (remote_ui.rs)。
    pub(crate) remote: crate::remote_ui::RemoteUi,
    /// session.json の `remote_last` (ファイルのダイアログが最後に使った場所。閉じたときに更新して保存する)。
    pub(crate) remote_last: Option<memo_core::storage::RemoteLast>,
    // フォントのダイアログ、ヘルプ、About、システムの外観を読む窓
    pub(crate) font_dlg: Option<crate::fontdlg::FontDlg>,
    pub(crate) help: Option<crate::HelpWindow>,
    pub(crate) about: Option<crate::AboutWindow>,
    pub(crate) probe: Option<crate::SystemProbe>,
    /// 実行したコマンド名 (メニューの結合テストが見る)。
    #[cfg(test)]
    pub(crate) ran: Vec<String>,
    pub(crate) next_tab_id: u64,
    /// 復元が終わるまでは session.json を書かない (空の状態で上書きしない)。
    pub(crate) session_ready: bool,
    /// 最後に分かっているウィンドウの大きさ (論理 px)。画面が無いときの保存に使う。
    pub(crate) last_size: (u32, u32),
    /// 最後に分かっているウィンドウの位置 (起動時に session.json から読んだもの。ふつうの窓で保存したら
    /// 更新する)。最大化などで終了したときや、位置が取れないときに残す (#16)。
    pub(crate) last_position: Option<memo_core::placement::WindowPosition>,
    /// 終了するときの窓の状態を取る (`Services::end_state`)。
    pub(crate) end_state: crate::placement::EndStateProbe,
    pub(crate) preview_html: HtmlMode,
    pub(crate) preview_line_numbers: bool,
    /// プレビューの一時ディレクトリ (S14 が作る。終了で消す)。
    pub(crate) preview_dir: Option<PathBuf>,
    // 終了
    pub(crate) quitting: bool,
    pub(crate) quit_confirmed: bool,
    // 自動保存
    pub(crate) epoch: Instant,
    pub(crate) autosave_timer: slint::Timer,
    pub(crate) armed_deadline: Option<u64>,
    // 二重起動の防止
    pub(crate) server: Option<Server>,
    pub(crate) poll_timer: slint::Timer,
}

/// 文字を打つ以外のキー (変換中の文字を受けるときなど) で、制御文字を除いた文字列。
fn printable(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// 配色を `Pal` に入れる (どの窓の `Pal` にも使う)。
pub(crate) fn fill_pal(g: &Pal<'_>, p: &Palette) {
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
    g.set_clause_bg(rgb(p.clause_bg));
    g.set_icon_dir(rgb(p.icon_dir));
    g.set_icon_file(rgb(p.icon_file));
}

fn rgb(c: Rgb) -> slint::Color {
    slint::Color::from_rgb_u8((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

impl App {
    /// `ui` に結んで、最初の空のタブを開く。
    pub fn install(ui: &MainWindow, services: Services, settings: Settings) -> Rc<RefCell<App>> {
        let model = Rc::new(VecModel::<RowData>::default());
        let tab_model = Rc::new(VecModel::<TabItem>::default());
        let all_tab_model = Rc::new(VecModel::<TabItem>::default());
        ui.set_rows(ModelRc::from(model.clone()));
        ui.set_tabs(ModelRc::from(tab_model.clone()));
        ui.set_all_tabs(ModelRc::from(all_tab_model.clone()));
        let metrics = Metrics::new(ui);
        let link = Link::new();
        let app = Rc::new(RefCell::new(App {
            ui: ui.as_weak(),
            tabs: vec![Tab::new(1, Editor::new_blank())],
            cur: 0,
            keymap: Keymap::new(settings.scheme),
            clipboard: services.clipboard,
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
            search: SearchUi::default(),
            link: link.clone(),
            dialogs: services.dialogs,
            storage: services.storage,
            os: services.os,
            env: services.env,
            open_url: services.open_url,
            association: services.association,
            open_associated: services.open_associated,
            fonts: services.fonts,
            remote: crate::remote_ui::RemoteUi::new(services.remote),
            remote_last: None,
            font_dlg: None,
            help: None,
            about: None,
            probe: None,
            #[cfg(test)]
            ran: Vec::new(),
            next_tab_id: 2,
            session_ready: false,
            last_size: (storage::DEFAULT_WIDTH, storage::DEFAULT_HEIGHT),
            last_position: None,
            end_state: services.end_state,
            preview_html: settings.preview_html,
            preview_line_numbers: settings.preview_line_numbers,
            preview_dir: None,
            quitting: false,
            quit_confirmed: false,
            epoch: Instant::now(),
            autosave_timer: slint::Timer::default(),
            armed_deadline: None,
            server: None,
            poll_timer: slint::Timer::default(),
        }));
        *link.app.borrow_mut() = Rc::downgrade(&app);
        {
            let mut a = app.borrow_mut();
            a.install_probe(ui, &link);
            a.apply_font(ui);
            a.apply_palette(ui);
            a.rebuild_menu();
        }
        Self::connect(ui, &app, &link);
        ui.invoke_focus_editor();
        app.borrow_mut().refresh(true);
        app
    }

    /// Slint のコールバックを結ぶ。
    fn connect(ui: &MainWindow, app: &Rc<RefCell<App>>, link: &Link) {
        // どのコールバックも、`App` を返した後で `link.pump()` を呼ぶ (ダイアログの答えなど、
        // `App` を借りている間に積まれた続きの処理を実行する)。
        macro_rules! on {
            ($setter:ident, |$a:ident $(, $p:ident)*| $body:expr) => {{
                let app = app.clone();
                let link = link.clone();
                ui.$setter(move |$($p),*| {
                    if let Ok(mut $a) = app.try_borrow_mut() {
                        $body
                    }
                    link.pump();
                });
            }};
        }
        {
            let app = app.clone();
            let link = link.clone();
            ui.on_key(move |text, ctrl, alt, shift, meta| {
                let handled = app
                    .try_borrow_mut()
                    .map_or(true, |mut a| a.on_key(&text, ctrl, alt, shift, meta));
                link.pump();
                handled
            });
        }
        {
            // ウィンドウの閉じるボタン。確認が済むまで閉じず、終わったら `finish_quit` が終わらせる
            let weak = Rc::downgrade(app);
            let link = link.clone();
            ui.window().on_close_requested(move || {
                let confirmed = weak
                    .upgrade()
                    .is_some_and(|a| a.try_borrow().is_ok_and(|a| a.quit_confirmed));
                if confirmed {
                    return slint::CloseRequestResponse::HideWindow;
                }
                link.post(Box::new(|a| a.request_quit()));
                slint::CloseRequestResponse::KeepWindowShown
            });
        }
        on!(on_typed, |a, t| a.on_typed(&t));
        on!(on_retry_load, |a| a.retry_load());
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
        on!(on_tab_close, |a, i| a.request_close_tab(i as usize));
        on!(on_tab_new, |a| a.new_tab());
        on!(on_tab_scroll_left, |a| a.step_tab(-1));
        on!(on_tab_scroll_right, |a| a.step_tab(1));
        on!(on_tab_wheel, |a, dy| a.scroll_tabs(if dy > 0.0 {
            -1
        } else {
            1
        }));
        on!(on_tab_resized, |a| {
            a.strip_follow = true;
            a.refresh(false)
        });
        on!(on_command, |a, name| a.run_command(&name));
        on!(on_menu_activated, |a, id| a.menu_activated(&id));
        on!(on_font_pick, |a, i| a.font_pick(i));
        on!(on_font_filter_edited, |a| a.font_filter_edited());
        on!(on_font_move, |a, d| a.font_move(d));
        on!(on_font_ok, |a| a.font_ok());
        on!(on_font_cancel, |a| a.font_cancel());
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

    #[allow(dead_code)] // S14 のメニューが使う
    pub fn font(&self) -> &str {
        &self.font
    }

    #[allow(dead_code)] // S14 のメニューが使う
    pub fn zoom(&self) -> i32 {
        self.zoom
    }

    #[allow(dead_code)] // S14 のメニューが使う
    pub fn wrap(&self) -> bool {
        self.wrap
    }

    #[allow(dead_code)] // S14 のメニューが使う
    pub fn appearance(&self) -> Appearance {
        self.appearance
    }

    #[allow(dead_code)] // S14 のメニューが使う
    pub fn scheme(&self) -> Scheme {
        self.keymap.scheme()
    }

    /// キーアサインを切り替える (S14 のメニューが使う)。
    ///
    /// 変わらなければ何もしない。変わるときは、検索・置換を中断し、C-x / ESC の待ちを取り消し、
    /// メニュー ([+] の説明を含む) とヘルプを作り直して、session を保存する。
    /// 「キーアサイン: Emacs」の表示はメニューの項目の処理 (`menu.rs`) が出す。
    pub fn set_scheme(&mut self, scheme: Scheme) {
        if scheme == self.keymap.scheme() {
            return;
        }
        // 検索・置換の途中でキーの意味を変えない
        self.abort_search();
        self.keymap.set_scheme(scheme);
        self.rebuild_menu();
        self.refresh_help();
        self.save_session_now();
    }

    #[allow(dead_code)] // S14 のプレビューが使う
    pub fn preview_html(&self) -> HtmlMode {
        self.preview_html
    }

    /// プレビューでの HTML の扱いを変える (S14 のメニューが使う)。
    #[allow(dead_code)] // S14 のプレビューが使う
    pub fn set_preview_html(&mut self, mode: HtmlMode) {
        self.preview_html = mode;
        self.rebuild_menu();
        self.save_session_now();
    }

    #[allow(dead_code)] // S14 のプレビューが使う
    pub fn preview_line_numbers(&self) -> bool {
        self.preview_line_numbers
    }

    /// プレビューに行番号を付けるかを変える (S14 のメニューが使う)。
    #[allow(dead_code)] // S14 のプレビューが使う
    pub fn set_preview_line_numbers(&mut self, on: bool) {
        self.preview_line_numbers = on;
        self.rebuild_menu();
        self.save_session_now();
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
        // 選んだ名前 → (既定の Windows フォントなら) 代わりの名前 → 総称 monospace の順に、最初の等幅
        let mut candidates = vec![self.font.as_str()];
        if self.font == osdep::WINDOWS_FONT {
            candidates.extend(osdep::FONT_FALLBACKS);
        }
        candidates.push("monospace");
        for c in candidates {
            if is_mono(c) {
                return c.to_string();
            }
        }
        self.font.clone()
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
    pub fn set_font(&mut self, font: &str) {
        self.font = font.to_string();
        if let Some(ui) = self.ui.upgrade() {
            self.apply_font(&ui);
        }
        self.refresh(true);
        self.save_session_now();
    }

    /// ズームを変える (範囲は -5..=20)。
    pub fn set_zoom(&mut self, zoom: i32) {
        self.zoom = zoom.clamp(ZOOM_MIN as i32, ZOOM_MAX as i32);
        if let Some(ui) = self.ui.upgrade() {
            self.apply_font(&ui);
        }
        self.refresh(true);
        self.save_session_now();
    }

    pub fn set_wrap(&mut self, wrap: bool) {
        self.wrap = wrap;
        self.rebuild_menu();
        self.tab_mut().hscroll = 0.0;
        self.refresh(true);
        self.save_session_now();
    }

    /// 外観を変える (システムに合わせる / ライト / ダーク)。
    pub fn set_appearance(&mut self, appearance: Appearance) {
        self.appearance = appearance;
        if let Some(ui) = self.ui.upgrade() {
            self.apply_palette(&ui);
        }
        self.rebuild_menu();
        self.save_session_now();
    }

    /// 今の外観が暗いか。
    pub fn is_dark(&self) -> bool {
        let sys = self.ui.upgrade().map(|ui| ui.get_system_dark());
        self.appearance.resolve_dark(sys)
    }

    /// システムの外観を読む窓を作り、変わったら追従するように結ぶ。MainWindow の
    /// `Palette.color-scheme` は外観の選択で上書きする (メニューバーの色を合わせるため) ので、
    /// システムの値はこの窓 (上書きしない) の `Palette` から読む。
    fn install_probe(&mut self, ui: &MainWindow, link: &Link) {
        let probe = crate::SystemProbe::new().expect("SystemProbe");
        ui.set_system_dark(probe.get_dark());
        let link = link.clone();
        probe.on_dark_changed(move || {
            link.post(Box::new(|a| a.on_system_dark_changed()));
        });
        self.probe = Some(probe);
    }

    /// システムの外観が変わった。
    pub(crate) fn on_system_dark_changed(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(p) = &self.probe {
            ui.set_system_dark(p.get_dark());
        }
        if self.appearance == Appearance::System {
            self.apply_palette(&ui);
        }
    }

    pub(crate) fn apply_palette(&mut self, ui: &MainWindow) {
        let dark = self.is_dark();
        let p: Palette = if dark { DARK } else { LIGHT };
        fill_pal(&ui.global::<Pal>(), &p);
        // Slint の部品 (メニューバーなど) の色も合わせる
        ui.set_appearance(match self.appearance {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        });
        if let Some(h) = &self.help {
            fill_pal(&h.global::<Pal>(), &p);
            h.set_dark(dark);
        }
        if let Some(a) = &self.about {
            fill_pal(&a.global::<Pal>(), &p);
            a.set_dark(dark);
        }
        self.apply_title_bars();
    }

    /// 窓の枠 (タイトルバー、メニュー) を今の外観に合わせる (Windows だけ。ほかでは何もしない)。
    pub(crate) fn apply_title_bars(&self) {
        if let Some(ui) = self.ui.upgrade() {
            self.apply_chrome(ui.window());
        }
        if let Some(h) = &self.help {
            self.apply_chrome(h.window());
        }
        if let Some(a) = &self.about {
            self.apply_chrome(a.window());
        }
    }

    /// 1 つの窓の枠を今の外観に合わせる。
    pub(crate) fn apply_chrome(&self, w: &slint::Window) {
        let pref = match self.appearance {
            Appearance::System => None,
            Appearance::Light => Some(false),
            Appearance::Dark => Some(true),
        };
        crate::winos::apply_chrome(w, pref, self.is_dark());
    }

    // ---- キー ----

    /// `FocusScope` の `capture-key-pressed` から呼ぶ。処理した (または捨てた) なら true。
    /// false なら Slint の既定の処理 (見えない `TextInput` と IME) に任せる。
    pub fn on_key(&mut self, text: &str, ctrl: bool, alt: bool, shift: bool, meta: bool) -> bool {
        // 認証の入力のダイアログが開いている間は、打った文字を記録しない
        let secret = self.secret_open();
        crate::errlog::key_line(|| {
            crate::errlog::key_desc(secret, || {
                format!("text={text:?} ctrl={ctrl} alt={alt} shift={shift} meta={meta}")
            })
        });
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
            return self.minibuffer_key(&key, input, text);
        }
        self.echo.clear();
        if cancels_remote(self.keymap.scheme(), &key) && self.remote_cancel() {
            // Windows 風の表に C-g は無いが、実行中のリモートの操作は C-g でも取り消せる (元の版と同じ)
            self.keymap.reset();
            self.refresh(false);
            return true;
        }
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

    /// ミニバッファを出す。入力欄にフォーカスが移り、カーソルは文字列の末尾に置く。
    pub fn show_minibuffer(&mut self, label: &str, text: &str) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mb_label(label.into());
            ui.set_mb_text(text.into());
            ui.set_mb_read_only(false);
            ui.set_mb_visible(true);
            ui.invoke_mb_focus();
            ui.invoke_mb_set_cursor(text.len() as i32);
        }
        self.mb_visible = true;
    }

    /// ミニバッファを隠して、編集領域にフォーカスを戻す。
    pub fn hide_minibuffer(&mut self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_mb_visible(false);
            ui.set_mb_read_only(false);
            ui.set_mb_text("".into());
            ui.invoke_focus_editor();
        }
        self.mb_visible = false;
    }

    #[cfg(test)]
    pub fn minibuffer_visible(&self) -> bool {
        self.mb_visible
    }

    /// キーマップに割り当ての無いキー。既定の編集をする。
    pub(crate) fn passthrough(&mut self, input: KeyInput, key: &str, text: &str) {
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
        if self.modal_open() {
            return;
        }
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
        if self.modal_open() {
            return; // ダイアログを出している間は、メニューからの操作も受けない
        }
        #[cfg(test)]
        self.ran.push(name.to_string());
        if self.keymap.pending() {
            // メニューから実行したときに C-x / ESC 待ちとその表示を残さない
            self.keymap.reset();
            self.echo.clear();
        }
        // 検索・置換の途中で (メニューから) ほかのコマンドを実行したら、フォーカスが外れたときと同じに扱う
        if self.search.active()
            && !matches!(
                name,
                "isearch-forward" | "isearch-backward" | "query-replace" | "keyboard-quit"
            )
        {
            self.search_focus_lost();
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
            "close-tab" => self.request_close_tab(self.cur),
            "zoom-in" => self.set_zoom(self.zoom + 1),
            "zoom-out" => self.set_zoom(self.zoom - 1),
            "zoom-reset" => self.set_zoom(0),
            "toggle-wrap" => self.set_wrap(!self.wrap),
            "keyboard-quit" => {
                // 実行中のリモートの操作の取り消しが先 (Windows 風の表の ESC も、ここへ来る)
                if self.remote_cancel() {
                    self.refresh(true);
                    return;
                }
                // 検索・置換の取り消し → ミニバッファを閉じる → リージョンの解除 の順
                if self.search.active() {
                    self.abort_search();
                    self.refresh(true);
                    return;
                }
                if self.mb_visible {
                    self.hide_minibuffer();
                }
                self.run_editor_command(name);
            }
            "isearch-forward" => self.start_isearch(false),
            "isearch-backward" => self.start_isearch(true),
            "query-replace" => self.start_query_replace(),
            "quit" => self.request_quit(),
            "save" => self.cmd_save(),
            "find-file" => self.find_file(),
            "write-file" => self.cmd_write_file(),
            "reload-file" => self.reload_tab(),
            "preview-markdown" => self.cmd_preview(),
            "help" => self.show_help(),
            "font" => self.open_font_dialog(),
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

    /// 新しいタブの番号を取る。
    pub(crate) fn make_tab(&mut self, ed: Editor) -> Tab {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        Tab::new(id, ed)
    }

    pub fn new_tab(&mut self) {
        let t = self.make_tab(Editor::new_blank());
        self.tabs.push(t);
        self.cur = self.tabs.len() - 1;
        self.after_tab_change();
        self.save_session_now();
    }

    /// 開いているタブに文書を足して選ぶ。足したタブの番号を返す。
    pub fn add_tab(&mut self, ed: Editor) -> u64 {
        let t = self.make_tab(ed);
        let id = t.id;
        self.tabs.push(t);
        self.cur = self.tabs.len() - 1;
        self.after_tab_change();
        self.save_session_now();
        id
    }

    /// 番号のタブの今の位置。閉じていれば None。
    pub fn index_of(&self, id: u64) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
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

    /// タブを閉じる (確認は済んでいる前提。無名の保存先の始末も呼び出し側)。最後のタブなら空のタブを作る。
    pub fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            let t = self.make_tab(Editor::new_blank());
            self.tabs.push(t);
            self.cur = 0;
        } else if self.cur > i || self.cur >= self.tabs.len() {
            self.cur = self.cur.saturating_sub(1).min(self.tabs.len() - 1);
        }
        self.after_tab_change();
        self.save_session_now();
    }

    pub(crate) fn after_tab_change(&mut self) {
        self.strip_follow = true;
        self.drag = None;
        self.echo.clear();
        self.refresh(true);
        if let Some(ui) = self.ui.upgrade() {
            ui.invoke_focus_editor();
        }
        // タブの切り替えや開閉は、入力欄からフォーカスが外れる操作
        self.search_focus_lost();
        // 表示した未読み込みのタブは、続けて読み込む (元の版の `_on_tab_changed` の after_idle)
        if !self.tabs[self.cur].ed.is_loaded() {
            let id = self.tabs[self.cur].id;
            self.link
                .post(Box::new(move |a| a.ensure_loaded(id, false)));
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
