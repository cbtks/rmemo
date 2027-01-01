//! Markdown から HTML を作る。
//!
//! 元の Python 版 `memo/preview.py` (markdown-it) の移植。comrak の AST (sourcepos 付き) を
//! 加工してから描くことで、行番号の規則を元の版と同じにしている。
//!
//! - HTML タグの扱いは `storage::HtmlMode` (text / safe / raw)。text では生の HTML を文字として出す
//!   (comrak に任せず、AST 上で HTML ノードを文字に変える)。
//! - `javascript:` などの危険な URL のリンクとイメージは、リンク (画像) をやめて中身の文字だけにする。
//! - ブラウザで開く処理は呼び出し側 (`osdep::open_url`)。ここは HTML の文字列とファイル名だけを作る。
//! - Markdown 以外のファイルを、関連付けられたアプリで開いてよいかの判定 (`preview_kind`) もここに置く。
//!   開く処理は `osdep` (`association`、`is_dangerous`、`open_associated`)。

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use comrak::nodes::{Ast, AstNode, NodeHtmlBlock, NodeValue, Sourcepos};
use comrak::{Arena, Options, format_html, parse_document};
use sha1::{Digest, Sha1};

use crate::location::DocPath;
use crate::osdep::{self, Env, Os};
use crate::storage::HtmlMode;

pub const MERMAID_CDN: &str = "https://cdn.jsdelivr.net/npm/mermaid@11.4.1/dist/mermaid.min.js";
pub const MERMAID_CDN_INTEGRITY: &str =
    "sha384-rbtjAdnIQE/aQJGEgXrVUlMibdfTSa4PQju4HDhN3sR2PmaKFzhEafuePsl9H/9I";

pub const CSS: &str = r#":root { color-scheme: light dark; }
body { max-width: 50em; margin: 2em auto; padding: 0 1em; line-height: 1.6;
       font-family: sans-serif; }
table { border-collapse: collapse; }
th, td { border: 1px solid #999; padding: 0.3em 0.7em; }
code { background: #f0f0f0; padding: 0.1em 0.3em; }
pre { background: #f0f0f0; padding: 0.7em; overflow-x: auto; }
pre code { background: none; padding: 0; }
img { max-width: 100%; }
@media (prefers-color-scheme: dark) {
  th, td { border-color: #666; }
  code, pre { background: #2d2d2d; }
  pre code { background: none; }
  a { color: #8ab4f8; }
  a:visited { color: #c58af9; }
}
"#;

pub const LN_CSS: &str = r#"body.memo-ln-on { padding-left: 4.5em; }
.memo-ln-block { position: relative; }
/* 番号の行の高さを、置き場所 (親) の行の高さに揃える。lh が使えなければ 1.6 行 */
.memo-ln { position: absolute; right: 100%; margin-right: 0.9rem;
           font-family: monospace, monospace; font-size: 0.75rem; font-weight: normal;
           font-style: normal; line-height: 2.1333; line-height: 1lh; color: #888;
           white-space: pre; text-align: right; }
/* 区切り線は高さがほぼ無いので、番号の中ほどを線に合わせる */
.memo-ln-block:has(> hr) > .memo-ln { top: -0.8rem; }
@media (prefers-color-scheme: dark) {
  .memo-ln { color: #999; }
}
@media print {
  .memo-ln { color: #666; }
}
"#;

/// Mermaid の図があるときに、`CSS` (と `LN_CSS`) の後に足す。`MERMAID_JS` が `memo-mm` を付けた要素を、
/// 本文の幅を超えて、図の本来の幅 (`--memo-nat`) か窓の幅の小さい方まで広げる。印刷では広げない。
/// `memo-zoom` は拡大表示を開ける図、`memo-view` は拡大表示の `<dialog>` の見た目。
/// `MERMAID_JS` とともに cbtks/rviewer のコミット 03859e3 から写した。拡大表示の背景だけは `Canvas` に
/// している (本文の背景色を指定していないので、ブラウザの既定の色なら明暗のどちらでも本文と揃う)。
pub const MERMAID_CSS: &str = r#"/* --memo-gap は窓の左右に残す余白、1em はスクロールバーの分。左の margin で本文の中央に揃える */
.memo-mm { --memo-gap: 1.5em; --memo-w: max(100%, min(100vw - 2 * var(--memo-gap) - 1em, var(--memo-nat)));
           box-sizing: border-box; width: var(--memo-w); margin-left: calc((100% - var(--memo-w)) / 2); }
/* 行番号の分の余白を空ける */
body.memo-ln-on .memo-mm { --memo-gap: 4.5em; }
@media print {
  .memo-mm { width: 100%; margin-left: 0; }
}
.memo-zoom { cursor: zoom-in; }
/* 拡大表示は窓全体。移動と拡大は script がするので、ブラウザのスクロール、ピンチ、文字の選択は止める */
dialog.memo-view { width: 100%; height: 100%; max-width: none; max-height: none; margin: 0; padding: 0;
                   border: 0; overflow: hidden; background: Canvas; cursor: grab; touch-action: none;
                   user-select: none; -webkit-user-select: none; }
dialog.memo-view:active { cursor: grabbing; }
dialog.memo-view > svg { position: absolute; }
.memo-view-close { position: absolute; top: .75em; right: .75em; padding: .25em .8em; font: inherit; cursor: pointer; }
@media screen {
  /* 開いている間は、後ろのページをスクロールさせない */
  html:has(dialog.memo-view[open]) { overflow: hidden; }
}
@media print {
  dialog.memo-view { display: none; }
}
"#;

/// Mermaid の図があるときに、mermaid.js の後の `<script>` に入れる。図を描き、描けた図のうち
/// 本文の直下 (行番号ありでは、直下の `memo-ln-block` の中) のものを `MERMAID_CSS` で広げる。
/// 描けた図はどれも、クリックか Enter、Space で拡大表示にできる (ホイール、ピンチ、+、- で拡大縮小、
/// ドラッグで移動、0 で元に戻す、Esc と「閉じる」で閉じる)。
/// 図の配色はブラウザの明暗 (prefers-color-scheme) に合わせる。本文の CSS と同じく、アプリの
/// 「外観」とは連動しない。mermaid.js を読めない (オフラインなど) ときは何もせず、原文のまま表示する。
/// cbtks/rviewer のコミット 03859e3 から写し、3 点を直した (拡大表示の文字の書体と大きさ、生の HTML の
/// 図も描くこと、倍率の変わらない操作の後も窓の大きさに合わせ直すこと)。入れ子の図を描く対象から外すことと、
/// クリックの揺れを移動とみなさないことは、rviewer のコミット 995931d から取り込んだ。
pub const MERMAID_JS: &str = r#"if (window.mermaid) {
  // mermaid.run のある版 (10 以降) では自分で呼んで描き終わりを待つ。無い版は描くのを任せ、広げず、拡大表示も付けない。
  const run = typeof mermaid.run === "function";
  mermaid.initialize({startOnLoad: !run, theme: matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "default"});

  // 行番号ありでは、番号が図に付いて動くように、包んでいる div ごと広げる。
  // リスト、引用、details などの中の図は広げない。
  const widen = (svg) => {
    const pre = svg.parentElement;
    const parent = pre.parentElement;
    let target = null;
    if (parent.tagName === "BODY") {
      target = pre;
    } else if (parent.classList.contains("memo-ln-block") && parent.parentElement.tagName === "BODY") {
      target = parent;
    }
    const width = svg.viewBox.baseVal?.width;
    if (!target || !width) return;
    const style = getComputedStyle(pre);
    const natural = width + parseFloat(style.paddingLeft) + parseFloat(style.paddingRight);
    target.style.setProperty("--memo-nat", natural + "px");
    target.classList.add("memo-mm");
  };

  // 拡大表示。図の SVG の複製を、窓全体の <dialog> に出す。閉じたら dialog ごと捨てる。
  const view = (pre, svg) => {
    const box = svg.viewBox.baseVal;
    const dialog = document.createElement("dialog");
    dialog.className = "memo-view";
    dialog.setAttribute("aria-label", "図の拡大表示");

    const copy = svg.cloneNode(true);
    // ドラッグ中に開かないように、複製の中のリンクは無効にする (Tab でも止まらない)。
    for (const link of copy.querySelectorAll("a")) {
      link.removeAttribute("href");
      link.removeAttributeNS("http://www.w3.org/1999/xlink", "href");
      link.removeAttribute("tabindex");
    }
    // 図の中の文字の大きさや折り返しを、元の場所と同じにする。Mermaid が svg に付ける書体と大きさを
    // 打ち消さないように、pre ではなく svg の値を使う。
    const inherited = getComputedStyle(svg);
    for (const name of ["color", "font-family", "font-size", "line-height", "text-align", "white-space"]) {
      copy.style.setProperty(name, inherited.getPropertyValue(name));
    }
    // Mermaid が付ける max-width を外す。
    copy.style.maxWidth = "none";

    const close = document.createElement("button");
    close.type = "button";
    close.className = "memo-view-close";
    close.textContent = "閉じる";
    close.addEventListener("click", () => dialog.close());
    dialog.append(copy, close);

    // 倍率と左上の位置。拡大は transform ではなく幅と高さで行う (文字がぼやけない)。
    let scale = 1;
    let min = 0.05;
    let x = 0;
    let y = 0;
    // 開いた (0 で戻した) 後に、利用者が拡大や移動をしたか。
    let moved = false;
    let width = 0;
    let height = 0;
    const draw = () => {
      copy.style.width = box.width * scale + "px";
      copy.style.height = box.height * scale + "px";
      copy.style.left = x + "px";
      copy.style.top = y + "px";
    };
    // 全体が収まる大きさで中央に置く。本来の大きさより大きくはしない。
    const reset = () => {
      moved = false;
      width = dialog.clientWidth;
      height = dialog.clientHeight;
      scale = Math.min(width / box.width, height / box.height, 1);
      // 全体を収める倍率が 5% より小さい大きな図では、そこまで縮められる。
      min = Math.min(0.05, scale);
      x = (width - box.width * scale) / 2;
      y = (height - box.height * scale) / 2;
      draw();
    };
    // (cx, cy) の下にある点を動かさずに拡大縮小する。
    const zoom = (factor, cx, cy) => {
      const next = Math.min(8, Math.max(min, scale * factor));
      // 横向きのスワイプや、上限と下限での操作では、倍率は変わらない。
      if (next !== scale) moved = true;
      x = cx - (cx - x) * next / scale;
      y = cy - (cy - y) * next / scale;
      scale = next;
      draw();
    };

    // 窓の大きさが変わったら、操作の前なら合わせ直し、後なら中央に見えていた所を中央に保つ。
    const resize = () => {
      if (!moved) return reset();
      x += (dialog.clientWidth - width) / 2;
      y += (dialog.clientHeight - height) / 2;
      width = dialog.clientWidth;
      height = dialog.clientHeight;
      draw();
    };

    // タッチパッドのピンチは、値の小さい Ctrl+ホイールとして届く。指の動きに合うよう係数を大きくし、
    // マウスの Ctrl+ホイールで跳ばないよう、1 回の量を抑える。
    dialog.addEventListener("wheel", (e) => {
      e.preventDefault();
      // deltaMode は 0 が px、1 が行、2 がページ。
      const unit = [1, 16, dialog.clientHeight][e.deltaMode];
      const delta = e.deltaY * unit;
      const amount = e.ctrlKey ? Math.max(-0.18, Math.min(0.18, delta * 0.01)) : delta * 0.0015;
      zoom(Math.exp(-amount), e.clientX, e.clientY);
    }, {passive: false});

    dialog.addEventListener("keydown", (e) => {
      // 図を開いた Enter や Space の押し続けで、「閉じる」が押されるのを止める。
      if (e.repeat && (e.key === "Enter" || e.key === " ")) return e.preventDefault();
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const center = [dialog.clientWidth / 2, dialog.clientHeight / 2];
      if (e.key === "+" || e.key === "=") zoom(1.25, ...center);
      else if (e.key === "-") zoom(0.8, ...center);
      else if (e.key === "0") reset();
      else return;
      e.preventDefault();
    });

    // 押しているポインター。1 つなら移動、2 つ (2 本の指) なら間隔で拡大縮小もする。
    const points = new Map();
    // 押した位置と、そこから動かし始めたか。クリックのときの数 px の揺れは、移動とみなさない。
    let start = null;
    let dragging = false;
    const middle = () => {
      const [a, b = a] = points.values();
      return {x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, gap: Math.hypot(a.x - b.x, a.y - b.y)};
    };
    dialog.addEventListener("pointerdown", (e) => {
      if (points.size === 2 || e.button !== 0 || e.target === close) return;
      e.preventDefault();
      // 窓の外で離しても終わりが分かるようにする。
      dialog.setPointerCapture(e.pointerId);
      if (points.size === 0) {
        start = {x: e.clientX, y: e.clientY};
        dragging = false;
      }
      points.set(e.pointerId, {x: e.clientX, y: e.clientY});
    });
    dialog.addEventListener("pointermove", (e) => {
      if (!points.has(e.pointerId)) return;
      if (!dragging && points.size === 1 && Math.hypot(e.clientX - start.x, e.clientY - start.y) < 4) return;
      dragging = true;
      const from = middle();
      points.set(e.pointerId, {x: e.clientX, y: e.clientY});
      const to = middle();
      moved = true;
      x += to.x - from.x;
      y += to.y - from.y;
      if (from.gap > 0 && to.gap > 0) zoom(to.gap / from.gap, to.x, to.y);
      else draw();
    });
    for (const type of ["pointerup", "pointercancel", "lostpointercapture"]) {
      dialog.addEventListener(type, (e) => points.delete(e.pointerId));
    }

    addEventListener("resize", resize);
    dialog.addEventListener("close", () => {
      removeEventListener("resize", resize);
      dialog.remove();
      pre.focus({preventScroll: true});
    });
    document.body.append(dialog);
    dialog.showModal();
    reset();
  };

  // 図を、クリックと Enter、Space で拡大表示を開けるようにする。role は button にしない
  // (読み上げで、図の中の文字とリンクが読めなくなる)。
  const zoomable = (svg) => {
    const pre = svg.parentElement;
    const box = svg.viewBox.baseVal;
    if (!box?.width || !box.height) return;
    pre.classList.add("memo-zoom");
    pre.setAttribute("tabindex", "0");
    pre.setAttribute("role", "group");
    pre.setAttribute("aria-label", "図 (Enter で拡大表示)");
    pre.addEventListener("click", (e) => {
      // 図の中のリンクと、文字の選択を邪魔しない。
      if (e.button !== 0 || e.target.closest("a") || String(getSelection()) !== "") return;
      view(pre, svg);
    });
    pre.addEventListener("keydown", (e) => {
      // 図の中のリンクにフォーカスがあるときは、リンクに任せる。
      if (e.target !== pre || (e.key !== "Enter" && e.key !== " ")) return;
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      // Space のスクロールと、開いた直後の「閉じる」が Enter で押されるのを止める。
      e.preventDefault();
      if (!e.repeat) view(pre, svg);
    });
  };

  if (run) {
    addEventListener("load", async () => {
      try {
        // 生の HTML で書いた図 (<div class="mermaid"> など) も描く。中に別の図を含む要素は、
        // 中の図ごと原文とみなされて構文エラーになるので外す。
        const nodes = [...document.querySelectorAll(".mermaid")].filter((e) => !e.querySelector(".mermaid"));
        await mermaid.run({nodes});
      } catch (e) {
        // 構文エラーの図があると reject する。ほかの図は描けているので、続ける。
        console.error(e);
      }
      for (const svg of document.querySelectorAll("pre.mermaid > svg")) {
        try {
          widen(svg);
          zoomable(svg);
        } catch (e) {
          console.error(e);
        }
      }
    });
  }
}"#;

/// "safe" の head に置く CSP。`nonce` は base64url の文字だけ (`render_html` で検証する)。
///
/// - script-src は memo が置く mermaid の 2 つの `<script>` だけを nonce で許す。文書の
///   `<script>`、on* 属性、`javascript:` の URL、iframe / object、外部への送信はここで止まる。
/// - `<meta http-equiv="refresh">` は CSP では止められないので、body の `<meta` の `<` を
///   `&lt;` にして文字にする。
/// - 画像は外部のものも表示する (img-src * data: file:)。
/// - memo 自身の `<base>` を CSP より前に置くので、base-uri 'none' に邪魔されない。
/// - memo の `<script>` は文書の HTML より前の head に置く (閉じていないタグに nonce を取られない)。
/// - frame-ancestors は `<meta>` の CSP では無視されるので入れない。
pub fn safe_csp(nonce: &str) -> String {
    format!(
        "default-src 'none'; script-src 'nonce-{nonce}'; img-src * data: file:; \
         style-src 'unsafe-inline'; font-src data: file:; form-action 'none'; \
         base-uri 'none'"
    )
}

/// プレビューを作れない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewError {
    /// nonce が base64url の文字 (`[A-Za-z0-9_-]+`) だけではない。
    InvalidNonce(String),
    /// nonce 用の乱数が取れない。
    Random(String),
    /// HTML の組み立てに失敗した。
    Format,
}

impl fmt::Display for PreviewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PreviewError::InvalidNonce(n) => {
                write!(f, "nonce は base64url の文字だけにする: {n:?}")
            }
            PreviewError::Random(e) => write!(f, "乱数を取れない: {e}"),
            PreviewError::Format => write!(f, "HTML を組み立てられない"),
        }
    }
}

impl std::error::Error for PreviewError {}

/// `render_html` の設定。
#[derive(Debug, Clone)]
pub struct RenderOptions<'a> {
    /// mermaid.min.js の URL。`MERMAID_CDN` のときだけ SRI を付ける。
    pub mermaid_src: &'a str,
    pub line_numbers: bool,
    pub html_mode: HtmlMode,
    /// None なら safe のとき乱数で作る。指定するなら `[A-Za-z0-9_-]+`。
    pub nonce: Option<&'a str>,
}

impl Default for RenderOptions<'_> {
    fn default() -> Self {
        RenderOptions {
            mermaid_src: MERMAID_CDN,
            line_numbers: false,
            html_mode: HtmlMode::Safe,
            nonce: None,
        }
    }
}

/// ファイル名の拡張子が .md / .markdown (大文字小文字は問わない) か。
pub fn is_markdown_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_lowercase().as_str(), "md" | "markdown"))
}

