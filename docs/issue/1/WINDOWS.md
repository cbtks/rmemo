# Windows 11 での調査の指示書 (issue #1, S20)

この文書は、Windows 11 で動く Claude Code への指示書です。Ubuntu 側の Claude Code が書きました。
Ubuntu 側では Windows で実行できないため、ソースを読んだ推測で直した部分があります。
この文書の作業は、それを実機で確かめ、直っていない不具合の原因を突き止めて直すことです。

## 1. 最初に読むもの

- `docs/issue/1/PLANS.md`
  - 「方式」「仕様」「プロジェクトの流儀」の節。
  - 進捗ログのうち、S3、S11、S14、S15、S20 の項目。S20 の 1 回目の項目に、利用者の報告 (W1〜W5) がある。
- `crates/rmemo/src/winos.rs`
  - Windows 専用の処理。窓を前面に出す処理と、タイトルバーの色。
- `crates/rmemo/src/startup.rs`
  - 二重起動のときに、窓を前面に出す処理。
- `crates/rmemo/src/winit_hook.rs`
  - winit のイベントを横取りする処理。IME の変換中の文字列と、CapsLock を扱う。
- `crates/rmemo/ui/main.slint`、`crates/rmemo/ui/editorview.slint`
  - メニューバー、タブの帯、編集領域、IME のための見えない TextInput。
- 依存の版: Slint 1.19.1 (feature `unstable-winit-030`)、winit 0.30.13、windows-sys 0.61。
  - ソースは `%USERPROFILE%\.cargo\registry\src\` の下にある。

## 2. 準備

```powershell
git clone -b feature/issue1-rust-port https://github.com/cbtks/rmemo.git
cd rmemo
git switch -c fix/issue1-windows
cargo build --release
cargo test --workspace
```

- 試すときは、必ず `RMEMO_DIR` を一時フォルダに向ける。利用者の普段の `%APPDATA%\rmemo` を汚さないため。
  ```powershell
  $env:RMEMO_DIR = "$env:TEMP\rmemo-try"
  .\target\release\rmemo.exe
  ```
- 二重起動を試すときは、同じ `RMEMO_DIR` のまま、2 つ目を起動する。
- `RMEMO_DEBUG=1` を付けると、キー入力が `<RMEMO_DIR>\error.log` に記録される。
  - 調べるための記録を一時的に足すときも、`errlog::write` (`crates/rmemo/src/errlog.rs`) で、このファイルに書くとよい。`windows_subsystem = "windows"` なので、標準エラー出力は見えない。
  - 足した記録は、調べ終わったら消す。

## 3. 調べてほしい不具合 (W1〜W5)

利用者が Windows 11 (システムの外観はダーク) で、`019df65` の版を試して報告したもの。
Ubuntu 側では、ソースを読んだうえで直した版を、`feature/issue1-rust-port` に push してある。
まずその版で、それぞれが直っているかを確かめる。

- **W1: MS-IME**
  - 変換候補の一覧が、入力中の文字を覆って隠す。
  - 文節は見分けられるが、ダークのときは見づらい。
  - 仕組み: rmemo は、変換中の文字を自分で描く。キャレットの位置に見えない `TextInput` を置き、Slint がその位置を winit の `set_ime_cursor_area` に渡す。
  - 疑い: 渡している箱の位置か高さが違う。
- **W2: クリックした位置が下にずれる**
  - 実際より下の位置をクリックしたように動く。
  - メニューバーとタブの帯の間に、1 行分のすき間が空く。外観を切り替えると、直ることがある。
  - Windows では、Slint の `MenuBar` が Windows 本来のメニューになる。
  - 疑い: メニューの高さを、レイアウトとクライアント領域の両方で差し引いている。または、メニューを付けたあとに窓の大きさが伝わっていない。
- **W3: 名前を付けて保存のファイルの種類**
  - 「All Files」しか出ない。
  - 元の Windows 版 (`https://github.com/cbtks/memo` の `windows` ブランチ、`memo/tkui/`) と同じ種類を出したい。
- **W4: 二重起動のあと、日本語入力に切り替えられなくなる**
  - 2 つ目の rmemo をファイル名付きで起動すると、1 つ目でそのファイルが開く。これは期待どおり。
  - しかしそのあと、1 つ目の rmemo で、IME を日本語入力に切り替えられなくなる。
  - 1 つ目を最小化しておくと、W4 も W2 も起きない。
  - 疑い: `winos::raise` (最前面に固定する切り替えと `SetForegroundWindow`) が、winit の知らないところで、フォーカスや IME の状態を乱している。
