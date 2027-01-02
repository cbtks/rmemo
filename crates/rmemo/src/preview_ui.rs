//! ファイルのプレビュー (M-p、メニュー)。Markdown は、元の `window.py` の `cmd_preview` の移植。
//! そのほかのファイルは、関連付けられたアプリで開く (#40。元の版には無い)。
//!
//! Markdown は、一時ディレクトリに HTML を書き、既定のブラウザで開く。そのほかは、変更が無ければ元の
//! ファイルを開く。未保存の変更があるときとリモートのファイルは、いまの本文を元の拡張子で同じ一時
//! ディレクトリに書いて開けるようにする。ディレクトリはアプリの 1 回の実行で 1 つ
//! (初めての M-p で作り、消されていれば作り直す)。終了のときに `cleanup_preview` が消す。
//! 場所は `$XDG_RUNTIME_DIR` (Linux) があればその下、無ければシステムの一時ディレクトリ。
//! パッケージ (MSIX) 版は自分のデータの場所の下 (`osdep::preview_parent`)。
//! 元の版は Chrome を決め打ちしていたが、ここでは既定のブラウザ (`osdep::open_url`) で開く。

use std::path::{Path, PathBuf};

use memo_core::editor::NOT_LOADED_USE_MSG;
use memo_core::location::DocPath;
use memo_core::osdep::{self, Association, Os};
use memo_core::preview::{
    PreviewKind, RenderOptions, associated_file, dot_extension, mermaid_src, path_to_file_uri,
    preview_file, preview_kind, render_html, render_source,
};
use memo_core::textio::{REPLACEMENT, count_unencodable, encode_document};

use crate::app::App;
use crate::fileops::os_msg;

/// 関連付けられたアプリが無いとき (無題のタブと、拡張子の無いファイルも同じ)。
const NO_ASSOCIATION_MSG: &str = "関連付けられたアプリがありません";

/// 実行の権限が付いたファイルを開かないとき (Linux)。拡張子のせいではないので、理由を分けて伝える。
const EXECUTABLE_MSG: &str = "実行の権限が付いているファイルは開けません";

/// 一時ファイルを開くときのエコー。`replaced` は、文書の文字コードで表せずに置き換えた文字の数。
fn temp_message(replaced: usize) -> String {
    let shown = "一時ファイルを表示します";
    if replaced == 0 {
        return shown.to_owned();
    }
    format!("{shown} (Shift_JIS で表せない文字 {replaced} 個を {REPLACEMENT} に置き換えました)")
}

/// 開かない種類のファイルのエコー。`ext` は点付きの拡張子。
fn blocked_message(ext: &str) -> String {
    format!("この種類のファイルは開けません: {ext}")
}

impl App {
    /// 一時ディレクトリを返す (無ければ、または消されていれば作る)。
    fn ensure_preview_dir(&mut self) -> std::io::Result<PathBuf> {
        if let Some(d) = &self.preview_dir
            && d.is_dir()
        {
            return Ok(d.clone());
        }
        let parent = osdep::preview_parent(self.os, &self.env, &std::env::temp_dir());
        // パッケージ版の親は自分のデータの場所なので、無ければ作る
        if osdep::package_local_cache(self.os, &self.env).is_some() {
            std::fs::create_dir_all(&parent)?;
        }
        let b = tempfile::Builder::new()
            .prefix("rmemo-preview-")
            .tempdir_in(parent)?;
        let d = b.keep();
        self.preview_dir = Some(d.clone());
        Ok(d)
    }

    /// 今のタブをプレビューする。Markdown は HTML にしてブラウザで、そのほかは関連付けられたアプリで開く。
    pub fn cmd_preview(&mut self) {
        let Some(path) = self.ed().path.clone() else {
            self.set_echo(NO_ASSOCIATION_MSG);
            return;
        };
        if !self.ed().is_loaded() {
            self.set_echo(NOT_LOADED_USE_MSG);
            return;
        }
        match preview_kind(&path) {
            PreviewKind::Markdown => self.preview_markdown(path),
            PreviewKind::Associated => self.preview_associated(path),
            PreviewKind::Blocked(ext) => self.set_echo(blocked_message(&ext)),
            PreviewKind::NoExtension => self.set_echo(NO_ASSOCIATION_MSG),
        }
    }

    /// Markdown の今のタブを HTML にして開く。未保存の編集も含めて、いまの本文を使う。
    fn preview_markdown(&mut self, path: DocPath) {
        let text = self.ed().text().to_string();
        let src = mermaid_src(self.os, &self.env);
        let opts = RenderOptions {
            mermaid_src: &src,
            line_numbers: self.preview_line_numbers,
            html_mode: self.preview_html,
            nonce: None,
        };
        let source = match &path {
            DocPath::Local(p) => p.clone(),
            remote => match self.ensure_preview_dir() {
                Ok(d) => render_source(&d, remote),
                Err(e) => {
                    self.set_echo(format!("プレビューを作成できません: {}", os_msg(&e)));
                    return;
                }
            },
        };
        let html = match render_html(&text, &source, &opts) {
            Ok(h) => h,
            Err(e) => {
                self.set_echo(format!("プレビューを作成できません: {e}"));
                return;
            }
        };
        let out = match self.ensure_preview_dir().and_then(|d| {
            let out = preview_file(&d, &path);
            std::fs::write(&out, html).map(|()| out)
        }) {
            Ok(o) => o,
            Err(e) => {
                self.set_echo(format!("プレビューを作成できません: {}", os_msg(&e)));
                return;
            }
        };
        // 開くのに失敗したときのメッセージを残すため、先に成功の表示を出す
        let name = path.file_name();
        self.set_echo(format!("プレビューを開きました: {name}"));
        if let Err(e) = (self.open_url)(&path_to_file_uri(&out)) {
            self.set_echo(format!("ブラウザを起動できません: {}", os_msg(&e)));
        }
    }