/// 文書の場所の拡張子が .md / .markdown か (ローカルもリモートも、ファイル名で見る)。
pub fn is_markdown(path: &DocPath) -> bool {
    is_markdown_name(&path.file_name())
}

/// 関連付けられたアプリで開かない拡張子 (小文字)。テキスト形式で、開くとプログラムが動くか、設定が変わるもの。
/// バイナリ形式 (exe など) は、xmemo が文書として開かないので載せない。
/// 漏れは `osdep::is_dangerous` で補う。
pub const BLOCKED_EXTENSIONS: &[&str] = &[
    // スクリプト
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "mjs",
    "cjs",
    "wsf",
    "wsh",
    "wsc",
    "wsb",
    "hta",
    "py",
    "pyw",
    "pyz",
    "rb",
    "rbw",
    "pl",
    "php",
    "lua",
    "tcl",
    "ahk",
    "ah2",
    "au3",
    "sh",
    "bash",
    "zsh",
    "fish",
    "csh",
    "ksh",
    "run",
    // 設定、ショートカット、インストールの定義
    "reg",
    "inf",
    "url",
    "scf",
    "msc",
    "application",
    "appinstaller",
    "jnlp",
    "settingcontent-ms",
    "library-ms",
    "search-ms",
    "desktop",
];

/// M-p で開くときの、ファイルの種類。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewKind {
    /// HTML にして、既定のブラウザで開く。
    Markdown,
    /// 関連付けられたアプリで開く (開く前に `osdep::is_dangerous` と `osdep::association` でも確かめる)。
    Associated,
    /// 開かない。値は表示用の拡張子 (点付きの小文字。例: `.bat`)。
    Blocked(String),
    /// 拡張子が無い (`.bashrc` のような、点で始まるだけの名前を含む)。
    NoExtension,
}

/// ファイル名の中の拡張子の候補 (点なし、書かれたままの大文字小文字)。
///
/// Windows は末尾の点と空白を無視し、`a.bat::$DATA` や `a.bat:x` を代替ストリームとして扱うので、
/// `:` で区切った部分ごとに、末尾の点と空白を除いて調べる。リモートの名前もあるので、OS では分けない。
fn raw_extensions(name: &str) -> impl Iterator<Item = &str> {
    name.split(':').enumerate().filter_map(|(i, part)| {
        let part = part.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
        let (stem, ext) = part.rsplit_once('.')?;
        // 点で始まるだけの名前は拡張子なし。ストリームの名前では、Windows が拡張子とみなすので除かない
        (i > 0 || !stem.is_empty()).then_some(ext)
    })
}

/// ファイル名の中の拡張子の候補の全部 (点なしの小文字)。危険の判定では、1 つでも当てはまれば開かない。
pub(crate) fn extension_candidates(name: &str) -> impl Iterator<Item = String> {
    raw_extensions(name).map(str::to_lowercase)
}

/// 関連付けを調べる拡張子 (点付きの小文字。例: `.html`)。末尾の点と空白、代替ストリームの表記は除く。
/// 無ければ None。文言に出す拡張子にも使える。
pub fn dot_extension(name: &str) -> Option<String> {
    raw_extensions(name)
        .last()
        .map(|e| format!(".{}", e.to_lowercase()))
}

/// ファイル名から種類を決める。大文字小文字は区別せず、末尾の点と空白は除いて比べる。
/// `is_markdown_name` が true の名前は、常に Markdown (`a.md.` のような名前も、ここでは Markdown)。
pub fn preview_kind_name(name: &str) -> PreviewKind {
    if is_markdown_name(name) {
        return PreviewKind::Markdown;
    }
    if let Some(e) = extension_candidates(name).find(|e| BLOCKED_EXTENSIONS.contains(&e.as_str())) {
        return PreviewKind::Blocked(format!(".{e}"));
    }
    match dot_extension(name).as_deref() {
        Some(".md" | ".markdown") => PreviewKind::Markdown,
        Some(_) => PreviewKind::Associated,
        None => PreviewKind::NoExtension,
    }
}

/// 文書の場所の種類 (ローカルもリモートも、ファイル名で見る)。
pub fn preview_kind(path: &DocPath) -> PreviewKind {
    preview_kind_name(&path.file_name())
}

/// `render_html` に渡す元の場所。ローカルはそのパス。リモートは `tmpdir` の下の同名のファイルとして扱う
/// (相対パスの画像は表示できない。元の版と同じ制限)。
pub fn render_source(tmpdir: &Path, path: &DocPath) -> PathBuf {
    match path {
        DocPath::Local(p) => p.clone(),
        DocPath::Remote(_) => tmpdir.join(path.file_name()),
    }
}

