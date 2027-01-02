//! メニューバーの項目と、キーの併記。
//!
//! 項目は元の版の `window.py` の `MENU` と同じ (ラベルも並びも)。ラベルは `ラベル (キー)` の形で、
//! キーは今のキーアサインから `keymap::key_for` で引く。キーはアクセラレータとして登録しない
//! (キー操作はキーマップだけが受ける)。
//!
//! # チェックとラジオの表し方
//!
//! Slint の `MenuItem` には `checkable` / `checked` があるが、Linux の (Slint が描く) メニューは
//! チェック印を描かない (Windows の本物のメニューだけが描く)。OS で見え方が変わらないように、
//! どちらも使わず、ラベルの先頭に印を付ける。ラジオは選んでいる項目が `● `、ほかが `○ `。
//! チェックは入っていれば `✓ `、切れていれば全角空白 (`　`)。
//!
//! キーアサインを切り替えたときなど、状態が変わったら [`App::rebuild_menu`] が作り直す。

use memo_core::keymap::{Scheme, key_for};
use memo_core::storage::HtmlMode;
use memo_core::theme::Appearance;
use slint::{ModelRc, SharedString, VecModel};

use crate::app::App;
use crate::{MainWindow, MenuRow};

/// メニューの項目の id。`menu-activated` がこの文字列で届く。
pub mod id {
    pub const ABOUT: &str = "about";
    pub const PREVIEW_LINE_NUMBERS: &str = "preview-line-numbers";
    pub const SCHEME: &str = "scheme:";
    pub const APPEARANCE: &str = "appearance:";
    pub const HTML: &str = "html:";
}

/// 表示の状態 (ラジオとチェックの印に使う)。
#[derive(Debug, Clone, Copy)]
pub struct MenuState {
    pub scheme: Scheme,
    pub appearance: Appearance,
    pub html: HtmlMode,
    pub wrap: bool,
    pub line_numbers: bool,
}

/// 1 つの項目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub title: String,
    pub id: String,
}

/// メニューの置き場所ごとの項目。`main.slint` の `menu-*` に 1 対 1 で対応する。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MenuModel {
    pub file: Vec<Entry>,
    pub edit: Vec<Entry>,
    /// 編集 → キーアサイン
    pub scheme: Vec<Entry>,
    /// 表示の、外観より前
    pub view: Vec<Entry>,
    /// 表示 → 外観
    pub appearance: Vec<Entry>,
    /// 表示の、外観と HTML タグの間 (ファイルのプレビュー)
    pub preview: Vec<Entry>,
    /// 表示 → Markdown のHTMLタグ (題は `main.slint`。プレビューの下に見えるよう、全角の空白で字下げする)
    pub html: Vec<Entry>,
    /// 表示の、最後 (Markdownに行番号をつける。チェックの印か、印の無いときの全角の空白が、字下げを兼ねる)
    pub lineno: Vec<Entry>,
    pub help: Vec<Entry>,
}

impl MenuModel {
    #[cfg(test)]
    /// すべての項目 (上から順)。
    pub fn all(&self) -> impl Iterator<Item = &Entry> {
        self.file
            .iter()
            .chain(&self.edit)
            .chain(&self.scheme)
            .chain(&self.view)
            .chain(&self.appearance)
            .chain(&self.preview)
            .chain(&self.html)
            .chain(&self.lineno)
            .chain(&self.help)
    }
}

/// コマンドの項目 (ラベル、キーマップのコマンド名)。キーは `key_for(scheme, コマンド名)`。
fn cmd(scheme: Scheme, label: &str, command: &str) -> Entry {
    let title = match key_for(scheme, command) {
        Some(k) => format!("{label} ({k})"),
        None => label.to_string(),
    };
    Entry {
        title,
        id: command.to_string(),
    }
}

fn check(on: bool, label: &str, id: &str) -> Entry {
    Entry {
        title: format!("{}{label}", if on { "✓ " } else { "　" }),
        id: id.to_string(),
    }
}

fn radio(on: bool, label: &str, id: String) -> Entry {
    Entry {
        title: format!("{}{label}", if on { "● " } else { "○ " }),
        id,
    }
}

