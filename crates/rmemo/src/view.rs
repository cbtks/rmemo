//! 編集領域の描画: 表示行を作って Slint のモデルに入れ、キャレット、スクロールバー、ステータスバーを更新する。
//!
//! 本文は `Editor` (ropey) が持ち、ここでは見えている表示行だけを `RowData` にする。
//! 変換中の文字 (preedit) は、キャレットのある論理行に差し込んだ文字列として折り返しを計算し直し、
//! その行の表示行を差し替えて描く (ここで作るのは描画用で、本文は変えない)。

use memo_core::editor::{encoding_label, newline_label};
use memo_core::layout::{RowSpan, Scroll, WrapOpts, chars_text, chars_width, wrap_chars};
use slint::Model;

use crate::app::{App, BAR_W, PAD};
use crate::{MainWindow, RowData};

/// 変換中の文字を差し込んだ、キャレットのある論理行。
struct Pre {
    line: usize,
    /// 行の中での差し込み位置 (桁)。
    col: usize,
    /// 変換中の文字の長さ。
    len: usize,
    /// 今の文節 (preedit の中の文字の位置)。環境によっては範囲にならず `s0 == s1`。
    s0: usize,
    s1: usize,
    /// キャレット (preedit の中の文字の位置)。
    pt: usize,
    /// preedit 自身の文字。
    chars: Vec<char>,
    /// 差し込んだ後の行の文字。
    vchars: Vec<char>,
    /// 差し込んだ後の行の、表示行の先頭の位置。
    vstarts: Vec<usize>,
    /// キャレットのある表示行の番号と、その行の左端からの x。
    caret_row: usize,
    caret_x: f32,
}

/// 表示行 `s` の中の範囲 `r` (本文全体での位置) の、行の左端からの (x, 幅)。範囲が無ければ (0, 0)。
/// `nl` なら、改行まで含む範囲に空白 1 つぶんの幅を足す (選択が改行を含むことを示す)。
fn rect(
    s: &RowSpan,
    r: Option<(usize, usize)>,
    nl: bool,
    space: f32,
    x_of: &mut dyn FnMut(usize) -> f32,
) -> (f32, f32) {
    let Some((rs, re)) = r else { return (0.0, 0.0) };
    let (a, b) = (rs.max(s.start), re.min(s.end));
    let covers_nl = nl && s.last && rs <= s.end && re > s.end;
    if a < b || (a == b && covers_nl) {
        let (x0, x1) = (x_of(a), x_of(b));
        (x0, x1 - x0 + if covers_nl { space } else { 0.0 })
    } else {
        (0.0, 0.0)
    }
}

/// 表示する 1 行。
enum Item {
    Normal(RowSpan),
    /// 変換中の文字を差し込んだ行の、表示行の番号。
    Virtual(usize),
}

impl App {
    /// 画面を最新の状態にする。`ensure` ならカーソルが見える位置まで動かす。
    pub fn refresh(&mut self, ensure: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        // 無名タブの自動保存 (変更の時刻を記録し、期限に timer を掛ける)。失敗のエコーを先に出す
        let now = self.now_ms();
        self.autosave_poll_all(now);
        self.arm_autosave_timer(now);
        self.update_status(&ui);
        self.update_tabs(&ui);
        let (vw, vh) = (ui.get_view_w(), ui.get_view_h());
        if vw < 1.0 || vh < 1.0 || self.metrics.lh < 1.0 {
            return;
        }
        self.render(&ui, vw, vh, ensure);
    }

