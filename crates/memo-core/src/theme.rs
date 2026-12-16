//! 外観 (システムに合わせる / ライト / ダーク) の正規化と、配色の表。
//!
//! 元の `memo/theme.py` と `memo/tkui/theme.py` の `LIGHT` / `DARK` を移した。
//! GtkSourceView のスキーム選び (`pick_scheme`、`SCHEMES_*`) は Slint では要らないので移していない。
//! `color_scheme_name` (Adw.ColorScheme の名前) も同様に移していない。

/// 外観の選択。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Appearance {
    /// システムに合わせる。
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    /// 設定ファイルに保存する名前。
    pub fn as_str(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    /// 暗くするかを決める。`system_dark` は、システムが暗いか (判定できなければ `None`)。
    /// `System` で判定できないときは明るい。
    pub fn resolve_dark(self, system_dark: Option<bool>) -> bool {
        match self {
            Appearance::Dark => true,
            Appearance::Light => false,
            Appearance::System => system_dark.unwrap_or(false),
        }
    }
}

/// 外観の名前を検証する。大文字小文字は区別する。不正な値は `System`。
pub fn normalize_appearance(value: &str) -> Appearance {
    Appearance::ALL
        .into_iter()
        .find(|a| a.as_str() == value)
        .unwrap_or(Appearance::System)
}

/// 色 (0xRRGGBB)。
pub type Rgb = u32;

/// 配色の表。キーは元の `LIGHT` / `DARK` に対応する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// 編集領域の背景 (`bg`)。
    pub bg: Rgb,
    /// 編集領域の文字 (`fg`)。
    pub fg: Rgb,
    /// 選択範囲の背景 (`sel_bg`)。
    pub sel_bg: Rgb,
    /// キャレット (`cursor`)。
    pub cursor: Rgb,
    /// 行番号の領域の背景 (`ln_bg`)。
    pub ln_bg: Rgb,
    /// 行番号の文字 (`ln_fg`)。
    pub ln_fg: Rgb,
    /// カーソルのある行 (行番号の領域) の背景 (`ln_cur_bg`)。
    pub ln_cur_bg: Rgb,
    /// カーソルのある行の行番号の文字 (`ln_cur_fg`)。
    pub ln_cur_fg: Rgb,
    /// ステータス行 (エコーエリア) の背景 (`bar_bg`)。
    pub bar_bg: Rgb,
    /// ステータス行の文字 (`bar_fg`)。
    pub bar_fg: Rgb,
    pub tab_bg: Rgb,
    pub tab_sel_bg: Rgb,
    pub tab_fg: Rgb,
    pub trough: Rgb,
    pub scroll: Rgb,
    pub scroll_active: Rgb,
    pub border: Rgb,
    pub entry_bg: Rgb,
    pub close_fg: Rgb,
    pub close_hot_fg: Rgb,
    pub close_hot_bg: Rgb,
    /// 検索の一致の背景。元の表には無い。Slint 版で追加した (選択色と区別できる色)。
    pub search_hit_bg: Rgb,
    /// 変換中の文字 (preedit) の背景。元の表には無い。Slint 版で追加した。
    pub preedit_bg: Rgb,
    /// 変換中の今の文節の背景。元の表には無い。ライトは選択色と同じ。ダークは選択色だと
    /// 変換中の下地と見分けにくいので、明るい青にする。
    pub clause_bg: Rgb,
    /// ファイルのダイアログの一覧のフォルダーのアイコン。元の表には無い。Slint 版で追加した。
    pub icon_dir: Rgb,
    /// ファイルのダイアログの一覧のファイルのアイコン。元の表には無い。Slint 版で追加した。
    pub icon_file: Rgb,
}