/// ローカルの mermaid.min.js の場所 (`osdep::local_data_dir` の下)。
pub fn mermaid_local_path(os: Os, env: &Env) -> PathBuf {
    osdep::local_data_dir(os, env).join("mermaid.min.js")
}

/// ローカルの mermaid.min.js があれば `file://` の URI、無ければ CDN の URL。
pub fn mermaid_src(os: Os, env: &Env) -> String {
    let p = mermaid_local_path(os, env);
    if p.is_file() {
        path_to_file_uri(&p)
    } else {
        MERMAID_CDN.to_owned()
    }
}

/// プレビューの HTML を書く一時ファイル名: `{tmpdir}/{stem}-{sha1(場所)[:8]}.html`。
/// ローカルは絶対パス、リモートは `/ssh:...` の文字列を hash にする (別のホストの同名のファイルが衝突しない)。
pub fn preview_file(tmpdir: &Path, source: &DocPath) -> PathBuf {
    let (stem, hex) = temp_name_parts(source);
    tmpdir.join(format!("{stem}-{hex}.html"))
}

/// 関連付けられたアプリに渡す一時ファイル名: `{tmpdir}/{stem}-{sha1(場所)[:8]}.{元の拡張子}`。
/// 作り方は `preview_file` と同じ。拡張子の末尾の点と空白、代替ストリームの表記は除く (無ければ付けない)。
/// リモートの名前は Windows で使えない文字を含むことがあるので、`_` に変える (`:` が残ると、
/// 代替ストリームに書いてしまう)。パスを作るだけで、書き込みは呼び出し側が行う。
pub fn associated_file(tmpdir: &Path, source: &DocPath) -> PathBuf {
    let (stem, hex) = temp_name_parts(source);
    let name = match raw_extensions(&source.file_name()).last() {
        Some(ext) => format!("{stem}-{hex}.{ext}"),
        None => format!("{stem}-{hex}"),
    };
    tmpdir.join(name.replace(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c), "_"))
}

/// 一時ファイル名の部品: 元の名前から拡張子を除いたものと、場所の sha1 の先頭 8 文字。
fn temp_name_parts(source: &DocPath) -> (String, String) {
    let (key, stem) = match source {
        DocPath::Local(p) => {
            let p = abspath(p);
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            (p.to_string_lossy().into_owned(), stem)
        }
        DocPath::Remote(_) => {
            let stem = Path::new(&source.file_name())
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            (source.to_string(), stem)
        }
    };
    let digest = Sha1::digest(key.as_bytes());
    let hex: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    (stem, hex)
}

/// `secrets.token_urlsafe(16)` 相当 (16 バイトの乱数の base64url、パディング無し)。
pub fn generate_nonce() -> Result<String, PreviewError> {
    let mut buf = [0u8; 16];
    getrandom::fill(&mut buf).map_err(|e| PreviewError::Random(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// 絶対パスにして `.` と `..` を字面で畳む (Python の `os.path.abspath` 相当。シンボリックリンクは辿らない)。
pub fn abspath(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    normpath(&abs)
}

/// `.` と `..` を字面で畳む (Python の `os.path.normpath` 相当)。
pub fn normpath(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::Prefix(_) | Component::RootDir => out.push(c.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                let rooted = out.has_root();
                let can_pop = out
                    .components()
                    .next_back()
                    .is_some_and(|l| matches!(l, Component::Normal(_)));
                if can_pop {
                    out.pop();
                } else if !rooted {
                    out.push("..");
                }
            }
            Component::Normal(s) => out.push(s),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// 絶対パスを `file://` の URI にする (Python の `Path.as_uri` 相当)。
pub fn path_to_file_uri(path: &Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().into_owned().into_bytes();
    let mut s = bytes;
    if cfg!(windows) {
        for b in s.iter_mut() {
            if *b == b'\\' {
                *b = b'/';
            }
        }
    }
    if cfg!(windows) {
        if s.starts_with(b"//") {
            return format!("file:{}", quote_path(&s));
        }
        if s.len() >= 2 && s[1] == b':' {
            let drive = String::from_utf8_lossy(&s[..2]).into_owned();
            return format!("file:///{drive}{}", quote_path(&s[2..]));
        }
    }
    format!("file://{}", quote_path(&s))
}

/// `urllib.parse.quote_from_bytes(b, safe="/")` 相当。
fn quote_path(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Python の `html.escape(s, quote=True)`。
fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// markdown-it の `escapeHtml` (& < > " だけ)。コードブロックの本文用。
fn escape_code(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// "safe" で body の `<meta` の開始を文字にする (meta refresh を止める)。タグごと取り除くと前後が
/// つながって新しいタグができるので、`<` だけを置き換える。タグ名は空白、`/`、`>` か文書の終わりで切れる。
/// 生テキストの要素の中でも、場所によらずすべて置き換える。
fn neutralize_meta(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let is_meta = after
            .get(..4)
            .is_some_and(|h| h.eq_ignore_ascii_case("meta"))
            && after[4..]
                .chars()
                .next()
                .is_none_or(|c| py_space(c) || c == '/' || c == '>');
        out.push_str(if is_meta { "&lt;" } else { "<" });
        rest = after;
    }
    out.push_str(rest);
    out
}

fn ln_span(n: usize) -> String {
    // 区切りの空白は span の中に入れる (外に置くと、番号が absolute のため空白が畳まれる)
    format!("<span class=\"memo-ln\">{n} </span>")
}

/// 何も表示しない生の HTML (コメントだけ、閉じタグだけ) か。
/// 元の版の `\A\s*(?:<!--.*?-->\s*|</[A-Za-z][^>]*>\s*)+\Z`。
fn is_silent_html(s: &str) -> bool {
    let mut rest = s.trim_start_matches(py_space);
    if rest.is_empty() {
        return false;
    }
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("<!--") {
            match r.find("-->") {
                Some(j) => rest = &r[j + 3..],
                None => return false,
            }
        } else if let Some(r) = rest.strip_prefix("</") {
            if !r.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                return false;
            }
            match r.find('>') {
                Some(j) => rest = &r[j + 1..],
                None => return false,
            }
        } else {
            return false;
        }
        rest = rest.trim_start_matches(py_space);
    }
    true
}

/// markdown-it の `validateLink`。危険なスキームは false。
fn is_safe_url(url: &str) -> bool {
    let s = url.trim().to_lowercase();
    let bad = ["vbscript:", "javascript:", "file:", "data:"]
        .iter()
        .any(|p| s.starts_with(p));
    if !bad {
        return true;
    }
    ["gif", "png", "jpeg", "webp"]
        .iter()
        .any(|t| s.starts_with(&format!("data:image/{t};")))
}

fn is_mermaid_info(info: &str) -> bool {
    info.split_whitespace()
        .next()
        .is_some_and(|w| w.eq_ignore_ascii_case("mermaid"))
}

fn line_of(n: &AstNode<'_>) -> usize {
    n.data.borrow().sourcepos.start.line
}

fn new_node<'a>(arena: &'a Arena<'a>, value: NodeValue) -> &'a AstNode<'a> {
    arena.alloc(AstNode::new(RefCell::new(Ast::new_with_sourcepos(
        value,
        Sourcepos::default(),
    ))))
}

fn html_block(literal: String) -> NodeValue {
    let mut b = NodeHtmlBlock::default();
    b.literal = literal;
    NodeValue::HtmlBlock(b)
}

fn is_container(v: &NodeValue) -> bool {
    matches!(
        v,
        NodeValue::BlockQuote | NodeValue::List(_) | NodeValue::Item(_)
    )
}

/// text では生の HTML を文字に変える。危険な URL のリンクは中身の文字だけにする。
fn sanitize_tree<'a>(arena: &'a Arena<'a>, doc: &'a AstNode<'a>, html_mode: HtmlMode) {
    for node in doc.descendants().collect::<Vec<_>>() {
        enum Act {
            Block(String),
            Inline(String),
            Unwrap,
            None,
        }
        let act = match &node.data.borrow().value {
            NodeValue::HtmlBlock(b) if html_mode == HtmlMode::Text => {
                Act::Block(b.literal.trim_end_matches('\n').to_owned())
            }
            NodeValue::HtmlInline(s) if html_mode == HtmlMode::Text => Act::Inline(s.clone()),
            NodeValue::Link(l) | NodeValue::Image(l) if !is_safe_url(&l.url) => Act::Unwrap,
            _ => Act::None,
        };
        match act {
            Act::Block(lit) => {
                node.data.borrow_mut().value = NodeValue::Paragraph;
                node.append(new_node(arena, NodeValue::Text(lit.into())));
            }
            Act::Inline(lit) => node.data.borrow_mut().value = NodeValue::Text(lit.into()),
            Act::Unwrap => {
                for c in node.children().collect::<Vec<_>>() {
                    node.insert_before(c);
                }
                node.detach();
            }
            Act::None => {}
        }
    }
}

/// コードの各行の先頭に、`first` から始まる番号を入れた `<pre><code>` (既定の描画と同じ形)。
fn numbered_code(info: &str, content: &str, first: Option<usize>) -> String {
    let escaped = escape_code(content);
    let mut out = String::from("<pre><code");
    if let Some(lang) = info.split_whitespace().next() {
        out.push_str(&format!(" class=\"language-{}\"", escape_code(lang)));
    }
    out.push('>');
    match first {
        None => out.push_str(&escaped),
        Some(first) => {
            let lines: Vec<&str> = escaped.split('\n').collect();
            let last = if lines.last() == Some(&"") {
                lines.len() - 1
            } else {
                lines.len()
            };
            let parts: Vec<String> = lines
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    if i < last {
                        format!("{}{l}", ln_span(first + i))
                    } else {
                        (*l).to_owned()
                    }
                })
                .collect();
            out.push_str(&parts.join("\n"));
        }
    }
    out.push_str("</code></pre>\n");
    out
}

/// コードブロックを描き換える。mermaid は `<pre class="mermaid">`。行番号ありのときは、
/// ほかのコードも行ごとに番号を付けた HTML にする (使った番号は `used` に入れる)。
fn rewrite_code<'a>(
    node: &'a AstNode<'a>,
    line_numbers: bool,
    used: &mut HashSet<usize>,
    found_mermaid: &mut bool,
) {
    for n in node.descendants().collect::<Vec<_>>() {
        let (info, literal, fenced) = match &n.data.borrow().value {
            NodeValue::CodeBlock(cb) => (cb.info.clone(), cb.literal.clone(), cb.fenced),
            _ => continue,
        };
        let html = if is_mermaid_info(&info) {
            *found_mermaid = true;
            format!("<pre class=\"mermaid\">{}</pre>\n", html_escape(&literal))
        } else if line_numbers {
            // ``` の次の行からコードの行を数える
            let first = if fenced { line_of(n) + 1 } else { line_of(n) };
            if literal.is_empty() {
                numbered_code(&info, &literal, None)
            } else {
                used.insert(first);
                numbered_code(&info, &literal, Some(first))
            }
        } else {
            continue;
        };
        n.data.borrow_mut().value = html_block(html);
    }
}

/// 番号を要素の中に入れる (見出しと段落の先頭)。
fn put_inline_ln<'a>(arena: &'a Arena<'a>, target: &'a AstNode<'a>, n: usize) {
    target.prepend(new_node(arena, NodeValue::HtmlInline(ln_span(n))));
}