    pub(crate) fn update_status(&mut self, ui: &MainWindow) {
        let t = &self.tabs[self.cur];
        let (l, c) = t.ed.status_pos();
        ui.set_pos_text(format!("行 {l}, 列 {c}").into());
        ui.set_newline_text(newline_label(t.ed.newline).into());
        // 未読み込みのタブは文字コードがまだ分からないので出さない
        let enc = if t.ed.is_loaded() {
            encoding_label(t.ed.encoding)
        } else {
            ""
        };
        ui.set_encoding_text(enc.into());
        // 読み込みに失敗した未読み込みのタブには、「再試行」のボタンを出す
        ui.set_retry_visible(t.ed.load_error().is_some());
        // リモートのタブだけ、場所を出す (ローカルでは隠す)
        let loc = match &t.ed.path {
            Some(p @ memo_core::location::DocPath::Remote(_)) => p.display_full(),
            _ => String::new(),
        };
        ui.set_location_text(loc.into());
        ui.set_echo(self.echo.as_str().into());
        ui.set_window_title(format!("rmemo — {}", t.ed.display_title()).into());
    }

    fn build_pre(
        tab: &crate::app::Tab,
        preedit: &crate::app::Preedit,
        opts: WrapOpts,
        w: &mut dyn FnMut(char) -> f32,
    ) -> Option<Pre> {
        if preedit.text.is_empty() {
            return None;
        }
        let chars: Vec<char> = preedit.text.chars().collect();
        let b2c = |b: usize| {
            let mut b = b.min(preedit.text.len());
            while !preedit.text.is_char_boundary(b) {
                b -= 1;
            }
            preedit.text[..b].chars().count()
        };
        let (s0, s1, pt) = match preedit.sel {
            Some((a, b)) => (b2c(a.min(b)), b2c(a.max(b)), b2c(b)),
            None => (0, 0, chars.len()),
        };
        let ed = &tab.ed;
        let line = ed.line_of(ed.cursor());
        let col = (ed.cursor() - ed.line_start(line)).min(ed.line_end(line) - ed.line_start(line));
        let mut vchars: Vec<char> = ed
            .rope()
            .slice(ed.line_start(line)..ed.line_end(line))
            .chars()
            .collect();
        let tail = vchars.split_off(col);
        vchars.extend_from_slice(&chars);
        vchars.extend(tail);
        let vstarts = wrap_chars(&vchars, opts, w);
        let vp = col + pt;
        let caret_row = vstarts.partition_point(|&s| s <= vp).saturating_sub(1);
        let caret_x = chars_width(&vchars[vstarts[caret_row]..vp], opts, w);
        Some(Pre {
            line,
            col,
            len: chars.len(),
            s0,
            s1,
            pt,
            chars,
            vchars,
            vstarts,
            caret_row,
            caret_x,
        })
    }

