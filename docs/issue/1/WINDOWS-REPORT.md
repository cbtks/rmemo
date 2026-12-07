# Windows 11 での調査の報告 (issue #1, S20)

`docs/issue/1/WINDOWS.md` の指示に従って、Windows 11 の Claude Code が調べた結果です。

## 環境と進め方

- 環境:
  - Windows 11 Pro 10.0.26300、表示倍率 100% (96 dpi)
  - システムの外観はダーク
  - MS-IME
  - Git for Windows 2.56.1
- ブランチ: `fix/issue1-windows`。`feature/issue1-rust-port` の `e980682` から分けた。
- 試したときは、`RMEMO_DIR` を `%TEMP%\rmemo-try` などの一時フォルダに向けた。`%APPDATA%\rmemo` には触れていない。
- 確かめ方:
  - PowerShell から Win32 API を呼んで調べた。
    - 窓の矩形: `GetWindowRect`、`GetClientRect`
    - IME の状態: `ImmGetDefaultIMEWnd` に `WM_IME_CONTROL` を送る (`IMC_GETOPENSTATUS`、`IMC_GETCONVERSIONMODE`)
  - キーとマウスは `keybd_event` と `mouse_event` で送った。
  - スクリーンショットは rmemo の窓の範囲だけを撮った。
  - 調べるための記録 (`errlog::write`) は一時的に足し、調べ終わってから消した。
- 比べるために、元の版 `019df65` を別の worktree でビルドし、同じ手順で試した。

## W1〜W5

### W1: MS-IME の変換候補の一覧が、入力中の文字を隠す

- 確かめた版: `e980682` (Ubuntu 側の修正が入った版) と、`42fbfaf`。
- 再現したか: しなかった。Ubuntu 側の修正で直っていた。
- 確かめたこと:
  - 「nihongonokanji」と打ち、変換キーを 2 回押して、候補の一覧を出した。ライトとダークで試した。
  - 候補の一覧は、行のすぐ下に出る。入力中の文字は隠れない。
  - 今の文節 (`clause_bg` の青い下地) とほかの文節 (薄い下地) は、ダークでも見分けられる。
- 原因: Ubuntu 側の見立てのとおり。`text-cursor-width` が 0 だと、`set_ime_cursor_area` に渡す矩形が空になる。
  - winit は、この矩形を `CANDIDATEFORM` の `CFS_EXCLUDE` で `ImmSetCandidateWindow` に渡す (`winit-0.30.13/src/platform_impl/windows/ime.rs:115-139`)。
  - 今回の調べでは、元の版で W1 が出ることまでは確かめていない。
- 直し方: Ubuntu 側の修正 (`text-cursor-width: 2px`、配色の見直し) のままにした。追加の変更は無い。
- 利用者の確認の結果: 未。実機のキーボードで打って、見やすさを確かめてほしい。

### W2: クリックした位置が下にずれる。メニューバーの下に 1 行分のすき間が出る

- 確かめた版: `e980682`。直した版は `42fbfaf`。
- 再現したか: した。`e980682` で、起動した直後から出た。
  - メニューバーとタブの帯の間に、黒い帯 (約 20px) が出た。
  - 中身は、縦に少し縮んで描かれていた。
- 原因:
  - winit は、メニューの無い窓として大きさを決めて、窓を作る (クライアント 800x600)。そのあと muda が `SetMenu` でメニューバーを付けると、クライアント領域は 800x580 に縮む。
  - Slint が持つ大きさは、正しく 800x580 になる。
    - 記録: `Resized 800x600` → `Resized 800x580`。`window.size()` は `GetClientRect` と同じ。
    - このため、Ubuntu 側の `sync_client_size` は一度も補正しなかった。
  - しかし、femtovg (OpenGL / WGL) の描画面は 600 の高さのまま残る。DWM がそれを 580 に縮めてクライアント領域に映すので、上に黒い帯が出て、表示とクリックの位置がずれる。
  - 根拠:
    - `SLINT_BACKEND=winit-software` で起動すると、黒い帯は出なかった。大きさの数字は同じだった。
    - `SetWindowPos` で窓の幅を 1px だけ変えると、黒い帯が消えて、正しい配置に戻った。本当の大きさの変更で、描画面が作り直されるため。
    - 外観の切り替えで直ることがあるのも、同じ理由と見ている (再描画や大きさの通知が起きるため)。ただし、外観の切り替えでは確かめていない。
  - 利用者が `019df65` で見た「二重起動のあとの W2」は、今回は確かめていない。見立ては次のとおり。
    - 元の版は、前面に出すときに `show()` を呼んでいた。
    - `show()` の中では、描画面の大きさの処理がやり直される (`i-slint-core-1.19.1/window.rs:2115-2146`)。
    - 直した版は、Windows では `show()` を呼ばない (W4 を参照)。
  - 付随する不具合: 元の版では、終了時に保存する窓の高さが、起動のたびに 20px ずつ縮んでいた。
    - `019df65` で起動と終了を 2 回くり返すと、session.json の `height` は 600 → 580 → 560 になった。