/// 番号を入れ物 (項目) の先頭に、ブロックとして入れる。
fn put_block_ln<'a>(arena: &'a Arena<'a>, target: &'a AstNode<'a>, n: usize) {
    target.prepend(new_node(arena, html_block(ln_span(n))));
}

/// ブロックの中で、番号を入れる場所を決めて入れる (元の版の `_mark_line_numbers`)。
fn mark_line_numbers<'a>(arena: &'a Arena<'a>, block: &'a AstNode<'a>, used: &mut HashSet<usize>) {
    for node in block.descendants().collect::<Vec<_>>() {
        enum Kind {
            Item,
            Para,
            Other,
        }
        let kind = match node.data.borrow().value {
            NodeValue::Item(_) => Kind::Item,
            NodeValue::Paragraph | NodeValue::Heading(_) => Kind::Para,
            _ => Kind::Other,
        };
        match kind {
            Kind::Item => {
                let mut start = line_of(node);
                let first = node.first_child();
                if let Some(c) = first
                    && line_of(c) > start
                {
                    // 1 行目が空の項目 ("-" だけの行) は、中身の始まる行にする
                    start = line_of(c);
                }
                let first = first.filter(|c| line_of(c) == start);
                match first {
                    None => {
                        put_block_ln(arena, node, start);
                        used.insert(start);
                    }
                    Some(c) => {
                        enum Where {
                            Inside,
                            Skip,
                            Before,
                        }
                        let w = match &c.data.borrow().value {
                            NodeValue::Paragraph | NodeValue::Heading(_) => Where::Inside,
                            v if is_container(v) => Where::Skip,
                            // 入れ子のリスト・引用は中で番号を付ける。コードは ``` の行に付けない
                            NodeValue::CodeBlock(cb) if !is_mermaid_info(&cb.info) => Where::Skip,
                            _ => Where::Before,
                        };
                        match w {
                            Where::Inside => {
                                put_inline_ln(arena, c, start);
                                used.insert(start);
                            }
                            Where::Before => {
                                put_block_ln(arena, node, start);
                                used.insert(start);
                            }
                            Where::Skip => {}
                        }
                    }
                }
            }
            Kind::Para => {
                let parent_ok = node.parent().is_some_and(|p| {
                    matches!(
                        p.data.borrow().value,
                        NodeValue::BlockQuote | NodeValue::Document
                    )
                });
                if parent_ok {
                    // div の直下に置くと、コピーで番号の後が改行になるため要素の中に入れる
                    let n = line_of(node);
                    put_inline_ln(arena, node, n);
                    used.insert(n);
                }
            }
            Kind::Other => {}
        }
    }
}

/// ブロックで最初に中身を表示するノード (入れ子の入れ物と、何も表示しない生の HTML を飛ばす)。
/// (行, 番号の付かない ``` のコードか) を返す。
fn lead_of<'a>(block: &'a AstNode<'a>) -> Option<(usize, bool)> {
    for d in block.descendants() {
        let data = d.data.borrow();
        if is_container(&data.value) {
            continue;
        }
        if let NodeValue::HtmlBlock(b) = &data.value
            && is_silent_html(&b.literal)
        {
            continue;
        }
        let plain_fence = matches!(&data.value,
            NodeValue::CodeBlock(cb) if cb.fenced && !is_mermaid_info(&cb.info));
        return Some((data.sourcepos.start.line, plain_fence));
    }
    None
}

fn render_node<'a>(node: &'a AstNode<'a>, opts: &Options) -> Result<String, PreviewError> {
    let mut s = String::new();
    format_html(node, opts, &mut s).map_err(|_| PreviewError::Format)?;
    Ok(s)
}

/// トップレベルのブロックごとに描いて `<div class="memo-ln-block">` で包む。
fn render_numbered<'a>(
    arena: &'a Arena<'a>,
    doc: &'a AstNode<'a>,
    opts: &Options,
    found_mermaid: &mut bool,
) -> Result<String, PreviewError> {
    let mut parts = String::new();
    for node in doc.children().collect::<Vec<_>>() {
        let raw_html = match &node.data.borrow().value {
            NodeValue::HtmlBlock(b) => Some(is_silent_html(&b.literal)),
            _ => None,
        };
        if let Some(silent) = raw_html {
            // 生の HTML は div で包まない (<details> などの開きタグだけのブロックが
            // div の終わりで閉じられてしまう)。番号は高さの無い div に入れて前に置く
            if !silent {
                parts.push_str(&format!(
                    "<div class=\"memo-ln-block\">{}</div>\n",
                    ln_span(line_of(node))
                ));
            }
            parts.push_str(&render_node(node, opts)?);
            continue;
        }
        let lead = lead_of(node);
        let mut used = HashSet::new();
        mark_line_numbers(arena, node, &mut used);
        rewrite_code(node, true, &mut used, found_mermaid);
        let inner = render_node(node, opts)?;
        // div の直下の番号は、最初に中身を表示する要素の行にする
        // ("-" だけの行や、コメントだけの行には付けない)
        let n = lead.map_or_else(|| line_of(node), |(l, _)| l);
        let plain_fence = lead.is_some_and(|(_, f)| f);
        if used.contains(&n) || plain_fence {
            // 中の要素が同じ番号を持つなら、div の直下には出さない。
            // コードブロックの ``` の行には番号を付けない (引用の先頭のコードも)
            parts.push_str(&format!("<div class=\"memo-ln-block\">{inner}</div>\n"));
        } else {
            parts.push_str(&format!(
                "<div class=\"memo-ln-block\">{}{inner}</div>\n",
                ln_span(n)
            ));
        }
    }
    Ok(parts)
}