    /// 今のタブ (Markdown 以外) を、関連付けられたアプリで開く。開けないと分かっているときは、
    /// 保存の確認を出さない。
    fn preview_associated(&mut self, path: DocPath) {
        let name = path.file_name();
        // リモートの名前で、ローカルのファイルを調べない。名前だけで分かるのは Windows だけ
        let target = match &path {
            DocPath::Local(p) => Some(p.clone()),
            DocPath::Remote(_) => (self.os == Os::Windows).then(|| PathBuf::from(&name)),
        };
        let assoc = match &target {
            Some(t) => {
                if osdep::is_dangerous(self.os, &self.env, t) {
                    self.set_echo(match self.os {
                        Os::Windows => blocked_message(&dot_extension(&name).unwrap_or_default()),
                        Os::Linux => EXECUTABLE_MSG.to_owned(),
                    });
                    return;
                }
                (self.association)(t)
            }
            None => Association::Unknown,
        };
        if !self.accept_association(assoc) {
            return;
        }
        let id = self.tabs[self.cur].id;
        let local = match &path {
            DocPath::Local(p) => p.clone(),
            DocPath::Remote(_) => return self.open_temp_copy(id, &path, assoc),
        };
        if !self.ed().modified() {
            self.open_original(&local, true);
            return;
        }
        self.ask(
            "保存していない変更があります",
            &path.display_full(),
            &["保存して表示", "一時ファイルを表示", "キャンセル"],
            2,
            move |a, i| {
                // 確認を待つ間にタブが閉じられた・別の場所になったなら何もしない
                if !a.tab_is_at(id, &path) {
                    return;
                }
                match i {
                    0 => a.save_tab(
                        id,
                        Box::new(move |a, ok| {
                            if ok && a.tab_is_at(id, &path) {
                                // 保存の結果のエコー (文字の置き換えなど) を残す
                                a.open_original(&local, false);
                            }
                        }),
                        false,
                    ),
                    1 => a.open_temp_copy(id, &path, assoc),
                    _ => {}
                }
            },
        );
    }

    /// 関連付けの結果から、先へ進んでよいか。無ければ知らせ、xmemo 自身なら何もしない。
    fn accept_association(&mut self, assoc: Association) -> bool {
        match assoc {
            Association::None => {
                self.set_echo(NO_ASSOCIATION_MSG);
                false
            }
            Association::Own => false,
            Association::Other | Association::Unknown => true,
        }
    }

    /// タブ `id` があり、読み込み済みで、場所が `path` のままか。
    fn tab_is_at(&self, id: u64, path: &DocPath) -> bool {
        self.index_of(id).is_some_and(|i| {
            let ed = &self.tabs[i].ed;
            ed.is_loaded() && ed.path.as_ref() == Some(path)
        })
    }

    /// 元のファイルを開く。`echo` が偽なら、成功のエコーを出さない。
    fn open_original(&mut self, path: &Path, echo: bool) {
        if let Err(e) = std::fs::metadata(path) {
            self.set_echo(format!("開けません: {}: {}", path.display(), os_msg(&e)));
            return;
        }
        if echo {
            let name = DocPath::Local(path.to_path_buf()).file_name();
            self.set_echo(format!("プレビューを開きました: {name}"));
        }
        let target = osdep::external_path(self.os, &self.env, path);
        self.launch_associated(&target);
    }

    /// タブ `id` のいまの本文を、文字コード、改行、BOM を文書に合わせて一時ファイルに書き、開く。
    /// `assoc` は書く前の判定。分からなかったなら、書いたファイルで調べ直す (Linux は実ファイルが要る)。
    fn open_temp_copy(&mut self, id: u64, path: &DocPath, assoc: Association) {
        let Some(idx) = self.index_of(id) else { return };
        let ed = &self.tabs[idx].ed;
        let replaced = count_unencodable(ed.text(), ed.encoding);
        let data = encode_document(ed.text(), ed.newline, ed.bom, ed.encoding);
        let out = match self.ensure_preview_dir().and_then(|d| {
            let out = associated_file(&d, path);
            std::fs::write(&out, data).map(|()| out)
        }) {
            Ok(o) => o,
            Err(e) => {
                self.set_echo(format!("プレビューを作成できません: {}", os_msg(&e)));
                return;
            }
        };
        if assoc == Association::Unknown {
            let again = (self.association)(&out);
            if !self.accept_association(again) {
                return;
            }
        }
        self.set_echo(temp_message(replaced));
        self.launch_associated(&out);
    }

    /// 関連付けられたアプリを起動する。失敗したときだけエコーを出す (成功の表示は、呼び出し側が先に出す)。
    fn launch_associated(&mut self, path: &Path) {
        if let Err(e) = (self.open_associated)(path) {
            self.set_echo(format!("アプリを起動できません: {}", os_msg(&e)));
        }
    }
}
