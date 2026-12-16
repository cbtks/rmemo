//! アプリのアイコン `assets/icons/` の PNG と `xmemo.ico` を、`xmemo.svg` から作り、検証する (テスト専用)。
//!
//! ICO は 6 つの PNG をそのまま並べたもの。`build.rs` が Windows の exe に埋め込む。
//! SVG を変えたら、`RMEMO_UPDATE_ICONS=1` を付けて `cargo test -p rmemo ico_matches` を実行して作り直す
//! (`ico_header` と同時に動かすと、書きかけの PNG を読むことがある)。
//! PNG と SVG が合うかは確かめない (描画の端数が環境で変わりうる)。
//! 元は rviewer (cbtks/rviewer) の同名のファイル。

use std::path::PathBuf;

/// ICO に入れる大きさ (px)。昇順。
const SIZES: [u32; 6] = [16, 32, 48, 64, 128, 256];
/// ICONDIR の大きさ (バイト)。
const DIR_LEN: usize = 6;
/// ICONDIRENTRY の大きさ (バイト)。
const ENTRY_LEN: usize = 16;

/// `assets/icons` の下のファイル。
fn icon_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("assets/icons")
        .join(name)
}

/// SVG から `SIZES` の大きさの PNG を作り直す。
fn write_pngs() {
    use resvg::{tiny_skia, usvg};
    let svg = std::fs::read(icon_path("xmemo.svg")).unwrap();
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default()).unwrap();
    for size in SIZES {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        let transform = tiny_skia::Transform::from_scale(scale, scale);
        resvg::render(&tree, transform, &mut pixmap.as_mut());
        let path = icon_path(&format!("xmemo-{size}.png"));
        pixmap.save_png(path).unwrap();
    }
}

/// 元の PNG を `SIZES` の順に読む。大きさがファイル名の数字と違えば失敗する。
fn read_pngs() -> Vec<Vec<u8>> {
    SIZES
        .iter()
        .map(|&size| {
            let name = format!("xmemo-{size}.png");
            let png = std::fs::read(icon_path(&name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(png_size(&png), (size, size), "{name} の大きさ");
            png
        })
        .collect()
}

/// PNG の幅と高さを IHDR (シグネチャの直後のチャンク) から読む。
fn png_size(png: &[u8]) -> (u32, u32) {
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "PNG ではない");
    assert_eq!(&png[12..16], b"IHDR");
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (be(16), be(20))
}

/// PNG をそのまま入れた ICO を作る。
fn build_ico(pngs: &[Vec<u8>]) -> Vec<u8> {
    // 幅と高さは 1 バイト。256 は 0 で表す。
    let dim = |v: u32| {
        assert!((1..=256).contains(&v), "ICO に入らない大きさ: {v}");
        (v % 256) as u8
    };
    let mut ico = Vec::new();
    // ICONDIR: reserved、type (1 はアイコン)、項目の数。
    ico.extend(0u16.to_le_bytes());
    ico.extend(1u16.to_le_bytes());
    ico.extend((pngs.len() as u16).to_le_bytes());
    let mut offset = DIR_LEN + ENTRY_LEN * pngs.len();
    for png in pngs {
        let (w, h) = png_size(png);
        // ICONDIRENTRY: 幅、高さ、色数、reserved、planes、bitcount、大きさ、オフセット。
        ico.extend([dim(w), dim(h), 0, 0]);
        ico.extend(1u16.to_le_bytes());
        ico.extend(32u16.to_le_bytes());
        ico.extend((png.len() as u32).to_le_bytes());
        ico.extend((offset as u32).to_le_bytes());
        offset += png.len();
    }
    for png in pngs {
        ico.extend(png);
    }
    ico
}

#[test]
fn ico_matches_pngs() {
    let path = icon_path("xmemo.ico");
    if std::env::var("RMEMO_UPDATE_ICONS").as_deref() == Ok("1") {
        write_pngs();
        std::fs::write(&path, build_ico(&read_pngs())).unwrap();
    }
    let built = build_ico(&read_pngs());
    let saved = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    // 違っても中身のバイト列は出さない。
    assert!(
        saved == built,
        "xmemo.ico が PNG と合わない。RMEMO_UPDATE_ICONS=1 で作り直す"
    );
}

#[test]
fn ico_header() {
    let ico = build_ico(&read_pngs());
    let le16 = |at: usize| u16::from_le_bytes(ico[at..at + 2].try_into().unwrap());
    let le32 = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    assert_eq!((le16(0), le16(2), le16(4)), (0, 1, 6));

    let mut sizes = Vec::new();
    // 中身は見出しの直後から、重ならずに並ぶ。
    let mut end = DIR_LEN + ENTRY_LEN * 6;
    for i in 0..6 {
        let at = DIR_LEN + ENTRY_LEN * i;
        assert_eq!(ico[at], ico[at + 1], "幅と高さ");
        sizes.push(if ico[at] == 0 { 256 } else { ico[at] as u32 });
        assert_eq!((le16(at + 4), le16(at + 6)), (1, 32));
        let (len, offset) = (le32(at + 8), le32(at + 12));
        assert!(offset >= end, "項目 {i} が前と重なる");
        end = offset + len;
        assert_eq!(png_size(&ico[offset..end]), (sizes[i], sizes[i]));
    }
    assert_eq!(end, ico.len());
    assert!(sizes.is_sorted());
    assert_eq!(sizes, SIZES);
}
