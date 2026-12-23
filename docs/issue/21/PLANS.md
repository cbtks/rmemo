# issue #21: Microsoft Store 版を xmemo コマンドで起動できるようにする (実行エイリアス)

- 状態: 完了 (2026-12-23)
- issue: https://github.com/cbtks/rmemo/issues/21
- ブランチ: `feature/issue21-exec-alias`
- 作成: 2026-12-23

## 背景と目的

Store 版の xmemo は `PATH` に入らず、rviewer (cbtks/rviewer#29) や PowerShell から `xmemo` で起動できない。MSIX のマニフェストに実行エイリアスを足す。完了条件は issue のとおり (S5 の確認項目)。

## 現状の調査結果

- `packaging/msix/Package.appxmanifest` の `Extensions` は、ファイルの関連付けだけ。`uap5` の宣言は無い。
- 引数は `main.rs` がすべてファイルとして扱い、動いている xmemo には作業ディレクトリも渡す。Rust のコードの変更は要らない見込み。
- issue の形のエイリアスを足したマニフェストで、`winapp package` (0.8.0) が通った (リポジトリの外で試作)。登録と起動はまだ試していない。
- rviewer の判定 (`opener.rs` の `is_executable_file`) は `fs::metadata` の `is_file()`。この PC の `winget.exe` のエイリアスで同じ判定が true になり、`Command` でも起動できた。rviewer の変更は要らない見込み。
- `uap5` のエイリアスは Windows 10 1709 から使える。`MinVersion` (Windows 11) の変更は要らない。
- エイリアスで起動したときの作業ディレクトリは、Microsoft の文書に記載を見つけられなかった。相対パスは S5 で確かめる。
- この PC の Store 版 1.0.0 は、2026-12-23 に利用者がアンインストールした。同じ ID の `package.ps1 -Run` の登録と、ぶつからない。
- 版は `Cargo.toml` とマニフェストが 1.0.0。Store に 1.0.0 を出した後に、#16、#20、#23 の変更が `main` に入っている。

## プロジェクトの流儀

- 出典は `CLAUDE.md`。この PC に `make` は無いので、cargo を直接実行する。sudo は使わない。
- 静的確認: `cargo fmt --all --check` と `cargo clippy --workspace --all-targets -- -D warnings`。テストの全件: `cargo test --workspace`。
- `%APPDATA%\rmemo` などの実際のデータに触れない。`package.ps1` は BOM 付き UTF-8 のまま保つ (今回は変えない)。
- コミットは日本語の要約 + `(#21)`、2 行目は空行。PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #21`。

## 方式

比較不要: issue に書かれた `windows.appExecutionAlias` を使う。コンソール用の指定 (`desktop4:Subsystem`) は、GUI のアプリなので付けない。

## スコープ

対象: `Package.appxmanifest`、版 (`Cargo.toml`、`Cargo.lock`)、`README.md`、`CLAUDE.md`、`packaging/msix/STORE.md`。

非スコープ:

- rviewer の既定のコマンドの変更: cbtks/rviewer#29 で行う。
- Store への提出と、Store から入れた版での確認: issue のとおり、マージの後に行う。
- `--version` などのコマンドラインのオプション: 要望に無い。
- `rmemo` という別名: 画面に出る名前は `xmemo` に統一している。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン / 依存: なし
- 作業: `main` を最新にして `feature/issue21-exec-alias` を作り、この計画を `docs/issue/21/PLANS.md` としてコミットする (`issue #21 の計画を追加 (#21)`)
- 完了条件: 作業ブランチ上で `git status` がクリーン

### S2. マニフェストと版  [x] 完了
- 担当: general-purpose / 依存: S1
- 作業:
  - `Package` に `xmlns:uap5="http://schemas.microsoft.com/appx/manifest/uap/windows10/5"` を足し、`IgnorableNamespaces` を `uap uap5 uap10 rescap` にする
  - `Extensions` の関連付けの後に、issue の `uap5:Extension` を足す。「`xmemo` コマンドで起動できるようにする。引数はそのまま届く」とコメントを付ける
  - `Cargo.toml` の `version` を `1.1.0`、マニフェストの `Version` を `1.1.0.0` にし、`cargo check --workspace` で `Cargo.lock` を更新する (版は「決定事項」1)
  - エイリアスと版は、別のコミットにする
- 完了条件: `Cargo.lock` の差分が `rmemo` と `memo-core` の版だけ。`package.ps1` で `target\dist\xmemo_1.1.0.0_x64.msix` ができ、中の `AppxManifest.xml` にエイリアスがある

### S3. ドキュメント  [x] 完了
- 担当: general-purpose / 依存: S2
- 作業:
  - `README.md` 76 行: 「`PATH` に入りません」を、「PowerShell や『ファイル名を指定して実行』から `xmemo [ファイル...]` で起動できる。設定の『アプリ実行エイリアス』で切れる」に替える。版の確かめ方は残す
  - `README.md` 78 行の近く: 自分でビルドした `xmemo.exe` も `PATH` にあるときは、`PATH` で先に見つかったほうが起動し、データの場所も別であることを書く
  - `CLAUDE.md` の `Package.appxmanifest` の説明に、実行エイリアス (`xmemo.exe`) を足す
  - `STORE.md`: 審査担当者向けの注記に、コマンドでの起動 (英語) を足す。提出の手順 5 の確認項目に `xmemo <ファイル>` を足す
  - `PRIVACY.md` は変えない (保存するものと通信先が変わらない)
- 完了条件: 記載がマニフェストと一致し、`cargo test -p memo-core readme_key_tables` が通る

### S4. テスト全件  [x] 完了
- 担当: メイン / 依存: S3
- 作業: fmt と clippy を通す。`cargo test --workspace --no-run` でビルドしてから、`memo-core` と `rmemo` のテストを並べて実行する。マニフェストの形は、S2 と CI の `msix` ジョブの `winapp package` で確かめるので、新しいテストは足さない
- 完了条件: すべて成功。`reconnect_gives_up_when_server_gone` だけの失敗は既知 (#25) なので、単独で再実行して確かめる

### S5. 実機での確認  [x] 完了
- 担当: メインと利用者 / 依存: S4
- 準備: 始める前に、Store 版が入っていないこと (`Get-AppxPackage *xmemo*` が空) を確かめる。入っていたら `-Run` を使わず、利用者に確かめる
- `package.ps1 -Run` で登録し、次を確かめる:
  1. `Get-Command xmemo` が `WindowsApps\xmemo.exe` を指し、PowerShell と「ファイル名を指定して実行」から起動できる
  2. `xmemo <ファイル>` で開く。絶対パス、相対パス、空白を含むパス、日本語を含むパス、複数のファイル
  3. 動いているときは、同じ窓のタブで開いて前面に出る。相対パスは、呼んだ側のフォルダーから解決される
  4. 無名メモの保存先が、パッケージ版の `LocalCache` のまま (`%APPDATA%\xmemo` ができない)
  5. rviewer の「テキストを開くコマンド」を `xmemo` にすると、テキスト ファイルがパッケージ版で開く。確認の後、設定を元に戻す
  6. スタート メニューと「プログラムから開く」からの起動が、今と変わらない
  7. 設定の「アプリ実行エイリアス」に xmemo が出て、切ると `xmemo` で起動しなくなる
- ⏸ 利用者確認: 登録を外す前に、確認中に書いたメモが消えてよいかを確かめる
- 後片付け: 登録を外す。Store 版は、利用者が必要なときに入れ直す
- 完了条件: 全項目の結果を進捗ログに書いた。相対パスが開けないときは、作業を止めて利用者に報告する。rviewer の判定の問題は、cbtks/rviewer#29 で直す

### S6. レビュー  [x] 完了
- 担当: メイン (`/code-review`) / 依存: S5
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く
- 完了条件: 未対応の指摘が無い。直したら S4 と、S5 の該当部分をやり直す

### S7. PR 発行  [x] 完了
- 担当: メイン / 依存: S6
- ⏸ 利用者確認: コミットの一覧と PR の本文案を示し、push と PR の作成の承認を得る
- 完了条件: CI (ubuntu、windows、`msix`) が通り、PR の URL を記録した

### S8. 後始末  [ ] PR の作成の後に行う (結果は利用者に伝え、ここには記録しない)
- 担当: メイン / 依存: S7
- ⏸ 利用者確認: 非スコープの項目と、見つけた別件を起票するか。cbtks/rviewer#29 に確認の結果をコメントするか
- マージの後: `STORE.md` の「提出の手順」で 1.1.0 を出す (利用者が行う)
- 完了条件: 結果を利用者に伝えた

## 決定事項、リスク、未決事項

決定事項 (2026-12-23、利用者):

1. 版は 1.1.0 にする。
2. S5 はこの PC で行う。Store 版は利用者がアンインストール済み。

未決事項: なし。

リスク:

- S5 の間に Store 版を入れ直すと、同じ ID なので、登録を外すときに Store 版のデータも消える。S5 が終わるまで入れ直さない。

## 進捗ログ

- 2026-12-23 S1: 完了。`main` (`8337f6f`) から作業ブランチを作った。
- 2026-12-23 S2: 完了。`xmemo_1.1.0.0_x64.msix` ができ、マニフェストに版とエイリアスが入っている。`Cargo.lock` の差分は 2 つの crate の版だけ。
- 2026-12-23 S3: 完了。README、CLAUDE.md、STORE.md を直した。小さな変更なので、S2 と S3 はサブエージェントに出さずメインが行った。
- 2026-12-23 S4: 完了。fmt、clippy、テスト全件が通った (memo-core 629 件、rmemo 332 件。5 件は ignored)。
- 2026-12-23 S5 (途中): `package.ps1 -Run` で登録した。`Get-Command xmemo` は `WindowsApps\xmemo.exe` を指す。動いているときの絶対パス、相対パス、空白、日本語のファイル名とフォルダー、複数のファイルは、同じプロセスのタブで開いた。動いていないときの相対パス (空白を含む) も開いた。`Start-Process` (ShellExecute) でも開いた。`%APPDATA%\xmemo` はできていない。
- 2026-12-23 S5 (判明したこと): 動いていないときに Windows PowerShell 5.1 で `xmemo` と打つと、xmemo を終了するまでプロンプトが戻らない。同じ exe をパスで起動するとすぐ戻るので、エイリアスでの起動に固有の動き。README に `Start-Process xmemo` を書いた。残りは画面での確認 (利用者)。
- 2026-12-23 S5: 完了。利用者が、「ファイル名を指定して実行」、動いている窓が前面に出ること、rviewer からの起動、スタート メニューと「プログラムから開く」、「アプリ実行エイリアス」での切り替えを確かめ、すべて OK。了承を得て登録を外した。パッケージ、エイリアス、パッケージのデータが消え、`%APPDATA%\xmemo` はできていない。rviewer の変更は要らなかった。
- 2026-12-23 S6: 完了。`/code-review` high の指摘は無し。
- 2026-12-23 S7: 完了。https://github.com/cbtks/rmemo/pull/26 を作った。CI (ubuntu、windows、`msix`) はすべて通った。

## 改訂履歴

- 2026-12-23 初版
- 2026-12-23 版 (1.1.0) と S5 の環境を決定。Store 版が外れたので、S5 からデータの退避と復元を除いた
- 2026-12-23 承認
