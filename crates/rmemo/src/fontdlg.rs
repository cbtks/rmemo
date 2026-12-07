//! フォントを選ぶダイアログ (メニュー 表示 → フォント)。ファミリーだけを選ぶ (大きさは拡大と縮小)。
//!
//! 一覧は導入済みのファミリー。並びは windows 版の `tkui/fontdialog.py` の `family_order` と同じ:
//! 既定の日本語フォント → 等幅 → その他 (同じ組の中は名前順、大文字小文字は区別しない、重複と
//! 縦書き用の `@` 始まりは除く)。絞り込みの入力欄と、選んだファミリーの見本がある。
//! OK で全タブに適用して session を保存し、キャンセルでは何も変えない。保存してある名前は、
//! 導入済みでなくても書き換えない (`resolve_font` の代替は `App::effective_font` が行う)。
//!
//! 一覧の取り方は `Services::fonts` で差し替えられる (本物は fontique。Slint が使うのと同じ
//! 一覧になる)。

use std::rc::Rc;

use memo_core::osdep;
use memo_core::storage::resolve_font;
use slint::{ModelRc, SharedString, VecModel};

use crate::app::App;

/// 導入済みのファミリー 1 つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontEntry {
    pub name: String,
    /// 等幅か。
    pub mono: bool,
}

impl FontEntry {
    #[cfg(test)]
    pub fn new(name: &str, mono: bool) -> Self {
        FontEntry {
            name: name.to_string(),
            mono,
        }
    }
}

/// 導入済みのファミリーを fontique で取る (本物)。
pub fn system_fonts() -> Vec<FontEntry> {
    use fontique::{Collection, CollectionOptions, GenericFamily};
    let mut c = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    let mono_ids: Vec<_> = c.generic_families(GenericFamily::Monospace).collect();
    let mut mono_names: Vec<String> = Vec::new();
    for id in mono_ids {
        if let Some(n) = c.family_name(id) {
            mono_names.push(n.to_string());
        }
    }
    let names: Vec<String> = c.family_names().map(str::to_string).collect();
    names
        .into_iter()
        .map(|n| {
            let mono = mono_names.iter().any(|m| m.eq_ignore_ascii_case(&n));
            FontEntry { name: n, mono }
        })
        .collect()
}

/// 一覧の並び。`preferred` は先頭に出すファミリー (既定の日本語フォント)。
pub fn order_families(entries: &[FontEntry], preferred: &[&str]) -> Vec<String> {
    let pref: Vec<String> = preferred.iter().map(|p| p.to_lowercase()).collect();
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<(u8, String, String)> = Vec::new();
    for e in entries {
        let key = e.name.to_lowercase();
        if e.name.is_empty() || e.name.starts_with('@') || !seen.insert(key.clone()) {
            continue;
        }
        let group = if pref.contains(&key) {
            0
        } else if e.mono {
            1
        } else {
            2
        };
        out.push((group, key, e.name.clone()));
    }
    out.sort();
    out.into_iter().map(|(_, _, n)| n).collect()
}

/// 開いているダイアログの状態。
pub struct FontDlg {
    all: Vec<String>,
    shown: Vec<String>,
    selected: Option<String>,
    model: Rc<VecModel<SharedString>>,
}

impl App {
    /// ダイアログを出す。今のフォントが導入済みなら選んでおく。
    pub(crate) fn open_font_dialog(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let entries = (self.fonts)();
        let all = order_families(&entries, &[osdep::default_font(self.os)]);
        // 今のフォントが導入済みなら (大文字小文字を区別せず) 導入済みの表記で選ぶ
        let cur = resolve_font(&self.font, all.iter());
        let selected = (!cur.is_empty()).then_some(cur);
        let model = Rc::new(VecModel::<SharedString>::default());
        ui.set_font_items(ModelRc::from(model.clone()));
        ui.set_font_filter("".into());
        self.font_dlg = Some(FontDlg {
            shown: all.clone(),
            all,
            selected,
            model,
        });
        self.font_dlg_sync(&ui);
        ui.set_font_dlg_visible(true);
        ui.invoke_font_focus();
        ui.invoke_font_reveal();
    }