/// ライトの配色。
pub const LIGHT: Palette = Palette {
    bg: 0xffffff,
    fg: 0x1e1e1e,
    sel_bg: 0xb5d5ff,
    cursor: 0x000000,
    ln_bg: 0xf0f0f0,
    ln_fg: 0x888888,
    ln_cur_bg: 0xe0e0e0,
    ln_cur_fg: 0x000000,
    bar_bg: 0xf0f0f0,
    bar_fg: 0x1e1e1e,
    tab_bg: 0xe4e4e4,
    tab_sel_bg: 0xffffff,
    tab_fg: 0x1e1e1e,
    trough: 0xf0f0f0,
    scroll: 0xc2c2c2,
    scroll_active: 0xa0a0a0,
    border: 0xc8c8c8,
    entry_bg: 0xffffff,
    close_fg: 0x8a8a8a,
    close_hot_fg: 0x1e1e1e,
    close_hot_bg: 0xd0d0d0,
    search_hit_bg: 0xffe58f,
    preedit_bg: 0xfff3b0,
    clause_bg: 0xb5d5ff,
    icon_dir: 0xc98a00,
    icon_file: 0x6a6a6a,
};

/// ダークの配色。
pub const DARK: Palette = Palette {
    bg: 0x1e1e1e,
    fg: 0xdddddd,
    sel_bg: 0x264f78,
    cursor: 0xffffff,
    ln_bg: 0x252526,
    ln_fg: 0x858585,
    ln_cur_bg: 0x37373d,
    ln_cur_fg: 0xe6e6e6,
    bar_bg: 0x2b2b2b,
    bar_fg: 0xd4d4d4,
    tab_bg: 0x2b2b2b,
    tab_sel_bg: 0x1e1e1e,
    tab_fg: 0xcccccc,
    trough: 0x252526,
    scroll: 0x4d4d4d,
    scroll_active: 0x6b6b6b,
    border: 0x3c3c3c,
    entry_bg: 0x3c3c3c,
    close_fg: 0x808080,
    close_hot_fg: 0xffffff,
    close_hot_bg: 0x4a4a4a,
    search_hit_bg: 0x613214,
    preedit_bg: 0x3c3c2c,
    clause_bg: 0x3f78b8,
    icon_dir: 0xe0b050,
    icon_file: 0xb0b0b0,
};

/// 暗いか明るいかに応じた配色。
pub fn palette(dark: bool) -> &'static Palette {
    if dark { &DARK } else { &LIGHT }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_known() {
        for v in ["system", "light", "dark"] {
            assert_eq!(normalize_appearance(v).as_str(), v);
        }
    }

    #[test]
    fn normalize_unknown() {
        for v in ["Dark", "LIGHT", "", "auto", "dark ", "0", "None"] {
            assert_eq!(normalize_appearance(v), Appearance::System, "{v:?}");
        }
    }

    #[test]
    fn resolve_dark_cases() {
        assert!(Appearance::Dark.resolve_dark(Some(false)));
        assert!(!Appearance::Light.resolve_dark(Some(true)));
        assert!(Appearance::System.resolve_dark(Some(true)));
        assert!(!Appearance::System.resolve_dark(Some(false)));
        assert!(!Appearance::System.resolve_dark(None));
    }

    #[test]
    fn palettes_are_distinct_and_selected() {
        assert_eq!(palette(false), &LIGHT);
        assert_eq!(palette(true), &DARK);
        assert_ne!(LIGHT.bg, DARK.bg);
        assert_eq!(LIGHT.bg, 0xffffff);
        assert_eq!(DARK.sel_bg, 0x264f78);
        assert_ne!(LIGHT.search_hit_bg, LIGHT.sel_bg);
        assert_ne!(DARK.search_hit_bg, DARK.sel_bg);
        // 変換中の下地と今の文節は見分けられる (ダークは差を大きくしてある)
        assert_eq!(LIGHT.clause_bg, LIGHT.sel_bg);
        assert_ne!(DARK.clause_bg, DARK.preedit_bg);
        assert_ne!(DARK.clause_bg, DARK.sel_bg);
        assert!(lum(DARK.clause_bg).abs_diff(lum(DARK.preedit_bg)) >= 40);
    }

    /// 簡易の明るさ (0..=255)。
    fn lum(c: Rgb) -> u32 {
        let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
        (r * 30 + g * 59 + b * 11) / 100
    }
}