    fn render(&mut self, ui: &MainWindow, vw: f32, vh: f32, ensure: bool) {
        let App {
            tabs,
            cur,
            metrics,
            wrap,
            preedit,
            mb_visible,
            model,
            visible,
            gutter_w,
            ..
        } = self;
        let t = &mut tabs[*cur];
        let lh = metrics.lh;
        let sp = metrics.w(' ');
        let zero = metrics.w('0');
        let mut w = |c: char| metrics.w(c);

        let digits = t.ed.line_count().to_string().len().max(2);
        let gutter = digits as f32 * zero + PAD * 2.0;
        *gutter_w = gutter;
        let tw = (vw - BAR_W - gutter - PAD * 2.0).max(20.0);
        let opts = WrapOpts {
            max_w: if *wrap { tw } else { f32::INFINITY },
            tab_px: t.ed.tab_width as f32 * sp,
        };
        t.layout.set_opts(opts);
        let show_hbar = !*wrap && t.max_row_w > tw;
        let nrows = (((vh - if show_hbar { BAR_W } else { 0.0 }) / lh).floor() as usize).max(1);

        // ミニバッファの入力欄にフォーカスがあるときの変換中の文字は、入力欄が描く
        let none = crate::app::Preedit::default();
        let pre = Self::build_pre(t, if *mb_visible { &none } else { preedit }, opts, &mut w);

        // カーソルを見える位置へ
        if ensure {
            t.top = t
                .layout
                .ensure_visible(&t.ed, t.top, t.ed.cursor(), nrows, &mut w);
        }
        t.top = t.layout.clamp_top(&t.ed, t.top, nrows, &mut w);

        // キャレットの x (表示行の左端から)
        let cursor = t.ed.cursor();
        let cspan = t.layout.locate(&t.ed, cursor, &mut w);
        let caret_rel = match &pre {
            Some(p) => p.caret_x,
            None => t.layout.x_of(&t.ed, &cspan, cursor, &mut w),
        };

        // 横スクロール (折り返しなしのときだけ)
        if *wrap {
            t.hscroll = 0.0;
        } else if ensure {
            if caret_rel - t.hscroll > tw - 30.0 {
                t.hscroll = caret_rel - tw + 60.0;
            } else if caret_rel < t.hscroll {
                t.hscroll = (caret_rel - 60.0).max(0.0);
            }
        }
        t.hscroll = t.hscroll.max(0.0);

        // 表示する行
        let spans = t.layout.visible(&t.ed, t.top, nrows, &mut w);
        let mut items: Vec<Item> = Vec::with_capacity(nrows);
        let mut i = 0;
        while i < spans.len() && items.len() < nrows {
            let s = spans[i];
            if let Some(p) = &pre
                && s.line == p.line
            {
                items.extend((s.index..p.vstarts.len()).map(Item::Virtual));
                while i < spans.len() && spans[i].line == p.line {
                    i += 1;
                }
                continue;
            }
            items.push(Item::Normal(s));
            i += 1;
        }
        items.truncate(nrows);

        let sel = t.ed.selection();
        let hit = t.hit;
        let cursor_line = cspan.line;
        let clip = if *wrap {
            None
        } else {
            Some((t.hscroll, t.hscroll + tw))
        };
        let mut rows: Vec<RowData> = Vec::with_capacity(items.len());
        let mut caret_idx: Option<usize> = None;
        let mut visible_spans = Vec::with_capacity(items.len());
        for (idx, it) in items.iter().enumerate() {
            match it {
                Item::Normal(s) => {
                    visible_spans.push(*s);
                    let rt = t.layout.row_text(&t.ed, s, clip, &mut w);
                    let mut x_of = |p: usize| t.layout.x_of(&t.ed, s, p, &mut w);
                    let (sel_x, sel_w) = rect(s, sel, true, sp, &mut x_of);
                    let (hit_x, hit_w) = rect(s, hit, false, sp, &mut x_of);
                    if !*wrap {
                        let end_x = x_of(s.end);
                        if end_x > t.max_row_w {
                            t.max_row_w = end_x;
                        }
                    }
                    if s.line == cspan.line && s.index == cspan.index && pre.is_none() {
                        caret_idx = Some(idx);
                    }
                    rows.push(RowData {
                        text: rt.text.into(),
                        lineno: if s.first {
                            (s.line + 1).to_string().into()
                        } else {
                            "".into()
                        },
                        current: s.line == cursor_line,
                        text_x: rt.x_off,
                        sel_x,
                        sel_w,
                        hit_x,
                        hit_w,
                        pre_x: 0.0,
                        pre_w: 0.0,
                        cl_x: 0.0,
                        cl_w: 0.0,
                    });
                }
                Item::Virtual(k) => {
                    let p = pre.as_ref().expect("preedit");
                    let a = p.vstarts[*k];
                    let b = p.vstarts.get(k + 1).copied().unwrap_or(p.vchars.len());
                    let text = chars_text(&p.vchars[a..b], opts, &mut w);
                    // 変換中の文字全体と今の文節の、この行の中での範囲
                    let range = |from: usize, to: usize, w: &mut dyn FnMut(char) -> f32| {
                        let (s2, e2) = (from.max(a), to.min(b));
                        if s2 < e2 {
                            (
                                chars_width(&p.vchars[a..s2], opts, w),
                                chars_width(&p.vchars[s2..e2], opts, w),
                            )
                        } else {
                            (0.0, 0.0)
                        }
                    };
                    let (pre_x, pre_w) = range(p.col, p.col + p.len, &mut w);
                    let (cl_x, cl_w) = range(p.col + p.s0, p.col + p.s1, &mut w);
                    if *k == p.caret_row {
                        caret_idx = Some(idx);
                    }
                    if !*wrap {
                        let end_x = chars_width(&p.vchars[a..b], opts, &mut w);
                        if end_x > t.max_row_w {
                            t.max_row_w = end_x;
                        }
                    }
                    rows.push(RowData {
                        text: text.into(),
                        lineno: if *k == 0 {
                            (p.line + 1).to_string().into()
                        } else {
                            "".into()
                        },
                        current: true,
                        text_x: 0.0,
                        sel_x: 0.0,
                        sel_w: 0.0,
                        hit_x: 0.0,
                        hit_w: 0.0,
                        pre_x,
                        pre_w,
                        cl_x,
                        cl_w,
                    });
                }
            }
        }
        *visible = if pre.is_some() {
            Vec::new()
        } else {
            visible_spans
        };

        // モデルを更新する
        let old = model.row_count();
        let n = rows.len();
        for (i, rd) in rows.into_iter().enumerate() {
            if i < old {
                model.set_row_data(i, rd);
            } else {
                model.push(rd);
            }
        }
        while model.row_count() > n {
            model.remove(model.row_count() - 1);
        }

        // キャレットと IME の入力口
        let x0 = gutter + PAD - t.hscroll;
        match caret_idx {
            Some(idx) => {
                ui.set_caret_visible(true);
                ui.set_caret_x(x0 + caret_rel);
                ui.set_caret_y(idx as f32 * lh);
                ui.set_ti_y(idx as f32 * lh);
            }
            None => {
                // カーソルが画面の外 (ホイールで動かした後など)。キャレットは描かない。
                // 見えない入力口は画面の中に置く (外に出すと Slint がキーを届けなくなる)。
                ui.set_caret_visible(false);
                ui.set_caret_x(0.0);
                ui.set_caret_y(0.0);
                ui.set_ti_y(0.0);
            }
        }
        // 見えない TextInput は変換中の文字を先頭から並べるので、キャレットまでの幅だけ左にずらす
        let ti_dx = pre
            .as_ref()
            .map_or(0.0, |p| chars_width(&p.chars[..p.pt], opts, &mut w));
        // 画面の外に出すと、Slint がキーを届けなくなる
        ui.set_ti_x((x0 + caret_rel - ti_dx).clamp(0.0, (vw - 40.0).max(0.0)));
        ui.set_gutter_w(gutter);
        ui.set_pad(PAD);
        ui.set_bar_w(BAR_W);
        ui.set_hscroll(t.hscroll);

        // スクロールバー
        let max_top = t.layout.clamp_top(
            &t.ed,
            Scroll {
                line: usize::MAX,
                row: usize::MAX,
            },
            nrows,
            &mut w,
        );
        if max_top == Scroll::default() {
            ui.set_vsize(1.0);
            ui.set_vpos(0.0);
        } else {
            let ml = max_top.line.max(1) as f32;
            ui.set_vsize((nrows as f32 / (nrows as f32 + max_top.line as f32)).clamp(0.02, 1.0));
            ui.set_vpos((t.top.line as f32 / ml).clamp(0.0, 1.0));
        }
        let content = t.max_row_w.max(caret_rel) + PAD;
        if *wrap || content <= tw {
            ui.set_hsize(1.0);
            ui.set_hpos(0.0);
        } else {
            ui.set_hsize((tw / content).clamp(0.02, 1.0));
            ui.set_hpos((t.hscroll / (content - tw).max(1.0)).clamp(0.0, 1.0));
        }
    }
}