- 直し方:
  - `winos::fit_frame_to_menu` を足した。窓 (HWND) ができてメニューバーが付いたら、1 回だけ窓をメニューバーの高さだけ高くする。
    - 高さの差は、`AdjustWindowRectExForDpi` で、メニューの有り / 無しを比べて求める。
    - クライアント領域は、Slint が頼んだ大きさ (800x600) に戻る。本当の大きさの変更なので、描画面も作り直される。
    - 最小化と最大化のときは、何もしない。
    - 起動直後にメニューバーがまだ付いていなければ、300ms 後にもう一度試す。
  - 250ms ごとの `sync_client_size` は、効果が無いので取り除いた。
  - 直した版で、起動と終了を 2 回くり返した。クライアントは 800x600 のままで、保存した大きさも 800x600 のままだった。
- 回帰テスト: `winos::win::tests::fit_restores_client_height_after_menu` (Windows だけ)。見えない窓にメニューを付けるとクライアント領域が縮み、`fit_hwnd_to_menu` で元の高さに戻ることを確かめる。
- 利用者の確認の結果: 未。

### W3: 名前を付けて保存のファイルの種類が「All Files」しかない

- 確かめた版: `e980682`。
- 再現したか: しなかった。Ubuntu 側の修正で直っていた。
- 確かめたこと: C-x C-w で「名前を付けて保存」を開いた。種類の欄には、初めに「テキスト ファイル (*.txt)」が選ばれていて、「すべてのファイル (*.*)」も選べる。
  - 元の Windows 版 (`memo/tkui/filedialog.py` の `TYPE_LABELS`) と同じ。
- 補足: rfd は、最初の種類の拡張子を `SetDefaultExtension` に渡す (`rfd-0.18.0/src/backend/win_cid/file_dialog/dialog_ffi.rs:189-195`)。そのため、保存で「テキスト」が選ばれているとき、拡張子を付けずに入れた名前には `.txt` が付く。元の版の `complete_txt` と同じ動き。
- 直し方: 追加の変更は無い。
- 利用者の確認の結果: 未。

### W4: 二重起動のあと、日本語入力に切り替えられなくなる

- 確かめた版: `019df65` (元の版) と `e980682`。直した版は `42fbfaf`。
- 再現の手順:
  1. 1 つ目の rmemo を起動する。
  2. 別の窓 (試しに作ったフォーム) を前面に出す。
  3. 2 つ目を `rmemo.exe a.txt` で起動する。
  4. 1 つ目で、半角/全角キー (`VK_KANJI`) を 2 回送る。
- 再現したか:
  - `019df65`: した。前面に出したあと、変換モードは 0 になり、半角/全角を押しても IME が開かなかった (open=0 のまま)。
  - `e980682`: しなかった。
- 原因: 表示している窓に `slint::ComponentHandle::show()` を呼び直すこと。Ubuntu 側の見立て (`focus_window` の Alt の偽装) ではなかった。
  - 根拠: 直した版に、元の版の呼び出しを 1 つずつ戻して比べた (100ms 後に IME を許可し直す処理は止めた)。

    | 足した呼び出し | 前面に出した直後 | 1 回目の半角/全角 | 2 回目の半角/全角 |
    |---|---|---|---|
    | なし (直した版) | open=0 conv=25 | open=1 | open=0 |
    | `show()` | open=0 conv=0 | open=0 | open=0 |
    | `focus_window()` | open=0 conv=25 | open=1 | open=0 |
    | `show()` と `focus_window()` | open=0 conv=0 | open=0 | open=0 |
    | `show()` と `focus_window()` と、IME を許可し直す処理 | open=0 conv=0 | open=0 | open=0 |

  - `show()` のどの処理が IME の関連付けを外すのかまでは、突き止めていない。`show()` の中では、窓の表示の処理と、描画面の大きさの処理がやり直される (`i-slint-core-1.19.1/window.rs:2115-2146`)。
  - 「1 つ目を最小化しておくと起きない」ことは、まだ確かめていない。
- 直し方:
  - Ubuntu 側の修正 (Windows では `show()` も `focus_window()` も呼ばない) で直っていた。
  - 100ms 後に `set_ime_allowed(true)` を呼び直す処理 (`winos::reassert_ime`) は、上の表のとおり効果が無いので取り除いた。
  - コメントを、確かめた原因に合わせて書き直した (`startup.rs` の `raise_window`、`winos.rs` の `raise`)。
- 回帰テスト: 足していない。本物の IME と、2 つのプロセスと、前面の窓の切り替えが要るので、画面なしのテストでは確かめられない。
- 利用者の確認の結果: 未。実機のキーボードで試してほしい。

### W5: 外観と、Windows の窓の部品の色 (システムの設定はダーク)

- 確かめた版: `e980682`。
- 再現したか: しなかった。Ubuntu 側の修正で直っていた。
- 確かめたこと:

  | 外観 | 確かめ方 | タイトルバー | メニューバー | プルダウン |
  |---|---|---|---|---|
  | ライトに強制 | 起動し直す | ライト | ライト | ライト |
  | ダークに強制 | 起動し直す | ダーク | ダーク | ダーク |
  | ダーク → ライト | 実行中に切り替える | ライト | ライト | ライト (入れ子の「外観」も) |
  | ライト → ダーク | 実行中に切り替える | ダーク | ダーク | ダーク |