/// いまの状態からメニューを作る。
pub fn build(st: MenuState) -> MenuModel {
    let s = st.scheme;
    MenuModel {
        file: vec![
            cmd(s, "新しいタブ", "new-tab"),
            cmd(s, "開く", "find-file"),
            cmd(s, "保存", "save"),
            cmd(s, "名前を付けて保存", "write-file"),
            cmd(s, "再読み込み", "reload-file"),
            cmd(s, "タブを閉じる", "close-tab"),
            cmd(s, "終了", "quit"),
        ],
        edit: vec![
            cmd(s, "元に戻す", "undo"),
            cmd(s, "やり直し", "redo"),
            cmd(s, "切り取り", "kill-region"),
            cmd(s, "コピー", "copy-region"),
            cmd(s, "貼り付け", "yank"),
            cmd(s, "すべて選択", "select-all"),
            cmd(s, "検索", "isearch-forward"),
            cmd(s, "後方検索", "isearch-backward"),
            cmd(s, "置換", "query-replace"),
        ],
        scheme: Scheme::ALL
            .iter()
            .map(|&k| {
                radio(
                    k == st.scheme,
                    k.label(),
                    format!("{}{}", id::SCHEME, k.as_str()),
                )
            })
            .collect(),
        view: vec![
            check(st.wrap, "右端で折り返す", "toggle-wrap"),
            cmd(s, "拡大", "zoom-in"),
            cmd(s, "縮小", "zoom-out"),
            cmd(s, "既定のサイズ", "zoom-reset"),
            cmd(s, "フォント", "font"),
        ],
        appearance: [
            (Appearance::System, "システムに合わせる", "system"),
            (Appearance::Light, "ライト", "light"),
            (Appearance::Dark, "ダーク", "dark"),
        ]
        .into_iter()
        .map(|(a, label, v)| radio(a == st.appearance, label, format!("{}{v}", id::APPEARANCE)))
        .collect(),
        preview: vec![cmd(s, "ファイルのプレビュー", "preview-markdown")],
        html: [
            (HtmlMode::Text, "テキスト表示"),
            (HtmlMode::Safe, "安全なタグのみHTML表示"),
            (HtmlMode::Raw, "全てのタグをHTML表示(危険)"),
        ]
        .into_iter()
        .map(|(m, label)| radio(m == st.html, label, format!("{}{}", id::HTML, m.as_str())))
        .collect(),
        lineno: vec![check(
            st.line_numbers,
            "Markdownに行番号をつける",
            id::PREVIEW_LINE_NUMBERS,
        )],
        help: vec![
            cmd(s, "キー操作一覧", "help"),
            Entry {
                title: "xmemo について".to_string(),
                id: id::ABOUT.to_string(),
            },
        ],
    }
}

fn rows(v: &[Entry]) -> ModelRc<MenuRow> {
    let rows: Vec<MenuRow> = v
        .iter()
        .map(|e| MenuRow {
            title: SharedString::from(e.title.as_str()),
            id: SharedString::from(e.id.as_str()),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

impl App {
    pub(crate) fn menu_state(&self) -> MenuState {
        MenuState {
            scheme: self.keymap.scheme(),
            appearance: self.appearance,
            html: self.preview_html,
            wrap: self.wrap,
            line_numbers: self.preview_line_numbers,
        }
    }

    /// メニューを今の状態で作り直す (キーアサインや、ラジオとチェックの状態が変わったとき)。
    /// [+] の説明 (「新しいタブ (C-t)」) も合わせる。
    pub(crate) fn rebuild_menu(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let m = build(self.menu_state());
        set_menu(&ui, &m);
        let tip = match key_for(self.keymap.scheme(), "new-tab") {
            Some(k) => format!("新しいタブ ({k})"),
            None => "新しいタブ".to_string(),
        };
        ui.set_new_tab_tip(tip.into());
    }

    /// メニューの項目が選ばれた (`id` は [`Entry::id`])。対応するコマンドを実行する。
    pub fn menu_activated(&mut self, item: &str) {
        if self.modal_open() {
            return; // ダイアログを出している間は、メニューからの操作も受けない
        }
        if let Some(v) = item.strip_prefix(id::SCHEME) {
            self.menu_keyscheme(v);
        } else if let Some(v) = item.strip_prefix(id::APPEARANCE) {
            self.finish_menu_pending();
            self.set_appearance(match v {
                "light" => Appearance::Light,
                "dark" => Appearance::Dark,
                _ => Appearance::System,
            });
        } else if let Some(v) = item.strip_prefix(id::HTML) {
            self.finish_menu_pending();
            self.set_preview_html(HtmlMode::normalize(v));
        } else if item == id::PREVIEW_LINE_NUMBERS {
            self.finish_menu_pending();
            self.set_preview_line_numbers(!self.preview_line_numbers);
        } else if item == id::ABOUT {
            self.finish_menu_pending();
            self.show_about();
        } else {
            self.run_command(item);
        }
        self.refresh(false);
    }

    /// メニューから実行したときに、C-x / ESC の待ちとその表示を残さない。検索・置換の途中なら、
    /// フォーカスが外れたときと同じに扱う (コマンドの項目は `run_command` が同じことをする)。
    fn finish_menu_pending(&mut self) {
        if self.keymap.pending() {
            self.keymap.reset();
            self.echo.clear();
        }
        if self.search.active() {
            self.search_focus_lost();
        }
    }

    /// キーアサインの項目。切り替えたら「キーアサイン: Emacs」のように知らせ、session を保存する
    /// (選んでいる項目をもう一度選んだときも、元の版と同じく知らせて保存する)。
    fn menu_keyscheme(&mut self, value: &str) {
        self.keymap.reset();
        self.echo.clear();
        let scheme = memo_core::keymap::normalize_scheme(value);
        self.set_scheme(scheme);
        self.set_echo(format!("キーアサイン: {}", self.keymap.scheme().label()));
        self.save_session_now();
    }
}

/// 画面にメニューを入れる。
pub(crate) fn set_menu(ui: &MainWindow, m: &MenuModel) {
    ui.set_menu_file(rows(&m.file));
    ui.set_menu_edit(rows(&m.edit));
    ui.set_menu_scheme(rows(&m.scheme));
    ui.set_menu_view(rows(&m.view));
    ui.set_menu_appearance(rows(&m.appearance));
    ui.set_menu_preview(rows(&m.preview));
    ui.set_menu_html(rows(&m.html));
    ui.set_menu_lineno(rows(&m.lineno));
    ui.set_menu_help(rows(&m.help));
}
