//! メニュー、キーアサインの切り替え、ヘルプ、フォントのダイアログ、プレビュー、About の結合テスト。
//!
//! 元の版 (Python) の `tests/test_window.py` の menu_labels / keyscheme / preview_* / font_menu を移した。
//! ブラウザは起動せず (`Services::open_url` を記録する関数に差し替える)、フォントの一覧も差し替える。
//! データの場所と home は一時ディレクトリで、実際の `~/.xmemo` には触らない。

use std::fs;
use std::path::{Path, PathBuf};

use memo_core::keymap::{Scheme, help_text, key_for};
use memo_core::osdep::Os;
use memo_core::storage::{HtmlMode, Storage};
use memo_core::theme::Appearance;
use slint::{ComponentHandle, Model};

use crate::menu::{self, MenuState};
use crate::tests::{Fixture, setup_in, setup_with};

/// 復元まで済ませた画面 (復元が終わるまで session.json は書かれない)。
fn setup() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let mut f = setup_with(&data, |_| None);
    f.keep(tmp);
    f.run(|a| a.restore_session());
    f
}

/// 画面のメニューの全項目 (title, id)。上から順。
fn rows(f: &Fixture) -> Vec<(String, String)> {
    let u = &f.ui;
    [
        u.get_menu_file(),
        u.get_menu_edit(),
        u.get_menu_scheme(),
        u.get_menu_view(),
        u.get_menu_appearance(),
        u.get_menu_preview(),
        u.get_menu_html(),
        u.get_menu_lineno(),
        u.get_menu_help(),
    ]
    .iter()
    .flat_map(|m| m.iter())
    .map(|r| (r.title.to_string(), r.id.to_string()))
    .collect()
}

fn titles(f: &Fixture) -> Vec<String> {
    rows(f).into_iter().map(|r| r.0).collect()
}

fn session(f: &Fixture) -> memo_core::storage::Session {
    Storage::at(&f.data, Os::current()).load_session().unwrap()
}

fn activate(f: &Fixture, id: &str) {
    f.ui.invoke_menu_activated(id.into());
    let link = f.app.borrow().link.clone();
    link.pump();
}

fn ran(f: &Fixture) -> Vec<String> {
    f.app.borrow().ran.clone()
}

fn open_md(f: &Fixture, dir: &Path, name: &str, body: &str) -> PathBuf {
    let p = dir.join(name);
    fs::write(&p, body).unwrap();
    f.run(|a| a.open_path(&p)).unwrap();
    p
}

