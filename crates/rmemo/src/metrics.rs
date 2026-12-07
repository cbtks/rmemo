//! 文字の幅の測定。
//!
//! Slint の公開 API には、文字の幅を測るものが無い。隠した `Text` の `preferred-width` で測る。
//! 1 文字だけだと幅が整数に丸められるので、`"|" + c を 40 個 + "|"` を測って `"||"` の幅を引き、
//! 40 で割る。測った値は文字ごとにキャッシュする。フォントやズームが変わったら [`Metrics::reset`]
//! でキャッシュを捨てる。全角の幅は半角の 2 倍にはならないので、固定のセル幅は使わない。

use std::collections::HashMap;

use slint::{ComponentHandle, Weak};

use crate::MainWindow;

const REPS: usize = 40;

pub struct Metrics {
    ui: Weak<MainWindow>,
    cache: HashMap<char, f32>,
    bar2: f32,
    /// 行の高さ (px)。
    pub lh: f32,
}

impl Metrics {
    pub fn new(ui: &MainWindow) -> Self {
        let mut m = Metrics {
            ui: ui.as_weak(),
            cache: HashMap::new(),
            bar2: 0.0,
            lh: 20.0,
        };
        m.reset();
        m
    }

    /// キャッシュを捨てて、行の高さを測り直す (フォントを設定した後に呼ぶ)。
    pub fn reset(&mut self) {
        self.cache.clear();
        let Some(ui) = self.ui.upgrade() else { return };
        ui.set_measure_text("||".into());
        self.bar2 = ui.get_m_w();
        // 行の高さは "Ag" と "あ" の高い方
        ui.set_measure_text("Agあ".into());
        self.lh = ui.get_m_h().ceil().max(1.0);
    }

    /// 文字の送り幅 (px)。
    pub fn w(&mut self, c: char) -> f32 {
        if let Some(w) = self.cache.get(&c) {
            return *w;
        }
        let Some(ui) = self.ui.upgrade() else {
            return 8.0;
        };
        let mut s = String::with_capacity(REPS + 2);
        s.push('|');
        s.extend(std::iter::repeat_n(c, REPS));
        s.push('|');
        ui.set_measure_text(s.into());
        let w = ((ui.get_m_w() - self.bar2) / REPS as f32).max(0.0);
        self.cache.insert(c, w);
        w
    }
}