    /// 一覧、選択、見本を画面に入れる。
    fn font_dlg_sync(&mut self, ui: &crate::MainWindow) {
        let Some(d) = &self.font_dlg else { return };
        let items: Vec<SharedString> = d.shown.iter().map(|s| s.as_str().into()).collect();
        d.model.set_vec(items);
        let idx = d
            .selected
            .as_ref()
            .and_then(|s| d.shown.iter().position(|n| n == s));
        ui.set_font_sel(idx.map_or(-1, |i| i as i32));
        ui.set_font_sample(d.selected.as_deref().unwrap_or_default().into());
    }

    pub(crate) fn font_pick(&mut self, i: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(d) = &mut self.font_dlg
            && let Some(n) = d.shown.get(i.max(0) as usize)
        {
            d.selected = Some(n.clone());
        }
        self.font_dlg_sync(&ui);
    }

    /// 絞り込みの入力が変わった。選んでいたものが残らなければ、先頭を選ぶ。
    pub(crate) fn font_filter_edited(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let q = ui.get_font_filter().to_lowercase();
        if let Some(d) = &mut self.font_dlg {
            d.shown = d
                .all
                .iter()
                .filter(|n| n.to_lowercase().contains(&q))
                .cloned()
                .collect();
            let keep = d.selected.as_ref().is_some_and(|s| d.shown.contains(s));
            if !keep {
                d.selected = d.shown.first().cloned();
            }
        }
        self.font_dlg_sync(&ui);
        ui.invoke_font_reveal();
    }

    /// 上下キー。選んでいなければ、下は先頭、上は末尾から。
    pub(crate) fn font_move(&mut self, delta: i32) {
        let Some(ui) = self.ui.upgrade() else { return };
        if let Some(d) = &mut self.font_dlg
            && !d.shown.is_empty()
        {
            let cur = d
                .selected
                .as_ref()
                .and_then(|s| d.shown.iter().position(|n| n == s));
            let n = d.shown.len() as i32;
            let next = match cur {
                Some(i) => (i as i32 + delta).clamp(0, n - 1),
                None if delta > 0 => 0,
                None => n - 1,
            };
            d.selected = Some(d.shown[next as usize].clone());
        }
        self.font_dlg_sync(&ui);
        ui.invoke_font_reveal();
    }

    fn close_font_dialog(&mut self) -> Option<FontDlg> {
        if let Some(ui) = self.ui.upgrade() {
            ui.set_font_dlg_visible(false);
            ui.invoke_focus_editor();
        }
        self.font_dlg.take()
    }

    /// OK。選んでいれば全タブに適用して保存する。選んでいなければ何も変えない。
    pub(crate) fn font_ok(&mut self) {
        if let Some(d) = self.close_font_dialog()
            && let Some(name) = d.selected
        {
            self.set_font(&name);
        }
    }

    pub(crate) fn font_cancel(&mut self) {
        self.close_font_dialog();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(n: &str, m: bool) -> FontEntry {
        FontEntry::new(n, m)
    }

    /// 本物の一覧 (fontique) を取れる。環境によって数は違うので、落ちないことだけ確かめる。
    #[test]
    fn system_fonts_can_be_listed() {
        let v = system_fonts();
        eprintln!(
            "{} families, {} mono",
            v.len(),
            v.iter().filter(|e| e.mono).count()
        );
        let o = order_families(&v, &["Noto Sans Mono CJK JP"]);
        assert!(o.len() <= v.len());
    }

    #[test]
    fn order_default_then_mono_then_others() {
        let v = vec![
            e("Zeta Sans", false),
            e("Noto Sans Mono CJK JP", true),
            e("alpha serif", false),
            e("DejaVu Sans Mono", true),
            e("@Vertical", false),
            e("zeta sans", false),
            e("", false),
            e("Courier", true),
        ];
        assert_eq!(
            order_families(&v, &["noto sans mono cjk jp"]),
            vec![
                "Noto Sans Mono CJK JP",
                "Courier",
                "DejaVu Sans Mono",
                "alpha serif",
                "Zeta Sans",
            ]
        );
    }
}