/// `file://` の URI を OS のパスに戻す (`path_to_file_uri` の逆。Windows は `file:///C:/...`)。
fn uri_to_path(url: &str) -> PathBuf {
    let rest = url.strip_prefix("file://").unwrap();
    let rest = if cfg!(windows) && rest.as_bytes().get(2) == Some(&b':') {
        // "/C:/..." の先頭の "/" を外す
        rest.strip_prefix('/').unwrap_or(rest)
    } else {
        rest
    };
    let b = rest.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&rest[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    PathBuf::from(String::from_utf8(out).unwrap())
}

fn html_of(f: &Fixture, n: usize) -> String {
    let url = f.opened.borrow()[n].clone();
    fs::read_to_string(uri_to_path(&url)).unwrap()
}

// ---- ラベル ----

#[test]
fn menu_labels_match_original_order_and_keys() {
    let f = setup();
    let m = menu::build(MenuState {
        scheme: Scheme::Emacs,
        appearance: Appearance::System,
        html: HtmlMode::Safe,
        wrap: false,
        line_numbers: true,
    });
    let t = |v: &[menu::Entry]| v.iter().map(|e| e.title.clone()).collect::<Vec<_>>();
    assert_eq!(
        t(&m.file)
            .iter()
            .map(|s| s.split(" (").next().unwrap().to_string())
            .collect::<Vec<_>>(),
        [
            "新しいタブ",
            "開く",
            "保存",
            "名前を付けて保存",
            "再読み込み",
            "タブを閉じる",
            "終了"
        ]
    );
    assert_eq!(
        t(&m.edit)
            .iter()
            .map(|s| s.split(" (").next().unwrap().to_string())
            .collect::<Vec<_>>(),
        [
            "元に戻す",
            "やり直し",
            "切り取り",
            "コピー",
            "貼り付け",
            "すべて選択",
            "検索",
            "後方検索",
            "置換"
        ]
    );
    assert_eq!(t(&m.scheme), ["● Emacs", "○ Windows"]);
    assert_eq!(
        t(&m.appearance),
        ["● システムに合わせる", "○ ライト", "○ ダーク"]
    );
    assert_eq!(
        t(&m.html),
        [
            "○ テキスト表示",
            "● 安全なタグのみHTML表示",
            "○ 全てのタグをHTML表示(危険)"
        ]
    );
    assert_eq!(t(&m.lineno), ["✓ Markdownに行番号をつける"]);
    assert_eq!(t(&m.view)[0], "　右端で折り返す");
    assert_eq!(
        t(&m.view)
            .iter()
            .map(|s| s.split(" (").next().unwrap().to_string())
            .collect::<Vec<_>>()[1..],
        ["拡大", "縮小", "既定のサイズ", "フォント"]
    );
    assert!(t(&m.preview)[0].starts_with("ファイルのプレビュー"));
    assert_eq!(t(&m.help)[1], "xmemo について");
    assert!(t(&m.help)[0].starts_with("キー操作一覧"));
    // 画面の項目は build の結果と同じ
    let all: Vec<String> = m.all().map(|e| e.title.clone()).collect();
    assert_eq!(titles(&f).len(), all.len());
}

#[test]
fn menu_labels_have_key_hints() {
    let f = setup();
    let l = titles(&f);
    assert!(l.contains(&"保存 (C-x C-s)".to_string()), "{l:?}");
    assert!(
        l.contains(&"ファイルのプレビュー (M-p)".to_string()),
        "{l:?}"
    );
    assert!(
        l.contains(&"元に戻す (C-/)".to_string()) || l.iter().any(|s| s.starts_with("元に戻す ("))
    );
    // 割り当ての無い項目は、キーを併記しない
    assert!(l.contains(&"　右端で折り返す".to_string()));
    assert!(l.contains(&"xmemo について".to_string()));
    // 項目のキーは key_for と同じ
    for (title, id) in rows(&f) {
        if let Some(k) = key_for(Scheme::Emacs, &id) {
            assert!(title.ends_with(&format!(" ({k})")), "{title}");
        }
    }
}

// 入れ子のメニューの題は main.slint に直に書いてあり、画面なしでは取れないので、ソースで確かめる
#[test]
fn html_tag_submenu_title() {
    let src = include_str!("../ui/main.slint");
    let preview = src.find("for r in root.menu-preview").unwrap();
    let title = src.find("title: \"　Markdown のHTMLタグ\";").unwrap();
    let html = src.find("for r in root.menu-html").unwrap();
    let lineno = src.find("for r in root.menu-lineno").unwrap();
    assert!(preview < title && title < html && html < lineno);
}

#[test]
fn preview_menu_label_order() {
    let f = setup();
    let l = titles(&f);
    let i = l
        .iter()
        .position(|s| s.starts_with("ファイルのプレビュー"))
        .unwrap();
    assert_eq!(l[i + 1], "○ テキスト表示");
    assert!(
        l.iter()
            .position(|s| s == "✓ Markdownに行番号をつける")
            .unwrap()
            > i
    );
}

// ---- すべての項目がコマンドを実行する ----

#[test]
fn every_menu_item_runs_its_command() {
    let all_ids: Vec<String> = rows(&setup()).into_iter().map(|r| r.1).collect();
    assert_eq!(all_ids.len(), 7 + 9 + 2 + 5 + 3 + 1 + 3 + 1 + 2);
    for id in &all_ids {
        let f = setup();
        f.dialogs.answer_open(None);
        f.dialogs.answer_save(None);
        f.dialogs.answer_save(None);
        f.dialogs.answer_choose(&[1, 1, 1]);
        f.type_str("ab");
        match id.as_str() {
            "new-tab" => {
                activate(&f, id);
                assert_eq!(f.app.borrow().tab_count(), 2);
            }
            "find-file" => {
                activate(&f, id);
                assert!(f.dialogs.open_answers.borrow().is_empty());
            }
            "save" | "write-file" => {
                activate(&f, id);
                assert_eq!(f.dialogs.save_names.borrow().len(), 1, "{id}");
            }
            "reload-file" | "close-tab" => {
                activate(&f, id);
                assert_eq!(ran(&f), [id.as_str()]);
            }
            "quit" => {
                f.dialogs.answer_choose(&[0]);
                activate(&f, id);
                assert!(f.app.borrow().quit_confirmed || f.app.borrow().quitting);
            }
            "undo" => {
                activate(&f, id);
                assert_ne!(f.text(), "ab");
            }
            "redo" => {
                activate(&f, "undo");
                activate(&f, id);
                assert_eq!(f.text(), "ab");
            }
            "kill-region" => {
                f.run(|a| a.tab_mut().ed.select_range(0, 2));
                activate(&f, id);
                assert_eq!(f.text(), "");
                assert_eq!(f.app.borrow().clipboard.raw().as_deref(), Some("ab"));
            }
            "copy-region" => {
                f.run(|a| a.tab_mut().ed.select_range(0, 2));
                activate(&f, id);
                assert_eq!(f.text(), "ab");
                assert_eq!(f.app.borrow().clipboard.raw().as_deref(), Some("ab"));
            }
            "yank" => {
                f.app.borrow_mut().clipboard.set_text("XY").unwrap();
                activate(&f, id);
                assert_eq!(f.text(), "abXY");
            }
            "select-all" => {
                activate(&f, id);
                assert_eq!(f.app.borrow().ed().selection(), Some((0, 2)));
            }
            "isearch-forward" | "isearch-backward" | "query-replace" => {
                activate(&f, id);
                assert!(f.app.borrow().search.active(), "{id}");
            }
            "scheme:emacs" | "scheme:windows" => {
                activate(&f, id);
                let want = if id.ends_with("windows") {
                    Scheme::Windows
                } else {
                    Scheme::Emacs
                };
                assert_eq!(f.app.borrow().scheme(), want);
                assert_eq!(f.echo(), format!("キーアサイン: {}", want.label()));
            }
            "toggle-wrap" => {
                activate(&f, id);
                assert!(f.app.borrow().wrap());
            }
            "zoom-in" | "zoom-out" | "zoom-reset" => {
                activate(&f, id);
                let want = match id.as_str() {
                    "zoom-in" => 1,
                    "zoom-out" => -1,
                    _ => 0,
                };
                assert_eq!(f.app.borrow().zoom(), want);
            }
            "font" => {
                activate(&f, id);
                assert!(f.ui.get_font_dlg_visible());
            }
            "appearance:system" | "appearance:light" | "appearance:dark" => {
                activate(&f, id);
                let want = match id.as_str() {
                    "appearance:light" => Appearance::Light,
                    "appearance:dark" => Appearance::Dark,
                    _ => Appearance::System,
                };
                assert_eq!(f.app.borrow().appearance(), want);
            }
            "preview-markdown" => {
                activate(&f, id);
                assert_eq!(f.echo(), "関連付けられたアプリがありません");
            }
            "html:text" | "html:safe" | "html:raw" => {
                activate(&f, id);
                assert_eq!(
                    f.app.borrow().preview_html(),
                    HtmlMode::normalize(id.strip_prefix("html:").unwrap())
                );
            }
            "preview-line-numbers" => {
                activate(&f, id);
                assert!(!f.app.borrow().preview_line_numbers());
            }
            "help" => {
                activate(&f, id);
                assert!(f.app.borrow().help.as_ref().unwrap().window().is_visible());
            }
            "about" => {
                activate(&f, id);
                assert!(f.app.borrow().about.as_ref().unwrap().window().is_visible());
            }
            other => panic!("メニューの項目 {other} のテストが無い"),
        }
        // コマンドの項目は、同じ名前のコマンドとして実行されている (キーと同じ経路)
        if !id.contains(':') && !matches!(id.as_str(), "about" | "preview-line-numbers" | "redo") {
            assert!(ran(&f).contains(id), "{id}: {:?}", ran(&f));
        }
        assert!(!f.echo().contains("未実装"), "{id}");
    }
}

#[test]
fn menu_command_clears_esc_pending() {
    let f = setup();
    f.key(&char::from(slint::platform::Key::Escape).to_string());
    assert!(f.app.borrow().keymap.pending());
    activate(&f, "new-tab");
    assert!(!f.app.borrow().keymap.pending());
    assert_eq!(f.echo(), "");
}

// ---- 状態の印 ----

#[test]
fn radio_and_check_marks_follow_state() {
    let f = setup();
    let has = |f: &Fixture, s: &str| titles(f).contains(&s.to_string());
    activate(&f, "appearance:dark");
    assert!(has(&f, "● ダーク") && has(&f, "○ システムに合わせる") && has(&f, "○ ライト"));
    activate(&f, "appearance:light");
    assert!(has(&f, "● ライト") && has(&f, "○ ダーク"));
    activate(&f, "appearance:system");
    assert!(has(&f, "● システムに合わせる"));
    activate(&f, "html:raw");
    assert!(has(&f, "● 全てのタグをHTML表示(危険)") && has(&f, "○ 安全なタグのみHTML表示"));
    activate(&f, "preview-line-numbers");
    assert!(has(&f, "　Markdownに行番号をつける"));
    assert_eq!(session(&f).preview_html, HtmlMode::Raw);
    assert!(!session(&f).preview_line_numbers);
    activate(&f, "toggle-wrap");
    assert!(has(&f, "✓ 右端で折り返す"));
    // キーからでも (メニューを使わなくても) 印は合う
    f.run(|a| a.set_wrap(false));
    assert!(has(&f, "　右端で折り返す"));
    assert_eq!(f.ui.get_appearance(), 0);
}

#[test]
fn appearance_is_passed_to_slint_widgets_and_probe_stays_system() {
    let f = setup();
    activate(&f, "appearance:dark");
    assert_eq!(f.ui.get_appearance(), 2);
    assert!(f.app.borrow().is_dark());
    // システムの外観を読む窓は、強制した外観の影響を受けない (Palette はウィンドウごと)
    assert!(!f.app.borrow().probe.as_ref().unwrap().get_dark());
    activate(&f, "appearance:light");
    assert_eq!(f.ui.get_appearance(), 1);
    assert!(!f.app.borrow().is_dark());
    assert_eq!(session(&f).appearance, Appearance::Light);
}

// ---- キーアサインの切り替え ----

#[test]
fn keyscheme_menu_switch() {
    let f = setup();
    assert_eq!(f.app.borrow().scheme(), Scheme::Emacs);
    assert_eq!(f.ui.get_new_tab_tip(), "新しいタブ (C-t)");
    activate(&f, "scheme:windows");
    assert_eq!(f.app.borrow().scheme(), Scheme::Windows);
    let l = titles(&f);
    assert!(l.contains(&"保存 (C-s)".to_string()), "{l:?}");
    assert!(l.iter().any(|s| s == "終了" || s.starts_with("終了")));
    assert!(l.contains(&"● Windows".to_string()) && l.contains(&"○ Emacs".to_string()));
    assert_eq!(f.echo(), "キーアサイン: Windows");
    assert_eq!(session(&f).keyscheme, Scheme::Windows);
    let tip = match key_for(Scheme::Windows, "new-tab") {
        Some(k) => format!("新しいタブ ({k})"),
        None => "新しいタブ".to_string(),
    };
    assert_eq!(f.ui.get_new_tab_tip().to_string(), tip);
    activate(&f, "scheme:emacs");
    assert_eq!(f.app.borrow().scheme(), Scheme::Emacs);
    assert!(titles(&f).contains(&"保存 (C-x C-s)".to_string()));
    assert_eq!(f.ui.get_new_tab_tip(), "新しいタブ (C-t)");
    assert_eq!(session(&f).keyscheme, Scheme::Emacs);
}

#[test]
fn keyscheme_switch_aborts_search_and_pending() {
    let f = setup();
    f.type_str("foo bar foo");
    f.app.borrow_mut().tab_mut().ed.set_cursor(4);
    f.ctrl("s");
    assert!(f.app.borrow().search.active());
    activate(&f, "scheme:windows");
    assert!(!f.app.borrow().search.active());
    assert!(!f.ui.get_mb_visible());
    assert_eq!(f.cursor(), 4);
    // C-x 待ちも取り消す
    activate(&f, "scheme:emacs");
    f.ctrl("x");
    assert!(f.app.borrow().keymap.pending());
    activate(&f, "scheme:windows");
    assert!(!f.app.borrow().keymap.pending());
}

#[test]
fn keyscheme_same_value_keeps_menu_and_search() {
    let f = setup();
    f.type_str("foo");
    let before = titles(&f);
    f.ctrl("s");
    assert!(f.app.borrow().search.active());
    // 切り替わらないので、検索は中断しない (元の版は知らせて保存はする)
    f.run(|a| a.set_scheme(Scheme::Emacs));
    assert!(f.app.borrow().search.active());
    assert_eq!(titles(&f), before);
}

#[test]
fn keyscheme_switch_changes_keys() {
    let f = setup();
    activate(&f, "scheme:windows");
    f.type_str("hello");
    f.ctrl("a");
    assert_eq!(f.app.borrow().ed().selection(), Some((0, 5)));
    f.ctrl("x");
    assert_eq!(f.text(), "");
}

// ---- ヘルプ ----

#[test]
fn help_text_window_reused_and_follows_scheme() {
    let f = setup();
    activate(&f, "help");
    let body = f.app.borrow().help.as_ref().unwrap().get_body().to_string();
    assert_eq!(body, help_text(Scheme::Emacs));
    assert!(body.contains("キー操作 (Emacs: ") && body.contains("ESC+<キー> で代替"));
    assert!(body.contains("マウス"));
    for (k, _) in Scheme::Emacs.bindings() {
        assert!(body.contains(k));
    }
    // 開いたまま切り替えると、文面も変わる
    activate(&f, "scheme:windows");
    let body = f.app.borrow().help.as_ref().unwrap().get_body().to_string();
    assert_eq!(body, help_text(Scheme::Windows));
    assert_eq!(
        body.lines().next().unwrap(),
        "キー操作 (Windows: C- = Ctrl, M- = Alt, S- = Shift)"
    );
    // 使い回す (2 つ目の窓を作らない)
    let p1 = f.app.borrow().help.as_ref().unwrap().as_weak();
    activate(&f, "help");
    let w = f.app.borrow().help.as_ref().unwrap().as_weak();
    assert!(p1.upgrade().is_some() && w.upgrade().is_some());
    // ESC に当たるコールバックで閉じる。メインのウィンドウは開いたまま
    f.app.borrow().help.as_ref().unwrap().invoke_close_window();
    assert!(!f.app.borrow().help.as_ref().unwrap().window().is_visible());
    assert!(f.ui.window().is_visible());
    activate(&f, "help");
    assert!(f.app.borrow().help.as_ref().unwrap().window().is_visible());
}

#[test]
fn help_window_via_key() {
    let f = setup();
    // M-? など、help に割り当てたキー (表から引く)
    let k = key_for(Scheme::Emacs, "help");
    if let Some(k) = k {
        assert!(!k.is_empty());
    }
    f.cmd("help");
    assert!(f.app.borrow().help.is_some());
}

// ---- About ----

#[test]
fn about_opens_with_version() {
    let f = setup();
    activate(&f, "about");
    let a = f.app.borrow();
    let w = a.about.as_ref().unwrap();
    assert!(w.window().is_visible());
    assert_eq!(w.get_version(), env!("CARGO_PKG_VERSION"));
    w.invoke_close_window();
    assert!(!w.window().is_visible());
}

// ---- フォント ----

fn shown(f: &Fixture) -> Vec<String> {
    f.ui.get_font_items()
        .iter()
        .map(|s| s.to_string())
        .collect()
}

#[test]
fn font_dialog_lists_default_then_mono_then_others() {
    let f = setup();
    activate(&f, "font");
    assert!(f.ui.get_font_dlg_visible());
    assert_eq!(
        shown(&f),
        [
            memo_core::osdep::default_font_here(),
            "DejaVu Sans Mono",
            "Alpha Serif",
            "Zeta Sans"
        ]
    );
    // 今のフォント (既定) が選ばれていて、見本にも出る
    assert_eq!(f.ui.get_font_sel(), 0);
    assert_eq!(
        f.ui.get_font_sample(),
        memo_core::osdep::default_font_here()
    );
}

#[test]
fn font_menu_applies_and_saves() {
    let f = setup();
    f.type_str("x");
    f.run(|a| a.new_tab());
    activate(&f, "font");
    f.ui.invoke_font_pick(2);
    assert_eq!(f.ui.get_font_sample(), "Alpha Serif");
    f.ui.invoke_font_ok();
    let link = f.app.borrow().link.clone();
    link.pump();
    assert!(!f.ui.get_font_dlg_visible());
    assert_eq!(f.app.borrow().font(), "Alpha Serif");
    assert_eq!(session(&f).font, "Alpha Serif");
    // 画面のフォントにも反映される (入っていない環境では等幅で代用)
    assert!(!f.ui.get_font_name().is_empty());
}

#[test]
fn font_dialog_cancel_changes_nothing() {
    let f = setup();
    let before = f.app.borrow().font().to_string();
    activate(&f, "font");
    f.ui.invoke_font_pick(3);
    f.ui.invoke_font_cancel();
    assert!(!f.ui.get_font_dlg_visible());
    assert_eq!(f.app.borrow().font(), before);
    // ESC でも取り消せる
    activate(&f, "font");
    f.key(&char::from(slint::platform::Key::Escape).to_string());
    assert!(!f.ui.get_font_dlg_visible());
    assert_eq!(f.app.borrow().font(), before);
}

#[test]
fn font_dialog_keys_filter_and_enter() {
    let f = setup();
    activate(&f, "font");
    // 下キーで移動、Return で決定
    f.key(&char::from(slint::platform::Key::DownArrow).to_string());
    assert_eq!(f.ui.get_font_sel(), 1);
    f.key(&char::from(slint::platform::Key::UpArrow).to_string());
    assert_eq!(f.ui.get_font_sel(), 0);
    // 絞り込み
    f.ui.set_font_filter("serif".into());
    f.ui.invoke_font_filter_edited();
    assert_eq!(shown(&f), ["Alpha Serif"]);
    assert_eq!(f.ui.get_font_sel(), 0);
    f.key(&char::from(slint::platform::Key::Return).to_string());
    assert!(!f.ui.get_font_dlg_visible());
    assert_eq!(f.app.borrow().font(), "Alpha Serif");
}

#[test]
fn font_dialog_blocks_menu_and_keeps_uninstalled_saved_name() {
    let f = setup();
    f.run(|a| a.set_font("Not Installed Font"));
    activate(&f, "font");
    // 導入されていないので、何も選ばれていない。OK でも変わらない
    assert_eq!(f.ui.get_font_sel(), -1);
    activate(&f, "new-tab");
    assert_eq!(f.app.borrow().tab_count(), 1);
    f.ui.invoke_font_ok();
    assert_eq!(f.app.borrow().font(), "Not Installed Font");
    assert_eq!(session(&f).font, "Not Installed Font");
}

// ---- プレビュー ----

#[test]
fn preview_opens_unsaved_content() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    open_md(&f, d.path(), "doc.md", "# 見出し\n");
    f.run(|a| {
        let n = a.ed().len();
        a.tab_mut().ed.replace_range(n, n, "未保存の編集\n");
    });
    f.alt("p");
    assert_eq!(f.opened.borrow().len(), 1);
    let url = f.opened.borrow()[0].clone();
    assert!(url.starts_with("file://"));
    let html = html_of(&f, 0);
    assert!(html.contains("未保存の編集") && html.contains("見出し"));
    let dir = f.app.borrow().preview_dir.clone().unwrap();
    assert!(url.contains(&memo_core::preview::path_to_file_uri(&dir)));
    assert!(
        dir.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("rmemo-preview-")
    );
    assert_eq!(f.echo(), "プレビューを開きました: doc.md");
    // 既定では行番号付き、安全なタグ (CSP あり)
    assert!(html.contains("memo-ln") && html.contains("Content-Security-Policy"));
}

