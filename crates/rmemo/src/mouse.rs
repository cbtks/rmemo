//! マウス: クリックでキャレットを置く、ドラッグで選択、ダブルクリックで単語、トリプルクリックで行、
//! Shift+クリックで選択を広げる、選択を終えたらクリップボードにコピー、右クリックで貼り付け、ホイール。
//!
//! キーボードで作った選択はコピーしない (左ボタンを離したときだけ)。

use std::time::{Duration, Instant};

use memo_core::editor::MSG_CLIPBOARD_EMPTY;
use memo_core::layout::Scroll;
use memo_core::selection;

use crate::app::{App, BAR_W, Drag, PAD};

/// クリックを連続とみなす間隔と距離。
const MULTI_CLICK: Duration = Duration::from_millis(400);
const MULTI_CLICK_DIST: f32 = 5.0;

impl App {
    /// 画面の座標 (編集領域の左上から) に一番近い文字の位置。
    fn pos_from_xy(&mut self, x: f32, y: f32) -> Option<usize> {
        self.pos_from_xy_by(x, y, true)
    }

    /// 画面の座標の下にある文字の位置 (単語 / 行の選択用。文字の右半分でもその文字)。
    fn char_from_xy(&mut self, x: f32, y: f32) -> Option<usize> {
        self.pos_from_xy_by(x, y, false)
    }

    fn pos_from_xy_by(&mut self, x: f32, y: f32, nearest: bool) -> Option<usize> {
        let lh = self.metrics.lh;
        let gutter = self.gutter_w;
        let App {
            tabs,
            cur,
            metrics,
            visible,
            ..
        } = self;
        if visible.is_empty() {
            return None;
        }
        let ri = ((y / lh).floor().max(0.0) as usize).min(visible.len() - 1);
        let span = visible[ri];
        let t = &mut tabs[*cur];
        let px = x - gutter - PAD + t.hscroll;
        let mut w = |c: char| metrics.w(c);
        Some(if nearest {
            t.layout.pos_at_x(&t.ed, &span, px, &mut w)
        } else {
            t.layout.char_at_x(&t.ed, &span, px, &mut w)
        })
    }

    pub(crate) fn on_left_pressed(&mut self, x: f32, y: f32, shift: bool) {
        if self.preedit_active() {
            return;
        }
        self.tabs[self.cur].ed.primary_press();
        self.echo.clear();
        self.keymap.reset();
        self.search_focus_lost();
        let Some(pos) = self.pos_from_xy(x, y) else {
            return;
        };
        let cpos = self.char_from_xy(x, y).unwrap_or(pos);
        let now = Instant::now();
        let count = match self.last_click {
            Some((t, lx, ly, n))
                if now.duration_since(t) < MULTI_CLICK
                    && (lx - x).abs() < MULTI_CLICK_DIST
                    && (ly - y).abs() < MULTI_CLICK_DIST =>
            {
                n % 3 + 1
            }
            _ => 1,
        };
        self.last_click = Some((now, x, y, count));
        let t = &mut self.tabs[self.cur];
        t.goal_x = None;
        t.ed.reset_kill_append();
        match count {
            1 if shift => {
                let anchor = t.ed.anchor();
                t.ed.move_to(pos, true);
                self.drag = Some(Drag::Char { anchor });
            }
            1 => {
                t.ed.set_cursor(pos);
                self.drag = Some(Drag::Char { anchor: pos });
            }
            2 => {
                let (lo, hi) = selection::word_range(&t.ed, cpos);
                t.ed.select_range(lo, hi);
                self.drag = Some(Drag::Word { lo, hi });
            }
            _ => {
                let (lo, hi) = selection::line_range(&t.ed, cpos);
                t.ed.select_range(lo, hi);
                self.drag = Some(Drag::Line { lo, hi });
            }
        }
        self.refresh(false);
    }

    pub(crate) fn on_dragged(&mut self, x: f32, y: f32) {
        let Some(drag) = self.drag else { return };
        if self.preedit_active() {
            return;
        }
        // 画面の外へドラッグしたら、1 行ずつスクロールする
        let lh = self.metrics.lh;
        let rows_h = self.visible.len() as f32 * lh;
        let dir: i64 = if y < 0.0 {
            -1
        } else if y >= rows_h && !self.visible.is_empty() {
            1
        } else {
            0
        };
        if dir != 0 {
            let nrows = self.visible_rows();
            let App {
                tabs, cur, metrics, ..
            } = self;
            let t = &mut tabs[*cur];
            let mut w = |c: char| metrics.w(c);
            t.top = t.layout.step(&t.ed, t.top, dir, &mut w);
            t.top = t.layout.clamp_top(&t.ed, t.top, nrows, &mut w);
            self.refresh(false);
        }
        let (y, nearest) = (
            y.max(0.0).min(rows_h - 1.0),
            matches!(drag, Drag::Char { .. }),
        );
        let Some(pos) = (if nearest {
            self.pos_from_xy(x, y)
        } else {
            self.char_from_xy(x, y)
        }) else {
            return;
        };
        let ed = &mut self.tabs[self.cur].ed;
        match drag {
            Drag::Char { anchor } => ed.select_range(anchor, pos),
            Drag::Word { lo, hi } => {
                let (wl, wh) = selection::word_range(ed, pos);
                if pos < lo {
                    ed.select_range(hi, wl);
                } else {
                    ed.select_range(lo, wh.max(hi));
                }
            }
            Drag::Line { lo, hi } => {
                let (ll, lh_) = selection::line_range(ed, pos);
                if pos < lo {
                    ed.select_range(hi, ll);
                } else {
                    ed.select_range(lo, lh_.max(hi));
                }
            }
        }
        self.refresh(false);
    }

