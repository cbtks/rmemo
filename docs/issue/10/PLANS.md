# issue #10: ファイルのダイアログの一覧にアイコンを出し、根では .. を出さない

- 状態: 完了 (2026-12-16)
- issue: https://github.com/cbtks/rmemo/issues/10
- ブランチ: `feature/issue10-filedialog-icons`
- 作成: 2026-12-16

## 背景と目的

ファイルのダイアログ (開く、名前を付けて保存) の一覧は名前だけを出すので、フォルダーとファイルを見分けにくい。また、上のフォルダーが無い階層 (根) でも `..` が出て、選んでも同じ場所に留まる。

完了の条件:

1. ローカルとリモートの両方の一覧で、名前の前にフォルダーまたはファイルのアイコンが出る。`..` にはフォルダーのアイコンが出る。
2. 根では `..` が出ない。根は、Linux の `/`、Windows のドライブの根 (`C:\`) と UNC の共有の根 (`\\server\share\`)、リモートの `/`。根以外では今までどおり先頭に出る。
3. `make lint` と `make test` が通り、CI が両方の OS で成功する。
4. 利用者が、ダークとライトの両方でアイコンの見た目を確かめている。

## 現状の調査結果

### `..` の行

- 一覧の行は `Row = (String, bool)` (名前、ディレクトリか)。`crates/memo-core/src/filedialog.rs:73`。
- `..` を無条件に先頭へ入れている箇所は 2 つ。
  - ローカル: `list_local` (`filedialog.rs:559`)
  - リモート: `remote_listed` (`filedialog.rs:770`)
- 根で `..` を開いたとき:
  - ローカル: `activate` (`filedialog.rs:601-610`) が `localfs::drive_of` と比べ、根なら同じ場所を開き直す。
  - リモート: `activate_remote` (`filedialog.rs:791`) の `posix_dirname("/")` が `/` を返し、同じ場所の一覧を取り直す。
- パスの形:
  - ローカルの `cwd` は `localfs::resolve_dir` を通るので、絶対パスで、`.` と `..` は整えてある。
  - `localfs::drive_of` (`localfs.rs:155`) は Windows だけで値を返し、Linux では空文字列。verbatim 形式 (`\\?\C:\`) は普通の形に直すので、`cwd` の文字列と単純に比べると一致しない。
  - リモートの場所は `RemoteLocation::new` が正規化する (`location.rs:105`)。根は必ず `/` になる。
- 行の番号に頼る処理 (`select`、`activate`、`rmemo` の `row_clicked`、`move_sel`) は、どれも `shown()` / `rshown` の添字をそのまま使い、「0 行目は `..`」とは仮定していない。`..` を省いてもずれない。行が 0 件の場合も `move_sel` が `n == 0` で戻る。
- 一覧で上の階層へ移る専用のキー (Backspace など) は無い。issue の「Backspace などの操作があれば」は該当しない。

### 一覧の表示

- `ui/filedialog.slint:5` の `FileRows` を、ローカルとリモートの両方のタブで使う。`rows: [string]`、行の高さは 24px、`Text` の `x` は 8px。
- `rmemo/src/filedialog.rs` の `sync` が `display_rows()` (ディレクトリの末尾に区切りを付けた文字列) を `VecModel<SharedString>` に入れ、`ui/main.slint:153` の `fd-rows` を経て渡す。
- `set_if_changed` は、中身が同じならモデルを触らない。行の部品を作り直すとダブルクリックの途中の状態が消えるため。行の型を変えても、この動きを保つ必要がある。
- 配色は `memo-core::theme` の `Palette` (LIGHT / DARK) から、`app.rs` の `fill_pal` で `Pal` に入れる。
- UI にアイコンや画像を使っている箇所は、今は無い。

### 描画の方法の制約

- `slint` は既定の feature で使っていて、femtovg と software の 2 つのレンダラーが入る (OpenGL が使えない環境では software になりうる)。
- software レンダラーは、feature `software-renderer-path` が無いと `Path` を**何も描かない** (`i-slint-renderer-software-1.19.1/lib.rs:3334-3342`)。
- SVG を読む `resvg` は、すでに `Cargo.lock` に入っている。SVG の画像に新しい依存は要らない。

### 既存のテスト

- `memo-core`: `filedialog.rs` と `localfs.rs` の中の `mod tests`。根の `..` を前提にしているのは `remote_activate_navigates_and_open_accepts` (`filedialog.rs:1744-1746`) だけ。
- `rmemo`: `tests_filedialog.rs`。根の `..` を前提にしているのは `remote_parent_of_root_is_root` (`:918`) だけ。行の文字列は、補助関数 `T::rows()` (`:103`) が `get_fd_rows()` から読む。

### 関連

- #9 (アイコンの件): #10 に含めて閉じた。
- #2 の `WINDOWS-REPORT.md` の「気づいたこと」: 根の `..` は「元の版に合わせて、変更しません」とした。この issue でその判断を変える。報告書は当時の記録なので直さない。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- ビルド: `cargo build --workspace`。全件テスト: `make test`。部分実行: `cargo test -p memo-core <名前の一部>`、`cargo test -p rmemo <名前の一部>`。
- 静的確認: `make lint`。コミットの前に通す。
- Windows 向けの確認: `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。
- 実際のデータ (`~/.rmemo`、`~/.memo`、`~/.ssh`) に触れない。手動で動かすときは `RMEMO_DIR=$(mktemp -d) RMEMO_SINGLE_INSTANCE=0 cargo run -p rmemo --`。リモートを手動で試すときは、利用者の了承が無ければ `HOME` も一時ディレクトリにする。
- sudo は使わない。
- コミットメッセージは日本語。1 行目は要約で、末尾に `(#10)`。2 行目は空行、3 行目以降に必要なら詳細。
- PR 本文: `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #10`。
- ロジックは `memo-core` に置き、`Os` を引数に取って、どちらの OS の動きも Linux 上でテストする。
- 元の memo との違いは、この PLANS.md の進捗ログと `README.md` の「元の memo との違い」に残す。

## 方式

### アイコンの描き方

| 案 | 利点 | 欠点 |
|---|---|---|
| A. 単色の SVG を同梱し、`Image` の `colorize` で色を付ける **(推奨)** | どちらのレンダラーでも描ける。両方の OS で同じ形。色はテーマから渡せる。新しい依存は無い | 1 つのアイコンに 1 色だけ |
| B. Slint の `Path` で描く | 画像のファイルが要らない | software レンダラーでは何も出ない。出すには feature の追加が要る |
| C. 絵文字 (📁 📄) | 変更が最も小さい | フォントで形と色が変わり、無い環境では化ける。両方の OS で同じ表示にならない |

SVG は自作する (外部の素材を使わないので、ライセンスの確認は要らない)。

決定: A (2026-12-16、利用者の承認)

### 根の判定

比較不要: `localfs::is_root(os, path)` を 1 つ足し、一覧を作るときに使う。リモートは正規化済みの場所が `/` かどうかを見るだけでよい。

## スコープ

### 対象

- ローカルとリモートの一覧の行へのアイコンの追加
- 根での `..` の省略
- 上の 2 つのテストと `README.md`

### 非スコープ

- 拡張子ごとのアイコン、OS のアイコンテーマの利用: issue の目的はフォルダーとファイルの区別だけで、両方の OS で同じ表示にする方針とも合わない。
- シンボリックリンクの印: 一覧の行はリンクかどうかを持っていない。issue にも無い。
- 上の階層へ移るキー (Backspace など) の追加: 今は無い機能で、issue の求めるものではない。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業:
  - `main` を最新にし、`feature/issue10-filedialog-icons` を作る。
  - `docs/issue/10/PLANS.md` をコミットする (`issue #10 の計画を追加 (#10)`)。
- 完了条件: `git status` がクリーンで、作業ブランチ上にいる。

### S2. 根では `..` を出さない (memo-core)  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: `crates/memo-core/src/localfs.rs`、`crates/memo-core/src/filedialog.rs`、`crates/rmemo/src/tests_filedialog.rs`
- 作業:
  - `localfs.rs` に `pub fn is_root(os: Os, path: &Path) -> bool` を足す。次のどちらかなら true。
    - `path.parent()` が `None`
    - `drive_of(os, path)` が空でなく、`path` から verbatim の接頭辞を除いたものと、大文字小文字と末尾の区切りの有無を無視して一致する (Linux 上で Windows のパスをテストするために要る)。接頭辞を除く処理は `drive_of` の中にあるので、補助関数に切り出して共有する。
  - `filedialog.rs` に、`..` を付けるかどうかを受け取って行を作る補助関数を 1 つ置き、`list_local` (`!is_root(self.os, &d)`) と `remote_listed` (`cwd != "/"`) の両方で使う。
  - `activate` の `..` の分岐から `drive_of` との比較を外し、`cwd.parent().map_or(cwd.clone(), Path::to_path_buf)` だけにする (根では `..` の行が無いので届かない)。
  - `Row` と `display_rows` のコメントの「先頭は `..`」を「根でなければ、先頭は `..`」に直す。
  - テスト (memo-core):
    - `is_root`: true は Linux の `/`、Windows の `C:\`、`c:\`、`\\server\share\`、`\\server\share`、`\\?\C:\`、`\\?\UNC\server\share\`。false は Linux の `/home`、Windows の `C:\Users`、`\\server\share\dir`。
    - ローカル: 一時ディレクトリの `ancestors().last()` (両方の OS で本物の根。読むだけ) を `list_local` で開くと、`shown()` に `..` が無い。一時ディレクトリに戻ると、先頭が `..` になる。
    - リモート: `/` の一覧に `..` が無く、`activate(0)` が最初の項目を開く。中身が空の `/` では `shown()` が空で、`activate(0)` は `Stay`。
    - `remote_activate_navigates_and_open_accepts` の根の部分を、新しい動きに直す (`/` で `activate(0)` が `List("/etc")`)。
  - テスト (rmemo): `remote_parent_of_root_is_root` を `remote_root_has_no_parent_row` に変える。サーバーの `/` を開くと `rows()` に `..` が無く、行を開いて下へ移ると先頭に `..` が出て、それを開くと `/` に戻ることを確かめる。
- 完了条件: `cargo test -p memo-core localfs`、`cargo test -p memo-core filedialog`、`cargo test -p rmemo tests_filedialog`、`make lint` が通る。コミットする (`ファイルのダイアログの根では .. を出さない (#10)`)。

### S3. アイコンを出す (rmemo と配色)  [x] 完了
- 担当: general-purpose
- 依存: S2
- 対象: `crates/rmemo/ui/icons/folder.svg` と `file.svg` (新規)、`ui/globals.slint`、`ui/filedialog.slint`、`ui/main.slint`、`crates/rmemo/src/filedialog.rs`、`src/app.rs` (`fill_pal`)、`src/main.rs` (型の公開が要る場合)、`src/tests_filedialog.rs`、`crates/memo-core/src/theme.rs`
- 作業:
  - 16×16 の単色の SVG を 2 つ自作する。フォルダーは塗りつぶし、ファイルは角の折れた紙の輪郭にし、色だけでなく形でも見分けられるようにする。
  - `theme.rs` の `Palette` に `icon_dir` と `icon_file` を足す。初めの値は次のとおり (S4 で調整する)。`Pal` に `icon-dir` と `icon-file` を足し、`fill_pal` で渡す。

    | | LIGHT | DARK |
    |---|---|---|
    | `icon_dir` | `0xc98a00` | `0xe0b050` |
    | `icon_file` | `0x6a6a6a` | `0xb0b0b0` |
  - `globals.slint` に `export struct FileRow { text: string, is-dir: bool }` を足し、`main.slint` で export する。`rows` と `fd-rows` の型を `[FileRow]` にする。
  - `FileRows` の行に `Image` を置く。`x: 8px`、16px 四方、縦は中央、`source` は `@image-url` を `is-dir` で切り替え、`colorize` に `Pal` の色を渡す。`Text` は `x: 30px`、`width: parent.width - 38px` にする。行の高さ 24px は変えない (`reveal` とテストの `row_point` が使う)。`Image` は `row-ta` より前に書き、クリックを遮らない。
  - `src/filedialog.rs` の `rows` を `VecModel<FileRow>` にする。`sync` で `display_rows()` と `shown()` を組にして `FileRow` を作る。`set_if_changed` は `T: Clone + PartialEq + 'static` の総称にし、「同じなら触らない」動きを保つ。
  - ディレクトリの末尾の区切りは残す (決定事項 1)。
  - テスト (`tests_filedialog.rs`): `T::rows()` は `FileRow` の `text` を返すように直し、既存の期待値は変えない。`is-dir` を返す補助関数を足し、次を確かめる。
    - ローカル: `..` とフォルダーは true、ファイルは false。
    - リモート: 同じ。
    - `double_click_on_a_local_row_...` と `double_click_on_a_remote_row_...` が変更なしで PASS する (モデルを触らない動きの確認)。
- 完了条件: `cargo test -p rmemo tests_filedialog`、`cargo test -p memo-core theme`、`make lint` が通る。コミットする (`ファイルのダイアログの一覧にアイコンを出す (#10)`)。

### S4. 見た目の確認  [x] 完了
- 担当: メイン
- 依存: S3
- 作業:
  - 次のコマンドを利用者に示し、Ubuntu で確かめてもらう: `RMEMO_DIR=$(mktemp -d) RMEMO_SINGLE_INSTANCE=0 cargo run -p rmemo --`
  - 見る点: ライトとダークの両方で、フォルダー、ファイル、`..` を見分けられる。選択中とホバー中の行でも見える。長い名前が省略される。`/` で `..` が出ない。
  - `SLINT_BACKEND=winit-software` を付けた場合にもアイコンが出ることを見る。
  - 指摘があれば、SVG と `Palette` の値を直す。
- ⏸ 利用者確認: アイコンの形と色
- 完了条件: 利用者が承認し、結果を進捗ログに書いた。

### S5. 全件のテスト  [x] 完了
- 担当: メイン
- 依存: S4
- 作業: `make lint`、`make test`、`cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings` を実行する。
- 完了条件: すべて通る。失敗があれば原因を特定し、該当のステップに戻る。

### S6. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S5
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く。
- 完了条件: 未対応の指摘が無い。直した場合は S5 をやり直して通る。

### S7. ドキュメント  [x] 完了
- 担当: メイン
- 依存: S6
- 対象: `README.md`
- 作業: 「元の memo との違い」の、ファイルのダイアログの項目 (`README.md:424`) の近くに次の 2 点を書く。
  - 一覧の名前の前に、フォルダーとファイルのアイコンを出す。
  - 上のフォルダーが無い場所 (`/`、ドライブの根、共有の根) では `..` を出さない (元の版は出す)。
- 完了条件: 記載が実装と一致している。コミットする (`README にファイルのダイアログの変更を書く (#10)`)。

`CLAUDE.md` は、モジュールの構成が変わらないので直さない。

### S8. PR 発行  [x] 完了
- 担当: メイン
- 依存: S7
- 作業:
  - コミットを整理し、push して PR を作る。本文は「プロジェクトの流儀」の構成で、`Closes #10` を含める。
  - CI (ubuntu-latest と windows-latest) の結果を確かめる。
- ⏸ 利用者確認: push と PR 作成の前に、コミットの一覧と PR 本文の案を示して承認を得る。
- 完了条件: PR の URL を記録し、CI が両方の OS で成功した。

### S9. 後始末  [x] 完了
- 担当: メイン
- 依存: S8
- 作業:
  - Windows 11 の実機での確認 (アイコンの表示、`C:\` で `..` が出ないこと) を、マージの前に行うかを利用者に尋ねる。
  - 非スコープの項目と、作業中に見つけた別件を issue にするかを尋ね、承認されたものを起票する。
- ⏸ 利用者確認: 実機での確認の要否、起票する項目
- 完了条件: 結果と、起票した issue の番号を記録した。

## リスクと決定事項

### リスク

- アイコンの描画は、画面なしのテストでは確かめられない。テストで見るのは行の `is-dir` まで。見た目は S4 で、Windows は S9 で確かめる。
- 行の型を変えるとき、`set_if_changed` の比較が崩れるとダブルクリックが効かなくなる。既存のダブルクリックのテスト 2 件で検出する。

### 決定事項 (2026-12-16、利用者が決定)

1. ディレクトリの末尾の区切り (`sub/`、`sub\`) は残す。元の memo と同じ表示で、色や形に頼らない手がかりにもなる。
2. `..` のアイコンは、ほかのフォルダーと同じにする (「上へ」の矢印などの専用のアイコンは作らない)。

## 進捗ログ

- 2026-12-16 S1: `main` (161e005) から `feature/issue10-filedialog-icons` を作った。
- 2026-12-16 S2: `localfs::is_root` を足し、根では `..` の行を作らないようにした (元の memo との違い。元の版は根でも出す)。memo-core の localfs 28 件と filedialog 56 件、rmemo の tests_filedialog 56 件が PASS。`make lint` と windows-gnu の clippy も警告なし。
- 2026-12-16 S3: 自作の SVG 2 つを `colorize` で描き、行の型を `FileRow` にした (元の memo との違い。元の版は名前だけ)。tests_filedialog 58 件 (ダブルクリックの 2 件は変更なし) と theme 6 件が PASS。`make lint` と windows-gnu の clippy も警告なし。見た目は S4 で確かめる。
- 2026-12-16 S4: 利用者が Ubuntu で 6 項目 (ライトとダーク、`..`、選択中とホバー、長い名前、根、ダブルクリック) をすべて OK とした。形と色は変更なし。`SLINT_BACKEND=winit-software` での表示は、個別の回答をもらっていない。
- 2026-12-16 S5: `make test` は memo-core 628 件、rmemo 322 件が PASS (5 件は ignore)。`make lint` と windows-gnu の clippy も警告なし。
- 2026-12-16 S6: `/code-review` の指摘は 4 件 (すべて nit)。
  - 直した: `display_rows` のコメントの書き方。
  - 採らない: リモートの根を `"/"` との一致で見る点 (場所は `RemoteLocation::new` が正規化する)。
  - 採らない: `is_root` が相対パスを根とみなしうる点 (`resolve_dir` が `abspath` を通すので、必ず絶対パスになる)。
  - 採らない: テストが `home/` を先頭の行とする点 (サーバーの中身はテストが作るので、並びは決まっている)。
- 2026-12-16 S7: `README.md` の「元の memo との違い」に、アイコンと根の `..` を書いた。
- 2026-12-16 S8: 利用者の承認を得て push し、PR を作った (https://github.com/cbtks/rmemo/pull/11)。CI は ubuntu-latest と windows-latest の両方で成功。
- 2026-12-16 S9: 利用者がマージ前のブランチを Windows の実機で動かし、問題なしとした。非スコープの 3 項目は、利用者の判断で起票しない。別件の不具合は見つからなかった。

## 改訂履歴

- 2026-12-16 初版
- 2026-12-16 利用者の承認。方式 A と、未決事項 2 件 (区切りは残す、`..` は同じアイコン) を決定として記録
