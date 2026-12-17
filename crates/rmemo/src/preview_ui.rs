//! Markdown のプレビュー (M-p、メニュー)。元の `window.py` の `cmd_preview` の移植。
//!
//! 一時ディレクトリに HTML を書き、既定のブラウザで開く。ディレクトリはアプリの 1 回の実行で 1 つ
//! (初めての M-p で作り、消されていれば作り直す)。終了のときに `cleanup_preview` が消す。
//! 場所は `$XDG_RUNTIME_DIR` (Linux) があればその下、無ければシステムの一時ディレクトリ。
//! パッケージ (MSIX) 版は自分のデータの場所の下 (`osdep::preview_parent`)。
//! 元の版は Chrome を決め打ちしていたが、ここでは既定のブラウザ (`osdep::open_url`) で開く。

use std::path::PathBuf;

use memo_core::editor::NOT_LOADED_USE_MSG;
use memo_core::osdep;
use memo_core::preview::{
    RenderOptions, is_markdown, mermaid_src, path_to_file_uri, preview_file, render_html,
    render_source,
};

use crate::app::App;
use crate::fileops::os_msg;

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

    /// 今のタブをプレビューする。未保存の編集も含めて、いまの本文を使う。
    pub fn cmd_preview(&mut self) {
        let Some(path) = self.ed().path.clone().filter(is_markdown) else {
            self.set_echo("Markdown のファイルではありません (.md / .markdown)");
            return;
        };
        if !self.ed().is_loaded() {
            self.set_echo(NOT_LOADED_USE_MSG);
            return;
        }
        let text = self.ed().text().to_string();
        let src = mermaid_src(self.os, &self.env);
        let opts = RenderOptions {
            mermaid_src: &src,
            line_numbers: self.preview_line_numbers,
            html_mode: self.preview_html,
            nonce: None,
        };
        let source = match &path {
            memo_core::location::DocPath::Local(p) => p.clone(),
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
}