#[test]
fn preview_esc_p_and_menu() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    open_md(&f, d.path(), "doc.markdown", "# a\n");
    f.key(&char::from(slint::platform::Key::Escape).to_string());
    f.key("p");
    assert_eq!(f.opened.borrow().len(), 1);
    assert!(!f.app.borrow().keymap.pending());
    activate(&f, "preview-markdown");
    assert_eq!(f.opened.borrow().len(), 2);
}

#[test]
fn preview_not_markdown() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    let p = d.path().join("a.bat");
    fs::write(&p, "x").unwrap();
    f.run(|a| a.open_path(&p));
    f.alt("p");
    assert!(f.opened.borrow().is_empty());
    assert_eq!(f.echo(), "この種類のファイルは開けません: .bat");
    // 無名のタブ
    let f2 = setup();
    f2.type_str("# untitled");
    f2.alt("p");
    assert!(f2.opened.borrow().is_empty());
    assert_eq!(f2.echo(), "関連付けられたアプリがありません");
    assert!(f2.app.borrow().preview_dir.is_none());
}

#[test]
fn preview_twice_overwrites_and_recreates_removed_dir() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    open_md(&f, d.path(), "doc.md", "# 見出し\n");
    f.cmd("preview-markdown");
    f.run(|a| a.tab_mut().ed.replace_range(0, 0, "二回目の内容\n"));
    f.cmd("preview-markdown");
    assert_eq!(f.opened.borrow()[0], f.opened.borrow()[1]);
    assert!(html_of(&f, 1).contains("二回目の内容"));
    let dir = f.app.borrow().preview_dir.clone().unwrap();
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    fs::remove_dir_all(&dir).unwrap();
    f.cmd("preview-markdown");
    assert_eq!(f.opened.borrow().len(), 3);
    assert!(f.app.borrow().preview_dir.as_ref().unwrap().is_dir());
    assert!(html_of(&f, 2).contains("見出し"));
}