- **W5: 外観と Windows の窓の部品の色** (システムの設定はダーク)
  - ライトに強制した場合:
    - 起動し直すと、タイトルバーが黒い。実行中にダークからライトに切り替えた直後は、正しい。
    - メニューバー、プルダウンのメニュー、IME の変換候補もダークになる。
  - ダークに強制した場合: タイトルバーとメニューバーは正しいが、プルダウンのメニューがダークにならない。
  - IME の変換候補の色はシステムが決めるので、直さなくてよい。既知の制限とする。
  - プルダウンのメニューの色を強制するには、公開されていない API (uxtheme の序数 135 `SetPreferredAppMode`、136 `FlushMenuThemes`) が要るかもしれない。
    - 使うなら、`GetProcAddress` で探し、無いときは何もしない作りにする。
    - 危ないと判断したら、既知の制限として報告するだけでよい。

### Ubuntu 側で入れた修正 (ソースを読んだ推測による。実機では確かめていない)

| | 原因の見立て | 直し方 | 確信度 |
|---|---|---|---|
| W1 | 見えない `TextInput` のキャレットの幅が 0px で、IME に渡す除外の矩形が空になる。そのため MS-IME が矩形を無視する。 | `text-cursor-width: 2px`。ダークの変換中の色と、今の文節の色 (`clause_bg`) を見直した。 | 中 |
| W2 | ネイティブのメニューで、クライアント領域が縮む。それと、Slint が持っている窓の大きさがずれる。根本の原因は確定していない。 | 対症の補正として `winos::sync_client_size` を入れた。250ms ごとに実際の大きさと比べ、ずれていれば `WM_SIZE` を送る。補正したときは `error.log` に書く。Windows では `show()` を呼び直さない。 | 低〜中 |
| W3 | rfd にファイルの種類を渡していなかった。 | 元の版と同じ 2 種類にした。保存は「テキスト」が先、開くは「すべて」が先。 | 高 |
| W4 | winit の `focus_window` が、Alt キーを押して離したことにして前面に出す。それでメニューの操作モードに入るためと見ている。 | Windows では `focus_window` も `show()` も呼ばない。`SW_RESTORE` (最小化のときだけ) と `SetForegroundWindow` を呼び、100ms 後に `set_ime_allowed(true)` を呼び直す。 | 中 |
| W5 | 起動したとき、HWND ができる前に色を当てていた。メニューバーは Slint が、システムの配色に固定していた。 | HWND ができるのを待ってから当てる。uxtheme の序数 133 / 135 / 136 を使う。muda の非公開のメッセージ `MENU_UPDATE_THEME` (201) を使う。 | タイトルバーは高。ポップアップは中。メニューバーは中〜低 |

特に W2 の補正 (250ms ごとに確かめるやり方) は、その場しのぎです。実機で根本の原因が分かったら、置き換えてください。

## 4. 進め方

1. W1〜W5 のそれぞれを、実機で再現するか確かめる。
2. 直っていないものは、原因を突き止める。
   - 推測で直さず、記録やスクリーンショットで確かめる。
   - スクリーンショットは、利用者に貼ってもらえる。
3. 直したら、回帰テストを足せるものは足す。
   - 画面なしのテスト: `i-slint-backend-testing`。例は `crates/rmemo/src/tests*.rs`。
4. 次がすべて通ることを確かめる。
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
5. 利用者に、直した点を実機で試してもらう。

## 5. 守ること

- 作業するのは `fix/issue1-windows` ブランチだけ。`feature/issue1-rust-port` に直接コミットや push はしない。
  - 取り込みは、Ubuntu 側で行う。
- push は、利用者の承認を得てから行う。
- このリポジトリは SHA-256 のオブジェクト形式。Git for Windows は 2.42 以降を使う。
- Linux の動きを変えない。Windows だけの処理は、`#[cfg(windows)]` か `winos.rs` に置く。
  - Ubuntu では、利用者がすでに受け入れ確認を済ませている。
- コミットの書式は、PLANS.md の「プロジェクトの流儀」に従う。メッセージは日本語で、末尾に ` (#1)` を付ける。
- `docs/issue/1/PLANS.md` は直さない。記録は報告に書く (Ubuntu 側で PLANS.md に移す)。
- テストや試しの実行で、本物の `%APPDATA%\rmemo` に書かない。

## 6. 報告の形式

作業の終わりに、次を `docs/issue/1/WINDOWS-REPORT.md` に書いてコミットする。利用者はこれを Ubuntu 側に渡す。

- W1〜W5 のそれぞれについて:
  - 確かめた版 (コミット)
  - 再現したか
  - 原因と、その根拠 (ソースの場所、記録)
  - 直し方
  - 利用者の確認の結果
- 変更したファイルとコミットの一覧。
- `cargo fmt`、`clippy`、`cargo test` の結果 (件数)。
- 直せなかった点と、その理由。既知の制限として README に書くべきこと。
- 気づいた、ほかの Windows 固有の問題 (直していなければ、その旨)。
