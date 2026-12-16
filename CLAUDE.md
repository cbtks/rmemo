# CLAUDE.md

rmemo (リポジトリと crate の名前。実行ファイルと画面に出る名前は xmemo) は、Python 製のテキストエディタ memo (cbtks/memo) を Rust と Slint で作り直したもの。Ubuntu (Wayland) と Windows 11 で動く。利用者向けの説明は `README.md`。設計の経緯と、元の版との違いの記録は `docs/issue/1/PLANS.md` (進捗ログ) と `docs/issue/1/WINDOWS-REPORT.md`。リモートのファイル (remote-ssh) は `docs/issue/2/PLANS.md`。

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
- Windows 向けの確認 (Linux 上): `rustup target add x86_64-pc-windows-gnu` のあと、`cargo check --workspace --all-targets --target x86_64-pc-windows-gnu` と `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。ring が C のコードを含むので、mingw のコンパイラ (Ubuntu は `gcc-mingw-w64-x86-64`) も要る。実行は CI と実機でしか確かめられない。

## 実際のデータに触れない

- データの場所は `~/.xmemo` (Windows は `%APPDATA%\xmemo`)。名前を変える前の古い場所 `~/.rmemo` (Windows は `%APPDATA%\rmemo`) と、Python 版の `~/.memo` もある。テストでも手動の確認でも、これらに触れない。
- テストは `RMEMO_DIR` (または `osdep::Env` の `with("RMEMO_DIR", ...)`) を一時ディレクトリに向ける。`~/.xmemo` や古い `~/.rmemo` を読み書きするテストを書かない。`error.log` への書き込みはテスト中は無効 (`cfg(not(test))`)。
- 手動で試すときも `RMEMO_DIR=$(mktemp -d) cargo run -p rmemo --` のように隔離する。二重起動の防止は `RMEMO_SINGLE_INSTANCE=0` で切れる。
- リモートのテストは `~/.ssh` と本物の ssh-agent に触れない。`Env` の `home` を一時ディレクトリにし、`SSH_AUTH_SOCK` を持たせず、`RemoteOptions.use_agent = false` にする。接続先は `memo-core` の `testkit` のサーバー (ループバック) だけ。手動でリモートを試すときも、利用者の了承が無ければ、一時ディレクトリを `HOME` にする。
- 環境変数: `RMEMO_DIR` (データの場所)、`RMEMO_SINGLE_INSTANCE`、`RMEMO_DEBUG=1` (キーの記録を `error.log` に書く)。
- 標準入力を待つコマンド (`cat` や対話シェル) を残さない。

## 流儀

- コミットメッセージは日本語。1 行目は要約で、末尾に `(#1)` のように issue 番号を付ける。2 行目は空行にして、3 行目以降に必要なら詳細を書く。例: `キーマップの状態機械を移植 (#1)`
- PR 本文は次の順: `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #<番号>`
- 利用者向けのドキュメントは `README.md`、開発の手順は `CLAUDE.md`。
- 元の memo の動き、表示する文言、メッセージに合わせる。違いは意図したものだけにし、`PLANS.md` の進捗ログと `README.md` の「元の memo との違い」に残す。
- 動きの OS 差は、新しく作る文書の改行 (Ubuntu は LF、Windows は CRLF) だけ。そのほかは両方の OS で同じにする。OS ごとの値 (データの場所、既定のフォント) は `memo-core::osdep` に集める。`Os` と `Env` を引数に取る形にして、どちらの OS の動きも Linux 上でテストする。
- キーの処理は `memo-core::keymap` だけで行う。メニューにアクセラレータを登録しない (キーはラベルに併記するだけ)。キーを足したら、`README.md` のキー表も直す (`keymap::tests::readme_key_tables_match_keymap` が、README の表と `EMACS_BINDINGS` / `WINDOWS_BINDINGS` の一致を確かめる)。
- ロジックは GUI に依存しない `memo-core` に置き、画面なしでテストする。`rmemo` は、状態を Slint に映して、入力を `memo-core` に渡す層にする。
- CI (`.github/workflows/ci.yml`): ubuntu-latest と windows-latest で fmt、clippy、test、release build を行う。このリポジトリは SHA-256 のオブジェクト形式なので、`actions/checkout` は使えず、`git init --object-format=sha256` と `git fetch` で取得する。Windows で clone するには Git for Windows 2.42 以降が要る。
- `russh` (`=0.66.1`、暗号は ring) と `russh-sftp` (`=4.0.0`) も `=` で固定する。上げるときは、API の変更と、`remote::is_dead` が russh-sftp のエラーの文言に頼っていることを確かめる。クライアントとテスト用サーバーの両方で `nodelay: true` にしている (外すと 1 回の操作が約 43ms 遅くなる)。
- Slint は `Cargo.toml` で `=1.19.1` に固定し、`i-slint-backend-testing` も同じ版にそろえる。`unstable-winit-030` の API (CapsLock を Ctrl にする処理と、変換中の文字の受け取り、`winit_hook.rs`) に頼っているので、上げるときは確かめ直す。Windows では `winos::fit_frame_to_menu` (femtovg とネイティブのメニューバーの組み合わせの回避) も確かめる。

## crate の構成

ワークスペースは 2 つの crate。

### `crates/memo-core` (GUI に依存しない。Slint を使わない)

| モジュール | 内容 |
|---|---|
| `keymap` | キーの正規化、キー表 (Emacs / Windows)、C-x と ESC の状態機械、ヘルプの文面 |
| `search` | smart case の検索、インクリメンタルサーチ、置換 |
| `textio` | UTF-8 / CP932、改行、BOM、原子的な保存、外部変更の検知 (DiskStamp) |
| `storage` | データの場所の下のファイル、無名メモの名前、`session.json` |
| `osdep` | OS ごとの違い (データの場所、既定のフォント、既定の改行、URL を開く) |
| `theme` | 外観の正規化と配色の表 |
| `preview` | Markdown から HTML を作る (comrak。行番号、Mermaid、CSP) |
| `editor` (`editor/`) | 文書のモデル (ropey の本文、カーソル、マーク、undo のまとまり、kill-line の追記) と編集コマンド |
| `layout` | 折り返し (UAX#14 と禁則処理)、表示行単位の移動とスクロール |
| `selection` | 単語と行の選択 |
| `tabstrip` | タブの帯のレイアウト (◀ ▶ ▼) |
| `instance` | 二重起動の防止 (Linux はソケット、Windows は名前付きパイプ。JSON と認証) |
| `location` | リモートの場所 (`RemoteLocation`、`DocPath`)。`/ssh:` の表記の解析と整形 |
| `sshconfig` | `~/.ssh/config` の解析 (自前。`russh-config` は使わない) |
| `remote` | SFTP。`mod` (接続のプール、`RemoteManager`)、`auth` (認証)、`connect` (ProxyJump)、`hostkey` (known_hosts)、`fs` (読み書き、原子的な保存)、`worker` (ワーカースレッド 1 本の実行器)、`testkit` (試験用のサーバー。feature `testkit`) |
| `localfs` | ローカルのファイルの一覧と、ダイアログ用の補助 |
| `filedialog` | ファイルのダイアログのモデル (ローカルとリモートのタブ。GUI に依存しない) |

### `crates/rmemo` (Slint の UI と実行ファイル `xmemo`)

| ファイル | 内容 |
|---|---|
| `ui/*.slint` | ウィンドウ、タブの帯、編集領域、ダイアログ、フォントの選択、ヘルプと About |
| `main.rs`, `startup.rs` | 起動、二重起動の受け口、ウィンドウを前面に出す処理 |
| `app.rs` | 画面の状態、キーの振り分け、コマンドの実行 |
| `keys.rs`, `winit_hook.rs` | Slint / winit のキーイベントを `KeyInput` に変える。CapsLock を Ctrl にする処理と、IME の変換中の文字 |
| `view.rs`, `metrics.rs` | 編集領域の描画のモデル、文字の幅の測定 |
| `mouse.rs`, `clipboard.rs` | マウス操作、クリップボード (arboard。Windows は CRLF に変える) |
| `fileops.rs`, `dialogs.rs` | ファイル操作と確認、秘密の入力のダイアログ (`Dialogs` trait。テストは `FakeDialogs`) |
| `remote_ui.rs` | リモートの操作の結線 (実行器、30ms のタイマー、認証とホスト鍵の確認、C-g での取り消し、未読み込みのタブの読み込み) |
| `filedialog.rs`, `ui/filedialog.slint` | ファイルのダイアログ (自前。OS 標準のダイアログは使わない) |
| `session.rs`, `tabs.rs` | セッションの保存と復元、自動保存、タブの帯 |
| `isearch_ui.rs`, `preview_ui.rs`, `fontdlg.rs`, `help.rs`, `menu.rs` | 検索と置換の UI、プレビュー、フォントの選択、ヘルプと About、メニュー |
| `winos.rs` | Windows 専用の仕上げ (前面に出す、配色、メニューバーの分の窓の高さ)。windows-sys を使う |
| `errlog.rs` | `error.log` への記録 |
| `tests*.rs` | `i-slint-backend-testing` による画面なしの結合テスト (`tests_remote.rs` はリモート、`tests_filedialog.rs` はファイルのダイアログ、`tests_perf.rs` は `#[ignore]` の速さの測定) |

## テスト

- `memo-core` の単体テストは、元の memo の pytest の表形式のテストを移したもの。
- `rmemo` の結合テストは、`i-slint-backend-testing` でウィンドウを開かずに動かす。ファイルダイアログと確認は `FakeDialogs` に差し替え、データの場所は一時ディレクトリにする。本物の IME、クリップボード、前面に出す処理は、画面なしでは確かめられない。手で確かめる。
- Windows だけのテストは `#[cfg(windows)]`。unix のパーミッションのテストは `#[cfg(unix)]`。

## `third_party/crossfont`

crossfont 0.9.0 (Apache-2.0) をコピーして、`[patch.crates-io]` で差し替えている。理由: Wayland (GNOME) では winit が sctk-adwaita で窓の枠を自分で描くが、`ab_glyph` は無い文字を別のフォントで補わないので、日本語の窓の見出しが化ける。feature `wayland-csd-adwaita-crossfont` (Linux だけ) で crossfont を使いたいが、sctk-adwaita 0.10 が求める crossfont 0.8 は `fontconfig-sys` 5 に依存し、Slint の fontique は `fontconfig-sys` 6 に依存する。両方が `links = "fontconfig"` を持つので同時には使えない。winit が crossfont 0.9 に対応したら、`third_party/` と `[patch.crates-io]` を外す。