#[test]
fn preview_dir_that_is_not_a_dir_is_recreated() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    open_md(&f, d.path(), "doc.md", "# a\n");
    assert!(f.app.borrow().preview_dir.is_none());
    // 一時ディレクトリの場所にファイルがある (ディレクトリではない) 状態
    f.run(|a| {
        let bad = d.path().join("file-not-dir");
        fs::write(&bad, "x").unwrap();
        a.preview_dir = Some(bad);
    });
    // 消されている扱いで作り直すので、成功する (元の版と同じ)
    f.cmd("preview-markdown");
    assert_eq!(f.opened.borrow().len(), 1);
}

#[test]
fn preview_browser_failure_message() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    let f = setup_with(&data, |_| None);
    f.run(|a| a.restore_session());
    // 失敗する opener に差し替える
    f.app.borrow_mut().open_url = std::rc::Rc::new(|_| Err(std::io::Error::other("no browser")));
    let p = d.path().join("doc.md");
    fs::write(&p, "# a\n").unwrap();
    f.run(|a| a.open_path(&p));
    f.cmd("preview-markdown");
    assert_eq!(f.echo(), "ブラウザを起動できません: no browser");
}

#[test]
fn preview_html_modes_and_line_numbers_follow_settings() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    open_md(
        &f,
        d.path(),
        "doc.md",
        "a <b>bold</b>\n\n```mermaid\nA\n```\n",
    );
    let mut n = 0;
    for (id, csp, raw_b) in [
        ("html:safe", true, true),
        ("html:text", false, false),
        ("html:raw", false, true),
    ] {
        activate(&f, id);
        f.cmd("preview-markdown");
        let html = html_of(&f, n);
        n += 1;
        assert_eq!(html.contains("Content-Security-Policy"), csp, "{id}");
        assert_eq!(html.contains("<b>bold</b>"), raw_b, "{id}");
        if id == "html:text" {
            assert!(html.contains("&lt;b&gt;"));
        }
    }
    activate(&f, "preview-line-numbers");
    f.cmd("preview-markdown");
    let html = html_of(&f, n);
    // 図の CSS と script も memo-ln を含むので、本文の印で見る
    assert!(html.contains("<body>\n"));
    assert!(!html.contains("<span class=\"memo-ln\">"));
    activate(&f, "preview-line-numbers");
    f.cmd("preview-markdown");
    assert!(html_of(&f, n + 1).contains("<span class=\"memo-ln\">"));
    assert!(session(&f).preview_line_numbers);
}