fn valid_nonce(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Markdown を、ブラウザで開く 1 つの HTML 文書にする。`source_path` は `<title>` と `<base>` 用。
pub fn render_html(
    text: &str,
    source_path: &Path,
    options: &RenderOptions<'_>,
) -> Result<String, PreviewError> {
    let html_mode = options.html_mode;
    let safe = html_mode == HtmlMode::Safe;
    if let Some(n) = options.nonce
        && !valid_nonce(n)
    {
        return Err(PreviewError::InvalidNonce(n.to_owned()));
    }
    let nonce: Option<String> = match options.nonce {
        Some(n) => Some(n.to_owned()),
        None if safe => Some(generate_nonce()?),
        None => None,
    };

    let mut copts = Options::default();
    copts.extension.table = true;
    copts.extension.strikethrough = true;
    // 生の HTML は上で text のときだけ文字に変えてあるので、描くときは常に通す
    copts.render.r#unsafe = true;

    let arena = Arena::new();
    let doc = parse_document(&arena, text, &copts);
    sanitize_tree(&arena, doc, html_mode);
    let mut found_mermaid = false;
    let mut body = if options.line_numbers {
        render_numbered(&arena, doc, &copts, &mut found_mermaid)?
    } else {
        rewrite_code(doc, false, &mut HashSet::new(), &mut found_mermaid);
        render_node(doc, &copts)?
    };
    if safe {
        body = neutralize_meta(&body);
    }

    let path = abspath(source_path);
    let mut base = path
        .parent()
        .map_or_else(|| "file:///".to_owned(), path_to_file_uri);
    if !base.ends_with('/') {
        base.push('/');
    }
    let mut script = String::new();
    if found_mermaid {
        let src = options.mermaid_src;
        let sri = if src == MERMAID_CDN {
            format!(" integrity=\"{MERMAID_CDN_INTEGRITY}\" crossorigin=\"anonymous\"")
        } else {
            String::new()
        };
        let attr = match (&nonce, safe) {
            (Some(n), true) => format!(" nonce=\"{}\"", html_escape(n)),
            _ => String::new(),
        };
        script = format!(
            "<script{attr} src=\"{}\"{sri}></script><script{attr}>{MERMAID_JS}</script>\n",
            html_escape(src)
        );
    }
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let title = format!("<title>{}</title>\n", html_escape(&name));
    let base_tag = format!("<base href=\"{}\">\n", html_escape(&base));
    let head = match (&nonce, safe) {
        // charset → base → CSP → script → title → style の順 (safe_csp の注を参照)
        (Some(n), true) => format!(
            "{base_tag}<meta http-equiv=\"Content-Security-Policy\" content=\"{}\">\n{script}{title}",
            safe_csp(n)
        ),
        // charset → title → base → script → style の順
        _ => format!("{title}{base_tag}{script}"),
    };
    let mut css = if options.line_numbers {
        format!("{CSS}{LN_CSS}")
    } else {
        CSS.to_owned()
    };
    if found_mermaid {
        css.push_str(MERMAID_CSS);
    }
    let body_class = if options.line_numbers {
        " class=\"memo-ln-on\""
    } else {
        ""
    };
    Ok(format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n{head}<style>\n{css}</style>\n</head>\n<body{body_class}>\n{body}</body>\n</html>\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "/tmp/a.md";

    fn opts(mode: HtmlMode) -> RenderOptions<'static> {
        RenderOptions {
            html_mode: mode,
            nonce: Some("N"),
            ..Default::default()
        }
    }

    fn rh(text: &str, o: &RenderOptions<'_>) -> String {
        render_html(text, Path::new(SRC), o).unwrap()
    }

    fn safe(text: &str) -> String {
        rh(text, &opts(HtmlMode::Safe))
    }

    fn raw(text: &str) -> String {
        rh(text, &opts(HtmlMode::Raw))
    }

    fn text_mode(text: &str) -> String {
        rh(text, &opts(HtmlMode::Text))
    }

    fn lnum(text: &str, mode: HtmlMode) -> String {
        rh(
            text,
            &RenderOptions {
                line_numbers: true,
                ..opts(mode)
            },
        )
    }

    fn ln(n: usize) -> String {
        format!("<span class=\"memo-ln\">{n} </span>")
    }

    fn body_of(out: &str) -> &str {
        &out[out.find("<body").unwrap()..out.find("</body>").unwrap()]
    }

    fn head_of(out: &str) -> &str {
        &out[out.find("<head>").unwrap()..out.find("</head>").unwrap()]
    }

    fn numbers(out: &str) -> Vec<usize> {
        let pat = "<span class=\"memo-ln\">";
        let mut v = Vec::new();
        let mut rest = out;
        while let Some(i) = rest.find(pat) {
            rest = &rest[i + pat.len()..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if rest[digits.len()..].starts_with(" </span>") {
                v.push(digits.parse().unwrap());
            }
        }
        v
    }

    /// 行番号つきの body の番号。
    fn nums(text: &str) -> Vec<usize> {
        numbers(body_of(&lnum(text, HtmlMode::Safe)))
    }

    fn nums_mode(text: &str, mode: HtmlMode) -> Vec<usize> {
        numbers(body_of(&lnum(text, mode)))
    }

    fn csp_of(out: &str) -> String {
        let key = "<meta http-equiv=\"Content-Security-Policy\" content=\"";
        let i = out.find(key).expect("CSP が無い") + key.len();
        out[i..i + out[i..].find('"').unwrap()].to_owned()
    }

    fn count(hay: &str, needle: &str) -> usize {
        hay.matches(needle).count()
    }

    const MM: &str = "```mermaid\nA --> B\n```\n";

    // test_is_markdown
    #[test]
    fn is_markdown_by_extension() {
        for p in ["a.md", "A.MD", "a.markdown", "/x/b.md", "/ssh:h:/x/b.md"] {
            assert!(is_markdown(&DocPath::parse(p).unwrap()), "{p}");
        }
        for p in ["a.txt", "a.md.txt", "README", "/ssh:h:/x/README"] {
            assert!(!is_markdown(&DocPath::parse(p).unwrap()), "{p}");
        }
        assert!(is_markdown_name("x.MD") && !is_markdown_name("md"));
    }

    fn blocked(ext: &str) -> PreviewKind {
        PreviewKind::Blocked(ext.to_owned())
    }

    // 対象外の全件。大文字、末尾の点と空白、代替ストリームの表記、リモートでも同じ
    #[test]
    fn preview_kind_blocks_every_listed_extension() {
        // 計画 (docs/issue/40/PLANS.md) の「対象外の一覧」
        let want = "bat cmd ps1 psm1 psd1 vbs vbe js jse mjs cjs wsf wsh wsc wsb hta py pyw pyz rb rbw pl php \
                    lua tcl ahk ah2 au3 sh bash zsh fish csh ksh run \
                    reg inf url scf msc application appinstaller jnlp settingcontent-ms library-ms \
                    search-ms desktop";
        assert_eq!(
            BLOCKED_EXTENSIONS,
            want.split_whitespace().collect::<Vec<_>>()
        );
        for e in BLOCKED_EXTENSIONS {
            let want = blocked(&format!(".{e}"));
            let upper = e.to_uppercase();
            for name in [
                format!("a.{e}"),
                format!("a.{upper}"),
                format!("a.html.{e}"),
                format!("a.{e}."),
                format!("a.{e} "),
                format!("a.{e} . ."),
                format!("a.{e}::$DATA"),
                format!("a.{e}:x"),
                format!("a.{e}:x.html"),
                format!("a.{e} :x.html:$DATA"),
                format!("a.html:x.{e}"),
                format!("a.html:.{e}"),
            ] {
                assert_eq!(preview_kind_name(&name), want, "{name:?}");
                let remote = DocPath::parse(&format!("/ssh:h:/x/{name}")).unwrap();
                assert_eq!(preview_kind(&remote), want, "{remote:?}");
            }
            let local = DocPath::Local(Path::new("/x").join(format!("a.{e}")));
            assert_eq!(preview_kind(&local), want, "{local:?}");
        }
    }

    #[test]
    fn preview_kind_cases() {
        use PreviewKind::{Associated, Markdown, NoExtension};
        for (name, want) in [
            ("a.md", Markdown),
            ("A.MARKDOWN", Markdown),
            ("a.bat.md", Markdown),
            ("a.md.", Markdown),
            ("a.md ", Markdown),
            ("a.html", Associated),
            ("a.HTML", Associated),
            ("a.bat.html", Associated),
            ("a.html.", Associated),
            ("a.html::$DATA", Associated),
            ("12:30.html", Associated),
            ("a.eml", Associated),
            ("a.ics", Associated),
            ("a.csv", Associated),
            ("a.tsv", Associated),
            ("a.txt", Associated),
            (".bashrc.txt", Associated),
            // 一覧の拡張子を含むだけ
            ("a.batx", Associated),
            ("a.json", Associated),
            ("README", NoExtension),
            ("bat", NoExtension),
            (".bashrc", NoExtension),
            (".bat", NoExtension),
            ("a.", NoExtension),
            ("a. ", NoExtension),
            ("...", NoExtension),
            ("12:30", NoExtension),
            ("", NoExtension),
        ] {
            assert_eq!(preview_kind_name(name), want, "{name:?}");
        }
        // フォルダー名の拡張子は見ない
        for (p, want) in [
            ("/ssh:h:/x.bat/README", NoExtension),
            ("/ssh:h:/x.bat/a.csv", Associated),
            ("/ssh:h:/x/a.md", Markdown),
            ("/ssh:h:/", NoExtension),
            ("/x.bat/README", NoExtension),
        ] {
            assert_eq!(preview_kind(&DocPath::parse(p).unwrap()), want, "{p}");
        }
    }

    #[test]
    fn dot_extension_is_normalized() {
        for (name, want) in [
            ("a.HTML", Some(".html")),
            ("a.html. ", Some(".html")),
            ("a.html::$DATA", Some(".html")),
            ("a.html:x.txt", Some(".txt")),
            ("a.tar.gz", Some(".gz")),
            ("README", None),
            (".bashrc", None),
        ] {
            assert_eq!(dot_extension(name).as_deref(), want, "{name:?}");
        }
    }

    // 一時ファイルは、プレビューの HTML と同じ名前で、拡張子だけが元のまま
    #[test]
    fn associated_file_keeps_extension() {
        let dir = Path::new("/t");
        for (path, ext) in [
            ("/x/予定 表.ics", ".ics"),
            ("/x/a.CSV", ".CSV"),
            ("/x/a.tar.gz", ".gz"),
            ("/x/README", ""),
            ("/ssh:h:/x/a.html", ".html"),
        ] {
            let p = DocPath::parse(path).unwrap();
            let html = preview_file(dir, &p);
            let want = html.to_str().unwrap().strip_suffix(".html").unwrap();
            assert_eq!(
                associated_file(dir, &p),
                PathBuf::from(format!("{want}{ext}")),
                "{path}"
            );
        }
        // 別のホストの同名のファイルは衝突しない
        let [a, b] = ["/ssh:h1:/x/a.csv", "/ssh:h2:/x/a.csv"]
            .map(|p| associated_file(dir, &DocPath::parse(p).unwrap()));
        assert_ne!(a, b);
    }

    // リモートの名前の、Windows で使えない文字と末尾の点は残さない
    #[test]
    fn associated_file_is_valid_on_windows() {
        for (name, head, tail) in [
            ("12:30.html", "12_30-", ".html"),
            ("a?b*.csv", "a_b_-", ".csv"),
            ("a.html.", "a.html-", ".html"),
            ("a.html::$DATA", "a-", ".html"),
            ("a.h|ml", "a-", ".h_ml"),
        ] {
            let p = DocPath::parse(&format!("/ssh:h:/x/{name}")).unwrap();
            let f = associated_file(Path::new("/t"), &p);
            assert_eq!(f.parent(), Some(Path::new("/t")), "{name}");
            let f = f.file_name().unwrap().to_str().unwrap();
            assert!(f.starts_with(head) && f.ends_with(tail), "{name}: {f}");
            assert!(!f.contains([':', '?', '*', '|']), "{name}: {f}");
        }
    }

    // test_basic_elements (markdown-it の <s> は comrak では <del>)
    #[test]
    fn basic_elements() {
        let out = safe("# T\n\n|a|b|\n|-|-|\n|1|2|\n\n~~x~~\n");
        assert!(out.contains("<h1>T</h1>"));
        assert!(out.contains("<table>"));
        assert!(out.contains("<del>x</del>"));
        assert!(out.contains("<meta charset=\"utf-8\">"));
        assert!(out.starts_with("<!DOCTYPE html>"));
    }

    #[test]
    fn title_escaped() {
        let out = render_html("x", Path::new("/tmp/a<b>&c.md"), &opts(HtmlMode::Safe)).unwrap();
        assert!(out.contains("<title>a&lt;b&gt;&amp;c.md</title>"));
    }

    #[test]
    fn base_href() {
        let d = abspath(Path::new("/tmp/dir"));
        let out = render_html("x", Path::new("/tmp/dir/a.md"), &opts(HtmlMode::Safe)).unwrap();
        assert!(out.contains(&format!("<base href=\"{}/\">", path_to_file_uri(&d))));
        let out = render_html("x", Path::new("/tmp/日本 語/a.md"), &opts(HtmlMode::Safe)).unwrap();
        let d = abspath(Path::new("/tmp/日本 語"));
        let uri = path_to_file_uri(&d);
        assert!(out.contains(&format!("<base href=\"{uri}/\">")));
        assert!(format!("{uri}/").contains("%E6%97%A5%E6%9C%AC%20%E8%AA%9E/"));
    }

    #[cfg(unix)]
    #[test]
    fn base_href_literal_unix() {
        let out = render_html("x", Path::new("/tmp/dir/a.md"), &opts(HtmlMode::Safe)).unwrap();
        assert!(out.contains("<base href=\"file:///tmp/dir/\">"));
        let out = render_html("x", Path::new("/tmp/日本 語/a.md"), &opts(HtmlMode::Safe)).unwrap();
        assert!(out.contains("<base href=\"file:///tmp/%E6%97%A5%E6%9C%AC%20%E8%AA%9E/\">"));
    }

    #[test]
    fn raw_mode_keeps_tags() {
        let out = raw("a <b>x</b><br>y\n");
        assert!(out.contains("<b>x</b>"));
        assert!(out.contains("<br>"));
    }

    #[test]
    fn text_mode_escapes_html() {
        let out = text_mode("a <b>x</b>\n\n<script>alert(1)</script>\n");
        assert!(out.contains("&lt;b&gt;"));
        assert!(!out.contains("<b>"));
        assert!(out.contains("&lt;script&gt;"));
        assert!(!out.contains("<script>alert"));
    }

    #[test]
    fn text_mode_keeps_mermaid_script() {
        let o = RenderOptions {
            mermaid_src: "file:///m.js",
            ..opts(HtmlMode::Text)
        };
        let out = rh(MM, &o);
        assert!(out.contains("<script src=\"file:///m.js\"></script>"));
    }

    #[test]
    fn preview_file_name() {
        let t = Path::new("/tmp/x");
        let d = |s: &str| DocPath::parse(s).unwrap();
        let a = preview_file(t, &d("/x/a.md"));
        assert_eq!(a, preview_file(t, &d("/x/a.md")));
        assert_ne!(a, preview_file(t, &d("/y/a.md")));
        assert_eq!(a.parent().unwrap(), t);
        let name = a.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("a-") && name.ends_with(".html"));
        // a-XXXXXXXX.html (8 桁の 16 進)
        assert_eq!(name.len(), "a-.html".len() + 8);
        // sha1("/x/a.md")[:8] と同じ
        let digest = Sha1::digest(abspath(Path::new("/x/a.md")).to_string_lossy().as_bytes());
        let hex: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
        assert_eq!(name, format!("a-{hex}.html"));
    }

    #[test]
    fn preview_file_name_remote() {
        let t = Path::new("/tmp/x");
        let d = |s: &str| DocPath::parse(s).unwrap();
        let a = preview_file(t, &d("/ssh:h:/x/a.md"));
        assert_ne!(a, preview_file(t, &d("/ssh:h2:/x/a.md")));
        assert_ne!(a, preview_file(t, &d("/ssh:h:/y/a.md")));
        assert_ne!(a, preview_file(t, &d("/x/a.md")));
        let name = a.file_name().unwrap().to_str().unwrap();
        let digest = Sha1::digest(b"/ssh:h:/x/a.md");
        let hex: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
        assert_eq!(name, format!("a-{hex}.html"));
        assert_eq!(render_source(t, &d("/ssh:h:/x/a.md")), t.join("a.md"));
        // Windows ではドライブ名が付く (絶対化)
        #[cfg(unix)]
        assert_eq!(render_source(t, &d("/x/a.md")), Path::new("/x/a.md"));
    }

    #[test]
    fn mermaid_block() {
        let out = safe(MM);
        assert!(out.contains("<pre class=\"mermaid\">A --&gt; B\n</pre>"));
        let out = safe(&MM.replace("mermaid", "Mermaid"));
        assert!(out.contains("<pre class=\"mermaid\">"));
    }

    #[test]
    fn other_fence_unchanged() {
        let out = safe("```python\nx = 1\n```\n");
        assert!(out.contains("<code class=\"language-python\">"));
        assert!(!out.contains("class=\"mermaid\""));
    }

    #[test]
    fn mermaid_script_once() {
        let o = RenderOptions {
            mermaid_src: "https://example.com/m.js",
            ..opts(HtmlMode::Raw)
        };
        let out = rh(&format!("{MM}\n{MM}"), &o);
        assert_eq!(
            count(&out, "<script src=\"https://example.com/m.js\"></script>"),
            1
        );
        assert_eq!(count(&out, "mermaid.initialize"), 1);
        assert!(out.find("<script").unwrap() < out.find("</body>").unwrap());
    }

    #[test]
    fn mermaid_cdn_has_integrity() {
        let out = raw(MM);
        assert!(out.contains(&format!("integrity=\"{MERMAID_CDN_INTEGRITY}\"")));
        assert!(out.contains("crossorigin=\"anonymous\""));
    }

    #[test]
    fn mermaid_file_uri_has_no_integrity() {
        let o = RenderOptions {
            mermaid_src: "file:///tmp/m.js",
            ..opts(HtmlMode::Raw)
        };
        let out = rh(MM, &o);
        assert!(!out.contains("integrity"));
        assert!(!out.contains("crossorigin"));
    }

    #[test]
    fn no_mermaid_no_script() {
        assert!(!safe("# hi\n\n```python\nx\n```\n").contains("<script"));
    }

    // test_mermaid_local_path / test_mermaid_local_path_windows / test_mermaid_src(_windows)
    #[test]
    fn mermaid_local_path_by_os() {
        let env = Env::new("/h").with("XDG_DATA_HOME", "/xdg");
        assert_eq!(
            mermaid_local_path(Os::Linux, &env),
            Path::new("/xdg/xmemo/mermaid.min.js")
        );
        let env = Env::new("/h").with("HOME", "/home/u");
        assert_eq!(
            mermaid_local_path(Os::Linux, &env),
            Path::new("/home/u/.local/share/xmemo/mermaid.min.js")
        );
        let env = Env::new("/h")
            .with("LOCALAPPDATA", "/local")
            .with("XDG_DATA_HOME", "/ignored");
        assert_eq!(
            mermaid_local_path(Os::Windows, &env),
            Path::new("/local/xmemo/mermaid.min.js")
        );
        // パッケージ (MSIX) 版
        let env = env.with_package_family("cbtks.xmemo_0123456789abc");
        assert_eq!(
            mermaid_local_path(Os::Windows, &env),
            Path::new(
                "/local/Packages/cbtks.xmemo_0123456789abc/LocalCache/Local/xmemo/mermaid.min.js"
            )
        );
    }

    #[test]
    fn mermaid_src_prefers_local_file() {
        for os in [Os::Linux, Os::Windows] {
            let d = tempfile::tempdir().unwrap();
            let key = if os == Os::Windows {
                "LOCALAPPDATA"
            } else {
                "XDG_DATA_HOME"
            };
            let env = Env::new(d.path()).with(key, d.path().to_str().unwrap());
            assert_eq!(mermaid_src(os, &env), MERMAID_CDN);
            let f = d.path().join("xmemo").join("mermaid.min.js");
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(&f, "//").unwrap();
            let got = mermaid_src(os, &env);
            assert_eq!(got, path_to_file_uri(&f));
            assert!(got.starts_with("file://"));
        }
    }

    #[test]
    fn css_follows_browser_color_scheme() {
        let out = safe("x");
        assert!(out.contains("color-scheme: light dark"));
        assert!(out.contains("prefers-color-scheme: dark"));
    }

    // ---- 行番号 (#47) ----
    const LN_SAMPLE: &str = concat!(
        "\n",                           // 1
        "# 見出し\n",                   // 2
        "\n",                           // 3
        "段落 1 行目\n",                // 4
        "段落 2 行目\n",                // 5
        "\n",                           // 6
        "\n",                           // 7
        "\n",                           // 8
        "後の段落\n",                   // 9
        "\n",                           // 10
        "- 項目 A\n",                   // 11
        "  - 入れ子 A-1\n",             // 12
        "    - 3 段目\n",               // 13
        "- 項目 B\n",                   // 14
        "\n",                           // 15
        "> 引用 1\n",                   // 16
        ">\n",                          // 17
        "> > 入れ子の引用\n",           // 18
        "\n",                           // 19
        "| a | b |\n",                  // 20
        "|---|---|\n",                  // 21
        "| 1 | 2 |\n",                  // 22
        "\n",                           // 23
        "---\n",                        // 24
        "\n",                           // 25
        "<div class=\"raw\">x</div>\n", // 26
        "\n",                           // 27
        "```mermaid\n",                 // 28
        "A --> B\n",                    // 29
        "```\n",                        // 30
        "\n",                           // 31
        "最後\n",                       // 32
    );

    #[test]
    fn line_numbers_off_is_unchanged() {
        let texts = [
            "# T\n\n|a|b|\n|-|-|\n|1|2|\n\n~~x~~\n",
            MM,
            LN_SAMPLE,
            "```python\nx = '<a>'\n```\n\n    y\n",
        ];
        for t in texts {
            for mode in [HtmlMode::Raw, HtmlMode::Text, HtmlMode::Safe] {
                let a = rh(t, &opts(mode));
                let b = rh(
                    t,
                    &RenderOptions {
                        line_numbers: false,
                        ..opts(mode)
                    },
                );
                assert_eq!(a, b);
                assert!(!body_of(&a).contains("memo-ln"));
                assert!(!a.contains(LN_CSS));
                assert!(a.contains("<body>\n"));
            }
        }
    }

    #[test]
    fn line_numbers_positions() {
        let out = lnum(LN_SAMPLE, HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!("<h1>{}見出し</h1>", ln(2))));
        assert!(out.contains(&format!("<p>{}段落 1 行目\n段落 2 行目</p>", ln(4))));
        assert!(out.contains(&format!("<p>{}後の段落</p>", ln(9))));
        assert!(out.contains(&format!("<li>{}項目 A", ln(11))));
        assert!(out.contains(&format!("<li>{}入れ子 A-1", ln(12))));
        assert!(out.contains(&format!("<li>{}3 段目", ln(13))));
        assert!(out.contains(&format!("<li>{}項目 B", ln(14))));
        assert!(out.contains(&format!("<p>{}引用 1</p>", ln(16))));
        assert!(out.contains(&format!("<p>{}入れ子の引用</p>", ln(18))));
        assert!(out.contains(&format!("<div class=\"memo-ln-block\">{}<table>", ln(20))));
        assert!(out.contains(&format!("<div class=\"memo-ln-block\">{}<hr />", ln(24))));
        assert!(out.contains(&format!(
            "<div class=\"memo-ln-block\">{}</div>\n<div class=\"raw\">x</div>",
            ln(26)
        )));
        assert!(out.contains(&format!(
            "<div class=\"memo-ln-block\">{}<pre class=\"mermaid\">",
            ln(28)
        )));
        assert!(out.contains(&format!("<p>{}最後</p>", ln(32))));
        assert_eq!(
            numbers(out),
            vec![2, 4, 9, 11, 12, 13, 14, 16, 18, 20, 24, 26, 28, 32]
        );
    }

    #[test]
    fn line_numbers_body_class_and_blocks() {
        let out = lnum("# a\n\nb\n", HtmlMode::Safe);
        assert!(out.contains("<body class=\"memo-ln-on\">"));
        assert_eq!(count(&out, "<div class=\"memo-ln-block\">"), 2);
    }

    #[test]
    fn line_numbers_no_duplicate() {
        let out = lnum(LN_SAMPLE, HtmlMode::Safe);
        let n = numbers(body_of(&out));
        let set: HashSet<_> = n.iter().collect();
        assert_eq!(n.len(), set.len());
        assert!(out.contains("<div class=\"memo-ln-block\"><ul>"));
        assert!(out.contains("<div class=\"memo-ln-block\"><blockquote>"));
    }

    #[test]
    fn line_numbers_loose_list() {
        let out = lnum("1. 一\n2. 二\n\n   二の段落\n3. 三\n", HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!("<li>\n<p>{}一</p>", ln(1))));
        assert!(out.contains(&format!("<li>\n<p>{}二</p>", ln(2))));
        assert!(out.contains("<p>二の段落</p>"));
        assert!(out.contains(&format!("<li>\n<p>{}三</p>", ln(5))));
        assert_eq!(numbers(out), vec![1, 2, 5]);
    }

    #[test]
    fn line_numbers_fence_code() {
        let text = "前\n\n```python\nif a < b:\n    s = \"x\" + 'y' & z\n\n    return\n```\n";
        let out = lnum(text, HtmlMode::Safe);
        let out = body_of(&out);
        let want = format!(
            "<div class=\"memo-ln-block\"><pre><code class=\"language-python\">{}if a &lt; b:\n{}    s = &quot;x&quot; + 'y' &amp; z\n{}\n{}    return\n</code></pre>\n</div>",
            ln(4),
            ln(5),
            ln(6),
            ln(7)
        );
        assert!(out.contains(&want), "{out}");
        // ``` の行 (3 行目と 8 行目) には番号を付けず、空の行も出さない
        assert_eq!(numbers(out), vec![1, 4, 5, 6, 7]);
        assert!(!out.contains("<code class=\"language-python\">\n"));
    }

    fn pre_code(s: &str) -> &str {
        let i = s.find("<pre><code").unwrap();
        let j = s[i..].find("</pre>").unwrap() + i + "</pre>".len();
        &s[i..j]
    }

    fn strip_ln(s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        let pat = "<span class=\"memo-ln\">";
        while let Some(i) = rest.find(pat) {
            out.push_str(&rest[..i]);
            let r = &rest[i..];
            let end = r.find("</span>").unwrap() + "</span>".len();
            rest = &r[end..];
        }
        out.push_str(rest);
        out
    }

    #[test]
    fn line_numbers_fence_matches_default_escaping() {
        let text = "```js extra\nx = '<&>\"'\ny\n```\n";
        let plain = safe(text);
        let numbered = lnum(text, HtmlMode::Safe);
        let code = pre_code(&plain);
        assert!(code.starts_with("<pre><code class=\"language-js\">"));
        let got = pre_code(&numbered);
        assert_eq!(strip_ln(got), code);
        assert_eq!(numbers(got), vec![2, 3]);
    }

    #[test]
    fn line_numbers_fence_without_lang_and_empty() {
        let out = lnum("```\na\n```\n\n```\n```\n", HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!("<pre><code>{}a\n</code></pre>", ln(2))));
        assert!(out.contains("<pre><code></code></pre>"));
        assert_eq!(numbers(out), vec![2]);
    }

    #[test]
    fn line_numbers_indented_code() {
        let out = lnum("段落\n\n    x = 1\n    y = 2\n\n    z <\n", HtmlMode::Safe);
        let out = body_of(&out);
        let want = format!(
            "<div class=\"memo-ln-block\"><pre><code>{}x = 1\n{}y = 2\n{}\n{}z &lt;\n</code></pre>\n</div>",
            ln(3),
            ln(4),
            ln(5),
            ln(6)
        );
        assert!(out.contains(&want), "{out}");
        assert_eq!(numbers(out), vec![1, 3, 4, 5, 6]);
    }

    #[test]
    fn line_numbers_code_in_list() {
        let out = lnum("- 項目\n\n  ```\n  a\n  ```\n", HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!("<pre><code>{}a\n</code></pre>", ln(4))));
        assert_eq!(numbers(out), vec![1, 4]);
    }

    #[test]
    fn line_numbers_mermaid_unchanged() {
        let text = format!("x\n\n{MM}");
        let plain = safe(&text);
        let out = lnum(&text, HtmlMode::Safe);
        let pre = "<pre class=\"mermaid\">A --&gt; B\n</pre>";
        assert!(plain.contains(pre));
        assert!(out.contains(&format!(
            "<div class=\"memo-ln-block\">{}{pre}\n</div>",
            ln(3)
        )));
        assert_eq!(numbers(body_of(&out)), vec![1, 3]);
        assert_eq!(count(&out, "mermaid.initialize"), 1);
    }

    #[test]
    fn line_numbers_text_and_raw() {
        let text = "a\n\n<div>x</div>\n\n<b>y</b> z\n";
        let out = lnum(text, HtmlMode::Text);
        let out = body_of(&out);
        assert!(!out.contains("<div>x</div>"));
        assert!(out.contains(&format!("<p>{}&lt;div&gt;x&lt;/div&gt;</p>", ln(3))));
        assert!(out.contains(&format!("<p>{}&lt;b&gt;y&lt;/b&gt; z</p>", ln(5))));
        let out = lnum(text, HtmlMode::Raw);
        let out = body_of(&out);
        assert!(out.contains(&format!(
            "<div class=\"memo-ln-block\">{}</div>\n<div>x</div>",
            ln(3)
        )));
        assert!(out.contains(&format!("<p>{}<b>y</b> z</p>", ln(5))));
    }

    #[test]
    fn line_numbers_safe_equals_raw() {
        let text = "a\n\n<div>x</div>\n\n<b>y</b> z\n";
        let s = lnum(text, HtmlMode::Safe);
        let r = lnum(text, HtmlMode::Raw);
        assert_eq!(body_of(&s), body_of(&r));
        assert!(!numbers(body_of(&s)).is_empty());
        assert!(s.contains(&format!("<p>{}<b>y</b> z</p>", ln(5))));
        for t in [MM, LN_SAMPLE] {
            assert_eq!(
                numbers(body_of(&lnum(t, HtmlMode::Safe))),
                numbers(body_of(&lnum(t, HtmlMode::Raw)))
            );
        }
    }

    #[test]
    fn line_numbers_css() {
        let out = lnum("x", HtmlMode::Safe);
        let css = &out[out.find("<style>").unwrap()..out.find("</style>").unwrap()];
        for k in [
            ".memo-ln {",
            ".memo-ln-block",
            "body.memo-ln-on",
            "@media print",
            "white-space: pre",
        ] {
            assert!(css.contains(k), "{k}");
        }
        assert!(!css.contains("::before"));
        assert!(!safe("x").contains("@media print"));
    }

    #[test]
    fn line_numbers_html_block_not_wrapped() {
        let text = "<details>\n<summary>S</summary>\n\nhello\n\n</details>\n";
        let out = lnum(text, HtmlMode::Safe);
        let out = body_of(&out);
        let want = format!(
            "<div class=\"memo-ln-block\">{}</div>\n<details>\n<summary>S</summary>\n<div class=\"memo-ln-block\"><p>{}hello</p>\n</div>\n</details>\n",
            ln(1),
            ln(4)
        );
        assert!(out.contains(&want), "{out}");
        assert_eq!(numbers(out), vec![1, 4]);
    }

    #[test]
    fn line_numbers_html_comment_has_no_number() {
        let out = lnum("<!-- note -->\n\ntext\n", HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains("<!-- note -->"));
        assert_eq!(numbers(out), vec![3]);
    }

    #[test]
    fn line_numbers_list_item_with_empty_first_line() {
        let out = lnum("-\n  foo\n- bar\n", HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!("<li>{}foo</li>", ln(2))));
        assert!(out.contains(&format!("<li>{}bar</li>", ln(3))));
    }

    #[test]
    fn line_numbers_heading_in_blockquote() {
        let out = lnum("> para\n>\n> # H\n", HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!("<p>{}para</p>", ln(1))));
        assert!(out.contains(&format!("<h1>{}H</h1>", ln(3))));
        assert_eq!(nums("> # H\n"), vec![1]);
    }

    #[test]
    fn line_numbers_fence_at_blockquote_start() {
        assert_eq!(nums("> ```\n> a\n> ```\n"), vec![2]);
    }

    #[test]
    fn line_numbers_ignores_user_span() {
        let text = "a\n\n<p><span class=\"memo-ln\">3 </span>x</p>\n";
        let out = lnum(text, HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!(
            "<div class=\"memo-ln-block\">{}</div>\n<p><span class=\"memo-ln\">3 </span>x</p>",
            ln(3)
        )));
    }

    #[test]
    fn line_numbers_fence_at_list_item_start() {
        assert_eq!(nums("- ```\n  x\n  ```\n"), vec![2]);
    }

    #[test]
    fn line_numbers_nested_container_in_list_item_no_duplicate() {
        for text in ["- - a\n  - b\n", "1. - a\n", "- > a\n"] {
            let n = nums(text);
            let set: HashSet<_> = n.iter().collect();
            assert!(n[0] == 1 && n.len() == set.len(), "{text:?} {n:?}");
        }
    }

    #[test]
    fn line_numbers_list_with_empty_first_line_has_one_number() {
        assert_eq!(nums("-\n  foo\n"), vec![2]);
    }

    #[test]
    fn line_numbers_blockquote_starting_with_comment() {
        assert_eq!(nums_mode("> <!-- c -->\n> a\n", HtmlMode::Raw), vec![2]);
    }

    #[test]
    fn line_numbers_heading_in_list_item_inside_element() {
        let out = lnum("- # h\n", HtmlMode::Safe);
        let out = body_of(&out);
        assert!(out.contains(&format!("<h1>{}h</h1>", ln(1))));
        assert_eq!(numbers(out), vec![1]);
    }

    #[test]
    fn line_numbers_blockquote_starting_with_table_or_mermaid() {
        assert_eq!(nums("> | a |\n> |---|\n> | b |\n"), vec![1]);
        assert_eq!(nums("\n> ```mermaid\n> A\n> ```\n"), vec![2]);
    }

    // ---- html_mode ----
    #[test]
    fn html_mode_values() {
        for (m, s) in [
            (HtmlMode::Text, "text"),
            (HtmlMode::Safe, "safe"),
            (HtmlMode::Raw, "raw"),
        ] {
            assert_eq!(m.as_str(), s);
            assert_eq!(HtmlMode::normalize(s), m);
        }
        assert_eq!(HtmlMode::default(), HtmlMode::Safe);
        for v in ["", "unknown", "SAFE"] {
            assert_eq!(HtmlMode::normalize(v), HtmlMode::Safe);
        }
        assert_eq!(RenderOptions::default().html_mode, HtmlMode::Safe);
    }

    #[test]
    fn safe_keeps_tags() {
        let text =
            "<details><summary>s</summary>d</details>\n\na<br>b <img src=\"x.png\" width=\"40\">\n";
        let out = safe(text);
        let out = body_of(&out);
        assert!(out.contains("<details><summary>s</summary>d</details>"));
        assert!(out.contains("<br>"));
        assert!(out.contains("<img src=\"x.png\" width=\"40\">"));
    }

    #[test]
    fn safe_csp_directives() {
        let o = RenderOptions {
            nonce: Some("abc123"),
            ..Default::default()
        };
        let out = rh("x", &o);
        let csp = csp_of(&out);
        assert!(csp.contains("script-src 'nonce-abc123'"));
        let script_src: Vec<_> = csp
            .split(';')
            .filter(|d| d.trim().starts_with("script-src"))
            .collect();
        assert_eq!(script_src.len(), 1);
        assert!(!script_src[0].contains("'unsafe-inline'"));
        assert!(!script_src[0].contains("'unsafe-eval'"));
        assert!(csp.contains("default-src 'none'"));
    }

    #[test]
    fn safe_head_order() {
        let out = safe("x");
        let head = head_of(&out);
        let keys = [
            "<meta charset=\"utf-8\">",
            "<base ",
            "Content-Security-Policy",
            "<title>",
            "<style>",
        ];
        let pos: Vec<usize> = keys.iter().map(|k| head.find(k).unwrap()).collect();
        let mut sorted = pos.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(pos, sorted);
        let base = path_to_file_uri(&abspath(Path::new("/tmp")));
        assert!(head.contains(&format!("<base href=\"{}/\">", base.trim_end_matches('/'))));
    }

    #[test]
    fn safe_neutralizes_meta_refresh() {
        let tags = [
            "<meta http-equiv=\"refresh\" content=\"0;url=http://e.example/\">",
            "<META HTTP-EQUIV=\"REFRESH\" CONTENT=\"0;url=http://e.example/\">",
            "<meta\nhttp-equiv=\"refresh\"\ncontent=\"0;url=http://e.example/\">",
            "<meta   http-equiv = \"refresh\" content=\"0\" />",
            "<div>\n<me<meta>ta http-equiv=\"refresh\" content=\"0;url=http://e.example/\">",
            "<div>\n<meta http-equiv=\"refresh\" content=\"0;url=http://e.example/\"",
            "<meta/http-equiv=\"refresh\" content=\"0;url=http://e.example/\">",
        ];
        for tag in tags {
            let text = format!("a\n\n{tag}\n\nb\n");
            let out = safe(&text);
            let body = body_of(&out).to_lowercase();
            assert!(!body.contains("<meta"), "{tag}");
            assert!(body.contains("&lt;meta"), "{tag}");
            assert!(head_of(&out).contains("<meta charset=\"utf-8\">"));
            assert!(head_of(&out).contains("Content-Security-Policy"));
            assert!(body_of(&raw(&text)).to_lowercase().contains("refresh"));
        }
    }

    #[test]
    fn safe_mermaid_nonce_cdn() {
        let o = RenderOptions {
            nonce: Some("N1"),
            ..Default::default()
        };
        let out = rh(MM, &o);
        assert!(out.contains(&format!(
            "<script nonce=\"N1\" src=\"{MERMAID_CDN}\" integrity=\"{MERMAID_CDN_INTEGRITY}\" crossorigin=\"anonymous\"></script>"
        )));
        assert!(out.contains(&format!("<script nonce=\"N1\">{MERMAID_JS}</script>")));
        assert!(MERMAID_JS.starts_with("if (window.mermaid) {"));
        assert!(MERMAID_JS.contains(
            "mermaid.initialize({startOnLoad: !run, theme: matchMedia(\"(prefers-color-scheme: dark)\").matches ? \"dark\" : \"default\"});"
        ));
        assert!(MERMAID_JS.contains(".filter((e) => !e.querySelector(\".mermaid\"))"));
        assert!(MERMAID_JS.contains("await mermaid.run({nodes});"));
        assert!(csp_of(&out).contains("script-src 'nonce-N1'"));
    }

    #[test]
    fn mermaid_theme_follows_browser() {
        for mode in [HtmlMode::Safe, HtmlMode::Raw, HtmlMode::Text] {
            let out = rh(MM, &opts(mode));
            let start = out.find("mermaid.initialize(").unwrap();
            let init = &out[start..start + out[start..].find("</script>").unwrap()];
            assert!(init.contains(
                "theme: matchMedia(\"(prefers-color-scheme: dark)\").matches ? \"dark\" : \"default\""
            ));
        }
    }

    #[test]
    fn mermaid_theme_does_not_change_csp() {
        let out = safe(MM);
        assert_eq!(csp_of(&out), safe_csp("N"));
        assert_eq!(count(&out, "<script"), 2);
    }

    #[test]
    fn safe_mermaid_nonce_local() {
        let o = RenderOptions {
            mermaid_src: "file:///m.js",
            nonce: Some("N2"),
            ..Default::default()
        };
        let out = rh(MM, &o);
        assert!(out.contains("<script nonce=\"N2\" src=\"file:///m.js\"></script>"));
        assert!(out.contains("<script nonce=\"N2\">if (window.mermaid) {"));
        assert!(!out.contains("integrity"));
    }

    fn script_tags(out: &str) -> Vec<&str> {
        let mut v = Vec::new();
        let mut rest = out;
        while let Some(i) = rest.find("<script") {
            let r = &rest[i..];
            let e = r.find('>').unwrap();
            v.push(&r[..=e]);
            rest = &r[e..];
        }
        v
    }

    #[test]
    fn safe_document_script_has_no_nonce() {
        let o = RenderOptions {
            mermaid_src: "file:///m.js",
            nonce: Some("N3"),
            ..Default::default()
        };
        let out = rh("```mermaid\nA\n```\n\n<script>alert(1)</script>\n", &o);
        assert!(out.contains("<script>alert(1)</script>"));
        let scripts = script_tags(&out);
        assert_eq!(
            scripts
                .iter()
                .filter(|s| **s == "<script nonce=\"N3\">")
                .count(),
            1
        );
        let plain: Vec<_> = scripts.iter().filter(|s| !s.contains("nonce")).collect();
        assert_eq!(plain, vec![&"<script>"]);
    }

    #[test]
    fn safe_head_order_mermaid() {
        let out = safe(MM);
        let head = head_of(&out);
        let keys = [
            "Content-Security-Policy",
            "<script nonce=\"N\" src=",
            "<script nonce=\"N\">if (window.mermaid) {",
            "<title>",
        ];
        let pos: Vec<usize> = keys.iter().map(|k| head.find(k).unwrap()).collect();
        assert!(pos.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn safe_mermaid_script_before_document() {
        let tails = [
            "<script src=\"https://evil.example/x.js\" a=",
            "<script",
            "<script a=",
            "<img a=\"",
            "<!--",
            "<textarea>",
        ];
        for tail in tails {
            let out = safe(&format!("{MM}\n{tail}"));
            assert_eq!(count(&out, "nonce=\"N\""), 2, "{tail}");
            let body_start = out.find("<body").unwrap();
            assert!(
                out.match_indices("nonce=\"N\"")
                    .all(|(i, _)| i < body_start)
            );
            assert!(!body_of(&out).contains("nonce"));
        }
    }

    #[test]
    fn mermaid_script_in_head() {
        for mode in [HtmlMode::Raw, HtmlMode::Text] {
            let out = rh(MM, &opts(mode));
            assert!(out.find("<base ").unwrap() < out.find("<script").unwrap());
            assert!(out.find("<script").unwrap() < out.find("</head>").unwrap());
            assert!(!out[out.find("<body").unwrap()..].contains("<script src="));
        }
    }

    #[test]
    fn no_script_after_body_content() {
        for mode in [HtmlMode::Text, HtmlMode::Safe, HtmlMode::Raw] {
            let out = rh(MM, &opts(mode));
            assert!(out.ends_with("</body>\n</html>\n"));
            let after_head = out.split("</head>").nth(1).unwrap();
            assert!(!after_head.contains("mermaid.initialize"));
            assert!(!after_head.contains("mermaid.min.js"));
            assert!(!after_head.contains("<script src="));
        }
    }

    #[test]
    fn mermaid_css_only_with_mermaid() {
        for line_numbers in [false, true] {
            let o = RenderOptions {
                line_numbers,
                ..opts(HtmlMode::Safe)
            };
            let ln_css = if line_numbers { LN_CSS } else { "" };
            let out = rh(MM, &o);
            assert!(out.contains(&format!("<style>\n{CSS}{ln_css}{MERMAID_CSS}</style>")));
            let out = rh("# a\n", &o);
            assert!(!out.contains(MERMAID_CSS));
        }
    }

    #[test]
    fn mermaid_script_has_no_closing_tag() {
        let js = MERMAID_JS.to_ascii_lowercase();
        assert!(!js.contains("</script"));
        assert!(!js.contains("<!--"));
    }

    #[test]
    fn mermaid_viewer_in_all_modes() {
        for (mode, nonces) in [(HtmlMode::Text, 0), (HtmlMode::Safe, 2), (HtmlMode::Raw, 0)] {
            let out = rh(MM, &opts(mode));
            let head = head_of(&out);
            assert!(head.contains("dialog.showModal();"));
            assert!(head.contains("dialog.memo-view {"));
            assert_eq!(count(&out, "<script"), 2);
            assert_eq!(count(&out, "<script nonce=\"N\""), nonces);
        }
    }

    #[test]
    fn mermaid_uses_own_class_names() {
        for s in [MERMAID_CSS, MERMAID_JS] {
            assert!(!s.contains("xv-"));
        }
        assert!(MERMAID_CSS.contains("memo-ln-on"));
        assert!(MERMAID_JS.contains("memo-ln-block"));
    }

    #[test]
    fn safe_nonce_random_when_omitted() {
        let o = RenderOptions::default();
        let a = rh(MM, &o);
        let b = rh(MM, &o);
        let pick = |s: &str| {
            let k = "script-src 'nonce-";
            let i = s.find(k).unwrap() + k.len();
            s[i..i + s[i..].find('\'').unwrap()].to_owned()
        };
        let (na, nb) = (pick(&a), pick(&b));
        assert!(!na.is_empty() && !nb.is_empty() && na != nb);
        assert!(valid_nonce(&na));
        assert!(a.contains(&format!("nonce=\"{na}\"")));
        assert_ne!(a, b);
    }

    #[test]
    fn generated_nonce_is_urlsafe_22_chars() {
        let n = generate_nonce().unwrap();
        assert_eq!(n.len(), 22);
        assert!(valid_nonce(&n));
    }

    #[test]
    fn default_is_safe() {
        let texts = [
            "a <b>x</b>\n\n<script>alert(1)</script>\n",
            MM,
            "<meta http-equiv=\"refresh\" content=\"0\">\n",
        ];
        for t in texts {
            for ln_on in [false, true] {
                let a = rh(
                    t,
                    &RenderOptions {
                        nonce: Some("N"),
                        line_numbers: ln_on,
                        ..Default::default()
                    },
                );
                let b = rh(
                    t,
                    &RenderOptions {
                        html_mode: HtmlMode::Safe,
                        nonce: Some("N"),
                        line_numbers: ln_on,
                        ..Default::default()
                    },
                );
                assert_eq!(a, b);
            }
        }
        let out = rh(texts[2], &RenderOptions::default());
        assert!(out.contains("Content-Security-Policy"));
        assert!(out.contains("script-src 'nonce-"));
        assert!(!body_of(&out).contains("<meta"));
    }

    #[test]
    fn raw_and_text_have_no_csp_or_nonce() {
        let texts = [
            "a <b>x</b>\n\n<script>alert(1)</script>\n",
            MM,
            "<meta http-equiv=\"refresh\" content=\"0\">\n",
        ];
        for t in texts {
            for ln_on in [false, true] {
                for mode in [HtmlMode::Raw, HtmlMode::Text] {
                    let out = rh(
                        t,
                        &RenderOptions {
                            line_numbers: ln_on,
                            ..opts(mode)
                        },
                    );
                    assert!(!out.contains("Content-Security-Policy"));
                    assert!(!out.contains("nonce"));
                }
            }
        }
    }

    #[test]
    fn nonce_valid() {
        let generated = generate_nonce().unwrap();
        for n in ["N", "abc123", "A-_z9", generated.as_str()] {
            let o = RenderOptions {
                nonce: Some(n),
                ..Default::default()
            };
            assert!(csp_of(&rh("x", &o)).contains(&format!("'nonce-{n}'")));
        }
    }

    #[test]
    fn nonce_invalid() {
        let bad = [
            "a\"b",
            "a;b",
            "a b",
            "a\tb",
            "",
            "a+b",
            "a/b",
            "ab=",
            "ノンス",
            "a'b",
        ];
        for mode in [HtmlMode::Safe, HtmlMode::Raw, HtmlMode::Text] {
            for n in bad {
                let o = RenderOptions {
                    html_mode: mode,
                    nonce: Some(n),
                    ..Default::default()
                };
                assert!(
                    matches!(
                        render_html("x", Path::new(SRC), &o),
                        Err(PreviewError::InvalidNonce(_))
                    ),
                    "{n:?}"
                );
            }
        }
    }

    #[test]
    fn meta_inside_raw_text_elements_is_escaped_in_safe() {
        // 仕様 (#83 決定 A): body の <meta は場所によらず文字にする
        for t in [
            "<style>/* <meta */</style>\n",
            "<textarea><meta x></textarea>\n",
        ] {
            let s = safe(t);
            assert!(body_of(&s).contains("&lt;meta") && !body_of(&s).contains("<meta"));
            let r = raw(t);
            assert!(body_of(&r).contains("<meta") && !body_of(&r).contains("&lt;meta"));
        }
    }

    #[test]
    fn safe_keeps_tags_starting_with_meta() {
        let out = safe("<svg><metadata>x</metadata></svg>\n");
        assert!(body_of(&out).contains("<metadata>x</metadata>"));
    }

    // ---- 新規 (comrak への移植で足したもの) ----
    #[test]
    fn dangerous_link_urls_are_neutralized() {
        for mode in [HtmlMode::Safe, HtmlMode::Raw, HtmlMode::Text] {
            let out = rh(
                "[a](javascript:alert(1)) [b](JavaScript:x) ![c](vbscript:x) [d](data:text/html;base64,AA) <javascript:alert(1)>\n",
                &opts(mode),
            );
            let body = body_of(&out).to_lowercase();
            assert!(!body.contains("href=\"javascript"), "{body}");
            assert!(!body.contains("href=\"vbscript"));
            assert!(!body.contains("src=\"vbscript"));
            assert!(!body.contains("href=\"data:text"));
        }
        let out = safe("[ok](https://example.com/) ![i](data:image/png;base64,AA)\n");
        assert!(out.contains("href=\"https://example.com/\""));
        assert!(out.contains("src=\"data:image/png;base64,AA\""));
    }

    #[test]
    fn normpath_and_file_uri() {
        assert_eq!(normpath(Path::new("/a/b/../c/./d")), Path::new("/a/c/d"));
        assert_eq!(normpath(Path::new("/../a")), Path::new("/a"));
        assert_eq!(normpath(Path::new("a/../..")), Path::new(".."));
        #[cfg(unix)]
        assert_eq!(
            path_to_file_uri(Path::new("/a b/日")),
            "file:///a%20b/%E6%97%A5"
        );
    }

    #[test]
    fn silent_html_detection() {
        for s in ["<!-- x -->\n", "</div>\n", "  <!--a--> </p>\n<!--b-->"] {
            assert!(is_silent_html(s), "{s:?}");
        }
        for s in ["", "<div>", "<!-- x --> text", "<!-- open", "</>", "<br>"] {
            assert!(!is_silent_html(s), "{s:?}");
        }
    }
}
