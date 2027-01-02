# CLAUDE.md

rmemo (リポジトリと crate の名前。実行ファイルと画面に出る名前は xmemo) は、Python 製のテキストエディタ memo (cbtks/memo) を Rust と Slint で作り直したもの。Ubuntu (Wayland) と Windows 11 で動く。利用者向けの説明は `README.md`。設計の経緯と、元の版との違いの記録は `docs/issue/1/PLANS.md` (進捗ログ) と `docs/issue/1/WINDOWS-REPORT.md`。リモートのファイル (remote-ssh) は `docs/issue/2/PLANS.md`、引数で開く `/ssh:...` は `docs/issue/28/PLANS.md`。Windows の配布物 (アイコン、Microsoft Store 向けの MSIX) と名前の変更は `docs/issue/12/PLANS.md`。

## コマンド

- ビルド: `cargo build --workspace`。リリース用は `cargo build --release`。
- 実行: `make run` (`cargo run -p rmemo --`)。
- テストの全件: `make test` (`cargo test --workspace`)。画面は開かない (後述)。
- テストの部分実行: `cargo test -p memo-core <テスト名の一部>`。
- 静的確認: `make lint` (`cargo fmt --all --check` と `cargo clippy --workspace --all-targets -- -D warnings`)。コミットの前に通す。
- 速さを測るテスト (`#[ignore]`): `cargo test --release -p rmemo -- --ignored --nocapture --test-threads=1 perf_`。10 MB の文書などで測る。リモートの読み書きだけなら、`perf_remote` (19 MB。ループバックのサーバー)。
- `testkit` (同じプロセスの中で動く SSH / SFTP のサーバー。`SftpEnv`) を使う memo-core のテスト: `cargo test -p memo-core --features testkit`。rmemo の dev-dependency は常に有効にしている。RSA の鍵を作るので、デバッグビルドでは数秒から十数秒かかる。
- 導入と削除: `make install` / `make uninstall`。sudo は使わない。`PREFIX` の既定は `~/.local`。試すときは `PREFIX=/tmp/xxx` を渡す。
- Ubuntu のビルドに要るパッケージは `.github/workflows/ci.yml` の apt の行が正 (`libfreetype-dev` を含む)。
- Windows 向けの確認 (Linux 上): `rustup target add x86_64-pc-windows-gnu` のあと、`cargo check --workspace --all-targets --target x86_64-pc-windows-gnu` と `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。ring が C のコードを含むので、mingw のコンパイラ (Ubuntu は `gcc-mingw-w64-x86-64`) も要る。`crates/rmemo/build.rs` は、ターゲットが Windows のとき (`CARGO_CFG_TARGET_OS`) に `embed-resource` で exe のリソース (アイコンと版の情報) を作るので、check と clippy でも mingw の `windres` (`x86_64-w64-mingw32-windres`。Ubuntu では `gcc-mingw-w64-x86-64` と一緒に入る binutils にある) が要る。別のものを使うときは環境変数 `RC_x86_64-pc-windows-gnu` か `RC` で指定する。見つからなければビルドが失敗する (`manifest_required`)。実行は CI と実機でしか確かめられない。
- MSIX の作成 (Windows): `powershell -ExecutionPolicy Bypass -File packaging\msix\package.ps1`。`target\dist\xmemo_<版>.0_x64.msix` (署名なし。Store が署名する) ができる。`-Run` を付けると、`.msix` は作らず、パッケージとして登録して起動する (開発者モードが要る。証明書と管理者権限は要らない)。外すコマンドは `package.ps1` の先頭のコメント (`winapp unregister --manifest target\msix\Package.appxmanifest --output-appx-directory target\msix\AppX`)。winapp CLI 0.8.0 (`winget install --id Microsoft.WinAppCli -e`) と cargo-about 0.9.3 (`cargo install cargo-about --version 0.9.3 --locked --features cli`) が要る。CI (`msix` のジョブ) も同じ版に固定している。winapp は初回に NuGet から `Microsoft.Windows.SDK.BuildTools` を取得する。`package.ps1` は環境変数 `WINAPP_CLI_TELEMETRY_OPTOUT=1` を設定する。
- アイコンの作り直し: `crates/rmemo/assets/icons/xmemo.svg` を変えたら、`RMEMO_UPDATE_ICONS=1 cargo test -p rmemo ico_matches` (PowerShell は `$env:RMEMO_UPDATE_ICONS=1; cargo test -p rmemo ico_matches; Remove-Item Env:RMEMO_UPDATE_ICONS`) で PNG 6 つと `xmemo.ico` を作り直す。`ico_header` と同時に動かさない (書きかけの PNG を読むことがある)。MSIX の画像 (`packaging/msix/Assets/`) の作り直しは、`Package.appxmanifest` の先頭のコメント。
- Windows の開発機には `make` が無いことがある。そのときは `Makefile` の中の cargo コマンドを直接実行する。

## 実際のデータに触れない

- データの場所は `~/.xmemo` (Windows は `%APPDATA%\xmemo`)。名前を変える前の古い場所 `~/.rmemo` (Windows は `%APPDATA%\rmemo`) と、Python 版の `~/.memo` もある。テストでも手動の確認でも、これらに触れない。
- テストは `RMEMO_DIR` (または `osdep::Env` の `with("RMEMO_DIR", ...)`) を一時ディレクトリに向ける。`~/.xmemo` や古い `~/.rmemo` を読み書きするテストを書かない。`error.log` への書き込みはテスト中は無効 (`cfg(not(test))`)。
- 手動で試すときも `RMEMO_DIR=$(mktemp -d) cargo run -p rmemo --` のように隔離する。二重起動の防止は `RMEMO_SINGLE_INSTANCE=0` で切れる。
- パッケージ版 (MSIX) のデータは `%LOCALAPPDATA%\Packages\cbtks.xmemo_z197jy3cq298p\LocalCache\{Roaming,Local}\xmemo`。`package.ps1 -Run` の登録を外すと、ここ (無名メモを含む) が消える。Store から入れた xmemo と同じ ID なので、Store 版を使っている PC で `-Run` を試して外すと、Store 版のデータも消える。そういう PC では `-Run` を使う前に利用者に確かめる。
- リモートのテストは `~/.ssh` と本物の ssh-agent に触れない。`Env` の `home` を一時ディレクトリにし、`SSH_AUTH_SOCK` を持たせず、`RemoteOptions.use_agent = false` にする。接続先は `memo-core` の `testkit` のサーバー (ループバック) だけ。手動でリモートを試すときも、利用者の了承が無ければ、一時ディレクトリを `HOME` にする。
- 環境変数: `RMEMO_DIR` (データの場所)、`RMEMO_SINGLE_INSTANCE`、`RMEMO_DEBUG=1` (キーの記録を `error.log` に書く)、`RMEMO_UPDATE_ICONS=1` (テストでアイコンを作り直す)。
- 標準入力を待つコマンド (`cat` や対話シェル) を残さない。

## 流儀

- コミットメッセージは日本語。1 行目は要約で、末尾に `(#1)` のように issue 番号を付ける。2 行目は空行にして、3 行目以降に必要なら詳細を書く。例: `キーマップの状態機械を移植 (#1)`
- PR 本文は次の順: `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #<番号>`
- 利用者向けのドキュメントは `README.md`、開発の手順は `CLAUDE.md`。
- 元の memo の動き、表示する文言、メッセージに合わせる。違いは意図したものだけにし、`PLANS.md` の進捗ログと `README.md` の「元の memo との違い」に残す。
- 動きの OS 差は、新しく作る文書の改行 (Ubuntu は LF、Windows は CRLF) だけ。そのほかは両方の OS で同じにする。例外: ウィンドウの位置は、Wayland ではアプリから扱えないので、Windows と X11 だけで保存して戻す (#16。Wayland は大きさだけ)。OS ごとの値 (データの場所、既定のフォント、パッケージ版 (MSIX) の場所) は `memo-core::osdep` に集める。`Os` と `Env` を引数に取る形にして、どちらの OS の動きも Linux 上でテストする。
- キーの処理は `memo-core::keymap` だけで行う。メニューにアクセラレータを登録しない (キーはラベルに併記するだけ)。キーを足したら、`README.md` のキー表も直す (`keymap::tests::readme_key_tables_match_keymap` が、README の表と `EMACS_BINDINGS` / `WINDOWS_BINDINGS` の一致を確かめる)。
- ロジックは GUI に依存しない `memo-core` に置き、画面なしでテストする。`rmemo` は、状態を Slint に映して、入力を `memo-core` に渡す層にする。
- CI (`.github/workflows/ci.yml`): ubuntu-latest と windows-latest で fmt、clippy、test、release build を行う。ubuntu では `make install` / `uninstall` (アイコンを含む) も確かめる。windows-latest のジョブ `msix` は、winapp CLI と cargo-about を固定の版で入れて `package.ps1` を実行し、`.msix` を成果物 (14 日) として残す。アクションはコミットの SHA で固定する。このリポジトリは SHA-256 のオブジェクト形式なので、`actions/checkout` は使えず、`git init --object-format=sha256` と `git fetch` で取得する。Windows で clone するには Git for Windows 2.42 以降が要る。
- `russh` (`=0.66.1`、暗号は ring) と `russh-sftp` (`=4.0.0`) も `=` で固定する。上げるときは、API の変更と、`remote::is_dead` が russh-sftp のエラーの文言に頼っていることを確かめる。クライアントとテスト用サーバーの両方で `nodelay: true` にしている (外すと 1 回の操作が約 43ms 遅くなる)。
- 名前: 実行ファイル、窓の見出し、About、データの場所、Store の表示名は `xmemo`。リポジトリ、crate (`rmemo`、`memo-core`)、環境変数 `RMEMO_*`、アプリ ID `io.github.cbtks.Rmemo` (`.desktop` のファイル名と `StartupWMClass`)、内部だけの名前 (パイプ、ソケット、一時ディレクトリの接頭辞 `rmemo-preview-`、ログの `[rmemo]`) は `rmemo` のまま。
- MSIX のマニフェスト (`packaging/msix/Package.appxmanifest`) の `Identity` の `Name` (`cbtks.xmemo`) と `Publisher` (`CN=CE95FEA2-A640-47C9-94B3-E9834CF9B6B8`)、`PublisherDisplayName` (`cbtks`) は、Partner Center の製品 ID と一致させ、変えない (変えると Store に出せない)。`Application` の `Id` (`cbtks.xmemo`) も、公開の後は変えない。`Name` を変えざるを得ないときは、`osdep` の `OWN_FAMILY_PREFIX` (`cbtks.xmemo_`) も揃える (揃えないと、パッケージ版の場所を使わなくなる)。
- Store に出す版は、出すたびに上げる。手順: ワークスペースの `Cargo.toml` の `version` (3 つの数字。最初は 1 以上) を上げ、マニフェストの `Version` も同じ版に `.0` を足した値に合わせ、`package.ps1` で `.msix` を作り、`packaging/msix/STORE.md` の「提出の手順」で出す。`package.ps1` は `cargo metadata` の版に `.0` を足して、マニフェストの `Version` を書き換えてから包む。MSIX の最後の数字 (Revision) は 0 (Store の要件)。
- MSVC の exe には Visual C++ のランタイムを含める (`.cargo/config.toml` の `crt-static`)。環境変数 `RUSTFLAGS` があると `.cargo/config.toml` の `rustflags` が効かないので、含まれない。`package.ps1` は、`VCRUNTIME*.dll` を要求する exe を包まずに止まる。
- 依存ライブラリを足すか上げたら、`package.ps1` を通して、MSIX に入れるライセンスの一覧 (`target\msix\layout\THIRD-PARTY-NOTICES.txt`) を確かめる。使ってよいライセンスは `packaging/msix/about.toml` の `accepted` だけで、無いものが増えると失敗する。条件を読んで、配ってよいものだけを足す。`<copyright holders>` のままの項目は、`about.hbs` に著作権者を書く。
- 保存するもの、通信先、外部に渡すものを変えたら、`PRIVACY.md` (日本語と英語) も直す。Store の掲載文と提出の手順は `packaging/msix/STORE.md`。機能を変えたら、こちらも見直す。
- Slint は `Cargo.toml` で `=1.19.1` に固定し、`i-slint-backend-testing` も同じ版にそろえる。`unstable-winit-030` の API (CapsLock を Ctrl にする処理と、変換中の文字の受け取り、`winit_hook.rs`。ウィンドウの位置の復元の `CustomApplicationHandler` と `BackendSelector`、`placement.rs`) に頼っているので、上げるときは確かめ直す。Windows では `winos::fit_frame_to_menu` (femtovg とネイティブのメニューバーの組み合わせの回避) も確かめる。

## crate の構成

ワークスペースは 2 つの crate。

### `crates/memo-core` (GUI に依存しない。Slint を使わない)

| モジュール | 内容 |
|---|---|
| `keymap` | キーの正規化、キー表 (Emacs / Windows)、C-x と ESC の状態機械、ヘルプの文面 |
| `search` | smart case の検索、インクリメンタルサーチ、置換 |
| `textio` | UTF-8 / CP932、改行、BOM、原子的な保存、外部変更の検知 (DiskStamp) |
| `storage` | データの場所の下のファイル、無名メモの名前、`session.json` (`window_position` を含む) |
| `placement` | ウィンドウの位置とディスプレイの構成 (`WindowPosition`、`Display`)。保存した位置を戻してよいかの判定 (`restore`。構成が違う、上端が画面の外なら捨てる) |
| `osdep` | OS ごとの違い (データの場所、`mermaid.min.js` の場所、プレビューの置き場所、既定のフォント、既定の改行、URL を開く、関連付けられたアプリを調べて開く)。Windows で自分のパッケージ (MSIX。ファミリ名が `cbtks.xmemo_` で始まる) として動くときは、`Env::from_process()` がファミリ名を取り、場所を `%LOCALAPPDATA%\Packages\<ファミリ名>\LocalCache\{Roaming,Local}\xmemo` の下にする (AppData への書き込みの振り替え先と同じ実在のパス。ブラウザなど外部のアプリに渡せる)。`RMEMO_DIR` はデータの場所にだけ効き、パッケージより優先。`is_redirected` は、保存した先が `LocalCache` に振り替えられたかを判定する (`fileops` が保存の後にステータスバーで知らせる)。`association` は関連付けられたアプリ (なし、xmemo 自身、ほかのアプリ、分からない) を調べ、`open_associated` が開く。`is_dangerous` は OS による危険の判定 (Windows は `AssocIsDangerous` と `PATHEXT`、Linux は実行の権限)。`external_path` は、振り替えられたファイルの実在のパスを返す。`invalid_vars` は、xmemo が使う環境変数のうち値が Unicode でないものを返す (対象は `COMMON_VARS`、`WINDOWS_VARS`、`LINUX_VARS`。環境変数を新しく読むようにしたら、ここと README の一覧に足す) |
| `theme` | 外観の正規化と配色の表 |
| `preview` | M-p で開くファイルの種類の判定 (`preview_kind`。開かない拡張子は `BLOCKED_EXTENSIONS`。変えたら README の一覧も直す) と、一時ファイルの名前。Markdown から HTML を作る (comrak。行番号、Mermaid、CSP)。大きな図を窓の幅まで広げる CSS と、描画と拡大表示の script (`MERMAID_CSS`、`MERMAID_JS`) は rviewer (cbtks/rviewer) の `preview.rs` から写して直したもの。図のある文書にだけ入れ、head の `<script>` は 2 つ (mermaid.js と `MERMAID_JS`) のまま |
| `editor` (`editor/`) | 文書のモデル (ropey の本文、カーソル、マーク、undo のまとまり、kill-line の追記) と編集コマンド |
| `layout` | 折り返し (UAX#14 と禁則処理)、表示行単位の移動とスクロール |
| `selection` | 単語と行の選択 |
| `tabstrip` | タブの帯のレイアウト (◀ ▶ ▼) |
| `instance` | 二重起動の防止 (Linux はソケット、Windows は名前付きパイプ。JSON と認証)。開くものは `OpenTarget` で受け渡す。`/ssh:` で始まるローカルのパスは `/./ssh:...` にして送る |
| `location` | リモートの場所 (`RemoteLocation`、`DocPath`)。`/ssh:` の表記の解析と整形。引数で渡された開くもの (`OpenTarget`。ローカル、リモート、誤った表記) |
| `sshconfig` | `~/.ssh/config` の解析 (自前。`russh-config` は使わない) |
| `remote` | SFTP。`mod` (接続のプール、`RemoteManager`)、`auth` (認証)、`connect` (ProxyJump)、`hostkey` (known_hosts)、`fs` (読み書き、原子的な保存)、`worker` (ワーカースレッド 1 本の実行器)、`testkit` (試験用のサーバー。feature `testkit`) |
| `localfs` | ローカルのファイルの一覧と、ダイアログ用の補助 |
| `filedialog` | ファイルのダイアログのモデル (ローカルとリモートのタブ。GUI に依存しない) |

### `crates/rmemo` (Slint の UI と実行ファイル `xmemo`)

| ファイル | 内容 |
|---|---|
| `ui/*.slint` | ウィンドウ、タブの帯、編集領域、ダイアログ、フォントの選択、ヘルプと About |
| `main.rs`, `startup.rs` | 起動、二重起動の受け口、引数のファイルと場所を開く処理、ウィンドウを前面に出す処理 |
| `startup_error.rs` | xmemo が使う環境変数の値が正しくないとき、`main` の最初にダイアログ (`StartupErrorWindow`) で示し、終了コード 1 で終わる。`error.log` には書かない |
| `app.rs` | 画面の状態、キーの振り分け、コマンドの実行 |
| `keys.rs`, `winit_hook.rs` | Slint / winit のキーイベントを `KeyInput` に変える。CapsLock を Ctrl にする処理と、IME の変換中の文字 |
| `view.rs`, `metrics.rs` | 編集領域の描画のモデル、文字の幅の測定 |
| `mouse.rs`, `clipboard.rs` | マウス操作、クリップボード (arboard。Windows は CRLF に変える) |
| `fileops.rs`, `dialogs.rs` | ファイル操作と確認、秘密の入力のダイアログ (`Dialogs` trait。テストは `FakeDialogs`) |
| `remote_ui.rs` | リモートの操作の結線 (実行器、30ms のタイマー、認証とホスト鍵の確認、C-g での取り消し、未読み込みのタブの読み込み) |
| `filedialog.rs`, `ui/filedialog.slint` | ファイルのダイアログ (自前。OS 標準のダイアログは使わない) |
| `session.rs`, `tabs.rs` | セッションの保存と復元、自動保存、タブの帯。最大化、最小化、全画面のときは、大きさと位置の前の値を残す |
| `placement.rs` | ウィンドウの位置。winit の `resumed` (窓を作る直前) で保存した位置を渡す `Restorer` (`main.rs` が `MainWindow::new` の前に `BackendSelector` で登録する。失敗したら位置を戻さずに起動)。終了時の窓の状態を取る `end_state` (`Services.end_state`。テストで差し替える)。Wayland では何もしない |
| `isearch_ui.rs`, `preview_ui.rs`, `fontdlg.rs`, `help.rs`, `menu.rs` | 検索と置換の UI、プレビュー (Markdown はブラウザ、そのほかは関連付けられたアプリで開く。未保存の確認と一時ファイル)、フォントの選択、ヘルプと About、メニュー |
| `winos.rs` | Windows 専用の仕上げ (前面に出す、配色、メニューバーの分の窓の高さ)。windows-sys を使う |
| `errlog.rs` | `error.log` への記録 |
| `build.rs` | Slint のコンパイル。ターゲットが Windows のときは、`embed-resource` で exe にアイコン (`xmemo.ico`) とバージョンの情報を埋め込む (`.rc` は `OUT_DIR` に ASCII だけで作る) |
| `icon_file.rs` | `assets/icons/` の PNG 6 つと `xmemo.ico` を `xmemo.svg` から作り (`RMEMO_UPDATE_ICONS=1` のときだけ)、検証する (テスト専用。rviewer から写した) |
| `assets/icons/` | アプリのアイコン (`xmemo.svg`、`xmemo-{16,32,48,64,128,256}.png`、`xmemo.ico`)。窓のアイコンは `xmemo-256.png`。`make install` が hicolor に `io.github.cbtks.Rmemo` の名前で入れる |
| `tests*.rs` | `i-slint-backend-testing` による画面なしの結合テスト (`tests_remote.rs` はリモート、`tests_filedialog.rs` はファイルのダイアログ、`tests_preview.rs` は関連付けられたアプリで開くプレビュー、`tests_perf.rs` は `#[ignore]` の速さの測定) |

## テスト

- `memo-core` の単体テストは、元の memo の pytest の表形式のテストを移したもの。
- `rmemo` の結合テストは、`i-slint-backend-testing` でウィンドウを開かずに動かす。ファイルダイアログと確認は `FakeDialogs` に差し替え、データの場所は一時ディレクトリにする。本物の IME、クリップボード、前面に出す処理は、画面なしでは確かめられない。手で確かめる。
- Windows だけのテストは `#[cfg(windows)]`。unix のパーミッションのテストは `#[cfg(unix)]`。

## `packaging/msix`

Microsoft Store 向けの MSIX (x64、署名なし。署名は Store が行う)。rviewer (cbtks/rviewer) の同じフォルダーを写して、xmemo 用に直したもの。`target/msix/` と `target/dist/` は作業用で、コミットしない。

| ファイル | 内容 |
|---|---|
| `Package.appxmanifest` | マニフェスト。製品 ID、`MinVersion` (Windows 11、`10.0.22000.0`)、「プログラムから開く」の関連付け (`.txt` `.md` `.markdown` `.log`。既定のアプリは変えない)、`xmemo` コマンドで起動するための実行エイリアス (`uap5` の `windows.appExecutionAlias`、`xmemo.exe`)、capability (`internetClient` と `runFullTrust`)。言語は、画面に合わせて `ja-JP` だけ。画像の作り方は先頭のコメント |
| `Assets/` | `xmemo.svg` から winapp CLI 0.8.0 (`winapp manifest update-assets`) で作った画像 |
| `about.toml`, `about.hbs` | 依存ライブラリのライセンスの一覧 (`THIRD-PARTY-NOTICES.txt`) を作る cargo-about の設定とひな形 |
| `package.ps1` | リリース ビルド (`x86_64-pc-windows-msvc`)、レイアウト (`xmemo.exe`、`LICENSE`、`THIRD-PARTY-NOTICES.txt`、`COPYRIGHT-library.html`、画像) の作成、MSIX の作成 (`-Run` で登録と起動)。Windows PowerShell 5.1 で読めるよう、BOM 付きの UTF-8 で保存する |
| `STORE.md` | Store の掲載文 (日本語と英語)、`runFullTrust` の理由、審査担当者向けの注記、スクリーンショットの撮り方、提出の手順の控え |

パッケージ版では、AppData の直下への保存などが `LocalCache` に振り替えられる (測った結果は `docs/issue/12/PLANS.md` の方式 C)。保存の方法は変えず、保存の後に `canonicalize` で検出して知らせる。振り替えを止める capability (`unvirtualizedResources`) は、認定に落ちるおそれが大きいので使わない。

## `third_party/crossfont`

crossfont 0.9.0 (Apache-2.0) をコピーして、`[patch.crates-io]` で差し替えている。理由: Wayland (GNOME) では winit が sctk-adwaita で窓の枠を自分で描くが、`ab_glyph` は無い文字を別のフォントで補わないので、日本語の窓の見出しが化ける。feature `wayland-csd-adwaita-crossfont` (Linux だけ) で crossfont を使いたいが、sctk-adwaita 0.10 が求める crossfont 0.8 は `fontconfig-sys` 5 に依存し、Slint の fontique は `fontconfig-sys` 6 に依存する。両方が `links = "fontconfig"` を持つので同時には使えない。winit が crossfont 0.9 に対応したら、`third_party/` と `[patch.crates-io]` を外す。