- 原因: Ubuntu 側の見立てのとおり。起動したときに、HWND ができる前に色を当てていた。プルダウンの色は、アプリの好み (uxtheme の序数 135) を設定しないとライトのままになる。
- 直し方: 追加の変更は無い。uxtheme の序数 133 / 135 / 136 は、`GetProcAddress` で探して、無ければ何もしない作りになっている。この Windows 11 では見つかり、効いた。
- 既知の制限: IME の変換候補の一覧の色は、システムが決める。直さない。
- 利用者の確認の結果: 未。

## 変更したファイルとコミット

- `42fbfaf` Windows でメニューバーの分だけ窓を高くし、前面に出すときに show() を呼ばない (#1)

  | ファイル | 変更 |
  |---|---|
  | `crates/rmemo/src/winos.rs` | `fit_frame_to_menu` とその回帰テストを足した。`sync_client_size` と `reassert_ime` を消した。`raise` のコメントを直した |
  | `crates/rmemo/src/main.rs` | 起動後に `fit_frame_to_menu` を呼ぶ。250ms ごとのタイマーを消した |
  | `crates/rmemo/src/startup.rs` | `reassert_ime` の呼び出しを消した。`raise_window` のコメントを、確かめた原因に直した |
  | `crates/rmemo/Cargo.toml` | windows-sys の feature に `Win32_UI_HiDpi` を足した (`AdjustWindowRectExForDpi`、`GetDpiForWindow` のため) |

- このファイル (`docs/issue/1/WINDOWS-REPORT.md`) を、続くコミットで足した。
- Linux での動きは変えていない。変更はすべて `#[cfg(windows)]` の中か、`winos.rs` にある。Windows 以外の `fit_frame_to_menu` は何もしない。

## 静的確認とテスト (Windows 11)

- `cargo fmt --all -- --check`: 差分なし。
- `cargo clippy --workspace --all-targets -- -D warnings`: 警告なし。
- `cargo test --workspace`:
  - memo-core: 363 件 PASS。
  - rmemo: 175 件 PASS、4 件 ignored。ignored の 4 件は、`#[ignore]` を付けた性能の測定 (`tests.rs` の `perf_10mb_document` と `tests_perf.rs` の 3 件)。
  - 件数が Linux (memo-core 380 件、rmemo 176 件) と違うのは、OS で分けたテストがあるため。rmemo には、Windows だけのテストを 1 件足した。

## 直せなかった点と、README に書くべき既知の制限

- IME の変換候補の一覧の色は、システムの外観に従う。rmemo の外観をシステムと違うものに強制しても、変わらない。
- プルダウンのメニューの色を強制するために、uxtheme の公開されていない関数 (序数 133 / 135 / 136) を使っている。
  - 将来の Windows で無くなったときは、何もしない (システムの外観に従う)。
  - muda の非公開のメッセージ (`MENU_UPDATE_THEME` = 201) にも頼っているので、muda を上げたときは確かめ直す。
- W2 の補正は、femtovg (OpenGL) の描画面がメニューバーを付けたあとに作り直されない、という Slint 側の問題を避けるもの。
  - Slint を上げたときは、`fit_frame_to_menu` を外しても黒い帯が出ないかを確かめるとよい。
  - Slint に報告するなら、「Windows のネイティブのメニューバーと femtovg の組み合わせで、`SetMenu` のあと GL の描画面が古い大きさのまま残る」こと。
- 「1 つ目を最小化しておくと W4 も W2 も起きない」点は、今回は確かめていない。

## 気づいた、ほかの Windows 固有の問題 (直していない)

- session.json の先頭に UTF-8 の BOM があると、壊れたものとして扱われ、`session.json.bak` に退避されて、既定の設定で起動する。
  - Windows PowerShell 5.1 の `Set-Content -Encoding utf8` で書き換えたときに起きた。
  - Windows 11 のメモ帳は BOM を付けずに保存するので、普通は起きない。
  - 手で編集する人のために、読むときに BOM を読み飛ばすとよいかもしれない。元の Python 版がどう扱っていたかは、まだ確かめていない。

## 利用者に実機で確かめてほしいこと

1. W1: ライトとダークで、MS-IME で変換したとき、候補の一覧が入力中の文字を隠さないこと。文節が見分けやすいこと。
2. W2: 起動した直後に、メニューバーとタブの帯の間にすき間が無いこと。クリックした位置に、カーソルが動くこと。起動と終了をくり返しても、窓が縮まないこと。
3. W3: 名前を付けて保存の種類が「テキスト ファイル (*.txt)」と「すべてのファイル (*.*)」であること。
4. W4: 1 つ目を最小化しない状態で、2 つ目をファイル名付きで起動したあと、1 つ目で半角/全角を押して、日本語入力に切り替えられること。
5. W5: ライトとダークを強制して起動し直したとき、および実行中に切り替えたときに、タイトルバー、メニューバー、プルダウンの色が外観に合うこと。