#[test]
fn preview_dir_removed_on_quit() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    open_md(&f, d.path(), "doc.md", "# a\n");
    f.cmd("preview-markdown");
    let dir = f.app.borrow().preview_dir.clone().unwrap();
    assert!(dir.is_dir());
    f.cmd("quit");
    assert!(!dir.exists());
}

// 終了の処理を通らないテストでも、一時フォルダーに残さない (#45)
#[test]
fn preview_dir_removed_when_fixture_is_dropped() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    open_md(&f, d.path(), "doc.md", "# a\n");
    f.cmd("preview-markdown");
    let dir = f.app.borrow().preview_dir.clone().unwrap();
    assert!(dir.is_dir());
    drop(f);
    assert!(!dir.exists());
}

// パッケージ (MSIX) 版は、自分のデータの場所の下 (無ければ作る) に置く
#[test]
fn preview_dir_of_package_is_in_local_cache() {
    let d = tempfile::tempdir().unwrap();
    let f = setup();
    f.run(|a| {
        a.os = memo_core::osdep::Os::Windows;
        a.env = a
            .env
            .clone()
            .with("LOCALAPPDATA", d.path().to_str().unwrap())
            .with_package_family("cbtks.xmemo_0123456789abc");
    });
    open_md(&f, d.path(), "doc.md", "# a\n");
    f.cmd("preview-markdown");
    let dir = f.app.borrow().preview_dir.clone().unwrap();
    let parent = d
        .path()
        .join("Packages/cbtks.xmemo_0123456789abc/LocalCache/Local/xmemo/preview");
    assert_eq!(dir.parent().unwrap(), parent);
    assert!(html_of(&f, 0).contains("<h1"));
    f.cmd("quit");
    assert!(!dir.exists());
}

