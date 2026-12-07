//! タブの帯。見出しの幅から、見せるタブを `memo_core::tabstrip` で決めて、Slint のモデルに入れる。

use memo_core::editor::ellipsize_label;
use memo_core::tabstrip;
use slint::Model;

use crate::app::App;
use crate::{MainWindow, TabItem};

/// 見出しの左右の余白と × の幅を足した、文字以外の幅 (Slint 側の配置と合わせる)。
const TAB_EXTRA: f32 = 10.0 + 26.0 + 4.0;
/// 見出しの最小の幅。
const TAB_MIN: f32 = 60.0;
/// [+] と ◀ ▶ ▼ のボタンの幅 (見かけは 18x18px、押せる幅は 22px)。
const BUTTON_W: f32 = 22.0;

impl App {
    /// UI のフォントで見出しの幅を測る (キャッシュする)。
    fn label_width(&mut self, ui: &MainWindow, label: &str) -> f32 {
        if let Some(w) = self.tab_widths.get(label) {
            return *w;
        }
        ui.set_tab_measure_text(label.into());
        let w = (ui.get_tab_m_w() + TAB_EXTRA).max(TAB_MIN).ceil();
        if self.tab_widths.len() > 1000 {
            self.tab_widths.clear();
        }
        self.tab_widths.insert(label.to_string(), w);
        w
    }

    /// 帯に見せるタブを決めて、モデルに入れる。
    pub(crate) fn update_tabs(&mut self, ui: &MainWindow) {
        let labels: Vec<String> = self
            .tabs
            .iter()
            .map(|t| ellipsize_label(&t.ed.display_title()))
            .collect();
        let widths: Vec<f32> = labels.iter().map(|l| self.label_width(ui, l)).collect();
        let bar_w = ui.get_tab_bar_w();
        let fits = tabstrip::fits_all(&widths, bar_w - BUTTON_W);
        let avail = if fits {
            bar_w - BUTTON_W
        } else {
            bar_w - BUTTON_W * 4.0
        };
        let (first, shown) = if fits {
            (0, (0..widths.len()).collect())
        } else {
            tabstrip::layout(
                &widths,
                avail,
                self.strip_first,
                Some(self.cur),
                self.strip_follow,
            )
        };
        self.strip_first = first;
        let (can_left, can_right) = if fits {
            (false, false)
        } else {
            // ◀ ▶ は前後のタブへ切り替えるので、端のタブでは押せない
            (self.cur > 0, self.cur + 1 < self.tabs.len())
        };
        ui.set_tabs_overflow(!fits);
        ui.set_tabs_can_left(can_left);
        ui.set_tabs_can_right(can_right);

        let tips: Vec<String> = self.tabs.iter().map(|t| tab_tip(&t.ed)).collect();
        let items: Vec<(String, f32, bool, usize)> = shown
            .iter()
            .map(|&i| (labels[i].clone(), widths[i], i == self.cur, i))
            .collect();
        let key: Vec<(String, u32, bool, usize, String)> = items
            .iter()
            .map(|(l, w, s, i)| (l.clone(), w.to_bits(), *s, *i, tips[*i].clone()))
            .collect();
        if key != self.last_tabs {
            self.last_tabs = key;
            let to_item = |(label, width, selected, index): &(String, f32, bool, usize)| TabItem {
                label: label.as_str().into(),
                width: *width,
                selected: *selected,
                index: *index as i32,
                tip: tips[*index].as_str().into(),
            };
            replace_model(&self.tab_model, items.iter().map(to_item).collect());
            let all: Vec<TabItem> = labels
                .iter()
                .enumerate()
                .map(|(i, l)| TabItem {
                    label: l.as_str().into(),
                    width: widths[i],
                    selected: i == self.cur,
                    index: i as i32,
                    tip: "".into(),
                })
                .collect();
            replace_model(&self.all_tab_model, all);
        }
    }

    /// ホイールで、見せるタブの範囲を送る (選んでいるタブは変えない)。
    pub(crate) fn scroll_tabs(&mut self, delta: isize) {
        let Some(ui) = self.ui.upgrade() else { return };
        let labels: Vec<String> = self
            .tabs
            .iter()
            .map(|t| ellipsize_label(&t.ed.display_title()))
            .collect();
        let widths: Vec<f32> = labels.iter().map(|l| self.label_width(&ui, l)).collect();
        let avail = ui.get_tab_bar_w() - BUTTON_W * 4.0;
        self.strip_first =
            tabstrip::scroll(&widths, avail, self.strip_first, delta, Some(self.cur));
        self.strip_follow = false;
        self.last_tabs.clear();
        self.update_tabs(&ui);
    }

    /// ◀ ▶: 前 / 次のタブへ切り替える (端では止まる。回らない)。切り替えた後は、選んだタブが
    /// 見える範囲に入るように追従する (`strip_follow`)。
    pub(crate) fn step_tab(&mut self, delta: isize) {
        let n = self.cur as isize + delta;
        if n < 0 || n >= self.tabs.len() as isize {
            return;
        }
        self.select_tab(n as usize);
    }
}

/// タブのツールチップ (場所。ローカルはパス、リモートは `display_full`。無名は出さない)。
pub(crate) fn tab_tip(ed: &memo_core::editor::Editor) -> String {
    ed.path
        .as_ref()
        .map(memo_core::location::DocPath::display_full)
        .unwrap_or_default()
}

fn replace_model(model: &slint::VecModel<TabItem>, items: Vec<TabItem>) {
    let old = model.row_count();
    let n = items.len();
    for (i, it) in items.into_iter().enumerate() {
        if i < old {
            model.set_row_data(i, it);
        } else {
            model.push(it);
        }
    }
    while model.row_count() > n {
        model.remove(model.row_count() - 1);
    }
}