    /// 左ボタンを離した。選択があればクリップボードにコピーする。
    pub(crate) fn on_left_released(&mut self) {
        if self.drag.take().is_none() {
            return;
        }
        if let Some(text) = self.ed().selection_release_text()
            && let Err(e) = self.clipboard.set_text(&text)
        {
            self.set_echo(format!("クリップボードに書けません: {e}"));
            self.refresh(false);
        }
    }

    /// 右クリック: クリップボードの文字列をカーソル位置に貼り付ける (選択があれば置き換える)。
    pub(crate) fn on_right_pressed(&mut self) {
        if self.preedit_active() {
            return;
        }
        self.echo.clear();
        self.search_focus_lost();
        match self.clipboard.get_text() {
            Ok(Some(text)) => {
                let o = self.tabs[self.cur].ed.paste_at_click(&text);
                self.tab_mut().goal_x = None;
                self.apply_outcome(o);
            }
            Ok(None) => self.set_echo(MSG_CLIPBOARD_EMPTY),
            Err(e) => self.set_echo(format!("クリップボードを読めません: {e}")),
        }
        self.refresh(true);
    }

    pub(crate) fn on_wheel(&mut self, dx: f32, dy: f32) {
        if self.modal_open() {
            return;
        }
        let lh = self.metrics.lh;
        let nrows = self.visible_rows();
        if dy != 0.0 {
            let n = (dy / lh).round() as i64;
            let n = if n == 0 { dy.signum() as i64 } else { n };
            let App {
                tabs, cur, metrics, ..
            } = self;
            let t = &mut tabs[*cur];
            let mut w = |c: char| metrics.w(c);
            t.top = t.layout.step(&t.ed, t.top, -n, &mut w);
            t.top = t.layout.clamp_top(&t.ed, t.top, nrows, &mut w);
        }
        if dx != 0.0 && !self.wrap {
            let t = self.tab_mut();
            t.hscroll = (t.hscroll - dx).max(0.0);
        }
        self.refresh(false);
    }

    pub(crate) fn on_vscroll_to(&mut self, p: f32) {
        let nrows = self.visible_rows();
        let App {
            tabs, cur, metrics, ..
        } = self;
        let t = &mut tabs[*cur];
        let mut w = |c: char| metrics.w(c);
        let max_top = t.layout.clamp_top(
            &t.ed,
            Scroll {
                line: usize::MAX,
                row: usize::MAX,
            },
            nrows,
            &mut w,
        );
        t.top = Scroll {
            line: (p.clamp(0.0, 1.0) * max_top.line as f32).round() as usize,
            row: 0,
        };
        t.top = t.layout.clamp_top(&t.ed, t.top, nrows, &mut w);
        self.refresh(false);
    }

    pub(crate) fn on_vpage(&mut self, dir: i32) {
        let nrows = self.visible_rows();
        let n = nrows.saturating_sub(1).max(1) as i64 * dir as i64;
        let App {
            tabs, cur, metrics, ..
        } = self;
        let t = &mut tabs[*cur];
        let mut w = |c: char| metrics.w(c);
        t.top = t.layout.step(&t.ed, t.top, n, &mut w);
        t.top = t.layout.clamp_top(&t.ed, t.top, nrows, &mut w);
        self.refresh(false);
    }

    /// 表示できる文字の領域の幅。
    fn text_width(&self) -> f32 {
        self.ui.upgrade().map_or(100.0, |ui| {
            ui.get_view_w() - BAR_W - self.gutter_w - PAD * 2.0
        })
    }

    pub(crate) fn on_hscroll_to(&mut self, p: f32) {
        let tw = self.text_width();
        let t = self.tab_mut();
        let content = (t.max_row_w + PAD - tw).max(0.0);
        t.hscroll = p.clamp(0.0, 1.0) * content;
        self.refresh(false);
    }

    pub(crate) fn on_hpage(&mut self, dir: i32) {
        let tw = self.text_width();
        let t = self.tab_mut();
        t.hscroll = (t.hscroll + dir as f32 * tw * 0.9).max(0.0);
        self.refresh(false);
    }
}