#[test]
fn preview_default_settings_without_session() {
    let f = setup();
    assert_eq!(f.app.borrow().preview_html(), HtmlMode::Safe);
    assert!(f.app.borrow().preview_line_numbers());
}

// ---- タブの帯の ◀ ▶ ----

#[test]
fn tab_arrows_switch_tabs_and_stop_at_ends() {
    let f = setup();
    f.ui.window()
        .set_size(slint::LogicalSize::new(260.0, 400.0));
    for _ in 0..5 {
        f.type_str("some longer title");
        f.run(|a| a.new_tab());
    }
    assert!(f.ui.get_tabs_overflow());
    assert_eq!(f.app.borrow().current_index(), 5);
    assert!(f.ui.get_tabs_can_left() && !f.ui.get_tabs_can_right());
    f.ui.invoke_tab_scroll_left();
    assert_eq!(f.app.borrow().current_index(), 4);
    assert!(f.ui.get_tabs_can_right());
    // 選んだタブは、見える範囲に入っている
    let sel = |f: &Fixture| {
        f.ui.get_tabs()
            .iter()
            .any(|t| t.selected && t.index == f.app.borrow().current_index() as i32)
    };
    assert!(sel(&f));
    for _ in 0..10 {
        f.ui.invoke_tab_scroll_left();
        assert!(sel(&f));
    }
    // 端で止まる (回らない)
    assert_eq!(f.app.borrow().current_index(), 0);
    assert!(!f.ui.get_tabs_can_left());
    f.ui.invoke_tab_scroll_right();
    assert_eq!(f.app.borrow().current_index(), 1);
    for _ in 0..10 {
        f.ui.invoke_tab_scroll_right();
        assert!(sel(&f));
    }
    assert_eq!(f.app.borrow().current_index(), 5);
    f.ui.invoke_tab_scroll_right();
    assert_eq!(f.app.borrow().current_index(), 5);
}

#[test]
fn tab_wheel_scrolls_range_without_switching() {
    let f = setup();
    f.ui.window()
        .set_size(slint::LogicalSize::new(260.0, 400.0));
    for _ in 0..5 {
        f.type_str("some longer title");
        f.run(|a| a.new_tab());
    }
    f.ui.invoke_tab_wheel(10.0);
    assert_eq!(f.app.borrow().current_index(), 5);
}

#[test]
fn menu_survives_session_restore_with_scheme() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    {
        let f = setup_in(&data);
        f.run(|a| a.restore_session());
        activate(&f, "scheme:windows");
        activate(&f, "appearance:dark");
    }
    let f = setup_in(&data);
    f.run(|a| {
        a.restore_session();
    });
    assert!(titles(&f).contains(&"保存 (C-s)".to_string()));
    assert!(titles(&f).contains(&"● ダーク".to_string()));
}

#[test]
fn help_window_scrolls_with_keys_and_wheel() {
    use slint::platform::{Key, WindowEvent};
    let f = setup();
    activate(&f, "help");
    let h = f.app.borrow().help.as_ref().unwrap().as_weak().unwrap();
    // 内容より低い窓にする
    h.window().set_size(slint::LogicalSize::new(400.0, 200.0));
    let send = |text: &str| {
        h.window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.into() });
        h.window()
            .dispatch_event(WindowEvent::KeyReleased { text: text.into() });
    };
    let k = |k: Key| char::from(k).to_string();
    assert_eq!(h.get_scroll_y(), 0.0);
    send(&k(Key::DownArrow));
    let y1 = h.get_scroll_y();
    assert!(y1 < 0.0, "↓ で下へ: {y1}");
    send(&k(Key::PageDown));
    let y2 = h.get_scroll_y();
    assert!(y2 < y1, "PageDown: {y2} < {y1}");
    send(&k(Key::UpArrow));
    assert!(h.get_scroll_y() > y2);
    send(&k(Key::End));
    let end = h.get_scroll_y();
    assert!(end < y2);
    send(&k(Key::DownArrow));
    assert_eq!(h.get_scroll_y(), end, "末尾より先へは行かない");
    send(&k(Key::Home));
    assert_eq!(h.get_scroll_y(), 0.0);
    send(&k(Key::UpArrow));
    assert_eq!(h.get_scroll_y(), 0.0, "先頭より前へは行かない");
    // ホイール
    h.window().dispatch_event(WindowEvent::PointerMoved {
        position: slint::LogicalPosition::new(100.0, 100.0),
    });
    h.window().dispatch_event(WindowEvent::PointerScrolled {
        position: slint::LogicalPosition::new(100.0, 100.0),
        delta_x: 0.0,
        delta_y: -60.0,
    });
    assert!(h.get_scroll_y() < 0.0, "ホイールで下へ");
    // ESC で閉じる
    send(&k(Key::Escape));
    assert!(!h.window().is_visible());
}
