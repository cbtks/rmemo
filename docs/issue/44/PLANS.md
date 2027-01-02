# issue #44: Unicode でない環境変数があると、起動時に異常終了する

- 状態: 完了 (2027-01-02) (承認: 2027-01-02)
- issue: https://github.com/cbtks/rmemo/issues/44
- ブランチ: `feature/issue44-non-unicode-env`
- 作成: 2027-01-02

## 目的

- xmemo が使わない環境変数が Unicode として正しくなくても、xmemo が起動する
- xmemo が使う環境変数が正しくないときは、その変数をダイアログで示し、[OK] で終了する

## 現状

- **再現した (2027-01-02、Windows 11、デバッグビルド)**: xmemo が使わない変数 `XMEMO_BAD` に対になっていないサロゲートを入れて起動すると、窓が出る前に終了コード `0xc0000409` で落ちる
- 原因は `Env::from_process` (`crates/memo-core/src/osdep.rs:76`) の `std::env::vars().collect()`。正しくない名前か値に当たると panic する。関数の説明「UTF-8 でない値は無いものとして扱う」と食い違う
- **`error.log` にも残らない**: panic の記録の処理 (`errlog.rs:86`) が、ログの場所を決めるために同じ `from_process` を呼び、もう一度 panic する。リリース版の Windows では標準エラー出力も無いので、利用者には理由が分からない
- このリポジトリで `std::env::vars()` を使うのはここだけ。`std::env::var(..)` は `.ok()` などで受けていて panic しない。引数は `args_os` で読んでいる
- 依存ライブラリのソースでは、`env::vars()` の使用はビルド用のコードとテストにだけ見つかった
- xmemo が使う変数は `osdep.rs`、`instance.rs`、`errlog.rs` で読んでいる。起動時のダイアログは今は無い (`ModalDialog` は `MainWindow` の中の部品)。別の窓には `AboutWindow` などの前例がある (`ui/subwindows.slint`)

## 決定 (2027-01-02、利用者)

- `RMEMO_DIR` など、xmemo が使う変数自体が正しくない値のときは、エラーのダイアログで不正な環境変数を示し、[OK] を押すと終了する

## 補った点 (利用者が承認)

- **対象の変数** (その OS で xmemo が自分で読むものすべて)
  - 共通: `RMEMO_DIR` `RMEMO_SINGLE_INSTANCE` `RMEMO_DEBUG` `LOGNAME` `USER` `LNAME` `USERNAME`
  - Windows: `APPDATA` `LOCALAPPDATA` `PATHEXT`
  - Ubuntu: `HOME` `XDG_DATA_HOME` `XDG_RUNTIME_DIR` `SSH_AUTH_SOCK`
  - 結果として、Ubuntu でホームのパスが UTF-8 でない環境では、xmemo を使えない (今も異常終了する)
- **文面** (見出しは `xmemo`。正しくない文字は `�` で示し、複数あればすべて並べる)
  - `環境変数の値が正しくないため、起動できません。`
  - `RMEMO_DIR = C:\memo\�`
  - `値を直してから、もう一度起動してください。`
- **[OK] のほかの操作**: Enter、Esc、窓の × でも終了する。終了コードは 1
- **すでに xmemo が動いているとき**: 引数のファイルをそちらへ渡さず、ダイアログを出して終了する
- **記録**: 標準エラー出力にだけ書く。`error.log` には書かない (`RMEMO_DIR` が正しくないと、意図しない既定の場所に書いてしまうため)

## 方式

- `Env::from_process` は `std::env::vars_os()` で集め、名前と値の両方を `into_string()` で変換できるものだけを残す。変換は非公開の関数 `unicode_vars` に分け、プロセスの環境を変えずにテストする
- `osdep` に `invalid_vars(os, vars)` を足す。対象の変数のうち値が正しくないものを、名前と表示用の値 (`to_string_lossy`) の組で、決まった順に返す。名前は、Windows では大文字と小文字を区別しない
- `main.rs` の `run` の最初、二重起動の確認とデータの読み書きの前に調べる。1 つでもあれば、ダイアログを出して終了する
- ダイアログは、Slint の小さな窓 `StartupErrorWindow` を `ui/subwindows.slint` に足す。両方の OS で同じ見た目になり、画面なしでテストできる。Windows の `MessageBoxW` は、Ubuntu で別の方法が要るので使わない
- `errlog.rs` は、`from_process` が panic しなくなれば正しく動く。標準エラー出力だけに書く関数を足す

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 最新の `main` からブランチを作り、`docs/issue/44/PLANS.md` をコミットする
- 完了条件: 作業ブランチ上で `git status` がクリーン

### S2. memo-core  [x] 完了
- 担当: general-purpose / 依存: S1
- 対象: `crates/memo-core/src/osdep.rs` だけ。`unicode_vars` と `invalid_vars` を足し、`from_process` を直す。説明も「名前か値が Unicode でない変数は、無いものとして扱う」に直す
- 正しくない文字列は、Windows は `OsString::from_wide` (`0xD800`)、unix は `OsString::from_vec` (`0xFF`) で作る
- テスト 1: `unicode_vars` は、値か名前が正しくない組だけを除く
- テスト 2: `invalid_vars` は、対象の変数を OS ごとに全件見つける。対象外の変数、正しい値、空の値、もう一方の OS だけの変数は返さない。複数あれば決まった順
- テスト 3: テストの実行ファイルを子プロセスで起動し (`instance.rs` の `RMEMO_TEST_ROLE` と同じ流儀)、正しくない変数を渡しても `from_process` が panic せず、ほかの変数を読める
- 完了条件: テスト 3 が修正前のコードでは失敗し、修正後は通る。`cargo test -p memo-core osdep` が PASS

### S3. rmemo  [x] 完了
- 担当: general-purpose / 依存: S2
- 対象: `ui/subwindows.slint`、`ui/main.slint` (窓の公開)、`main.rs`、`errlog.rs`、文面を作る関数とテスト
- 完了条件: 文面 (1 つ、複数)、[OK]・Enter・Esc・× で終わることのテストを足し、`cargo test -p rmemo` が PASS

### S4. 全件の確認  [x] 完了
- 担当: メイン / 依存: S3
- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p memo-core --features testkit`、`cargo test -p rmemo`
- 完了条件: すべて通る

### S5. レビュー  [x] 完了
- 担当: メイン / 依存: S4
- `/code-review` で `main` との差分を見て、指摘を直すか、採らない理由を記録する。直したら S4 をやり直す
- 完了条件: 未対応の指摘が無い

### S6. ドキュメント  [x] 完了
- 担当: メイン / 依存: S5
- `README.md` の環境変数の節に、正しくない値のときの動きを足す。`CLAUDE.md` の `osdep` と `main.rs` の行を直す。通信と保存するものは変わらないので、`PRIVACY.md` は変えない
- 完了条件: 文書と実際の文面が一致する

### S7. 実機での確認  [x] 完了
- 担当: 利用者とメイン / 依存: S6
- 本物のデータに触れないよう、`RMEMO_DIR`、`APPDATA`、`LOCALAPPDATA` を一時ディレクトリに向け、`RMEMO_SINGLE_INSTANCE=0` で起動する。`RMEMO_DIR` 自体を正しくない値にするときも、ほかの 2 つは向けたままにする
- (a) 使わない変数 `XMEMO_BAD` が正しくない: 普通に起動する
- (b) `RMEMO_DIR` が正しくない: ダイアログが出て、終了コードは 1。一時ディレクトリに何も作られない
- ⏸ 利用者確認: ダイアログの見た目と文面を見てもらう
- 完了条件: 結果を進捗ログに書いた

### S8. PR  [x] 完了
- 担当: メイン / 依存: S7
- コミットは日本語で末尾に `(#44)`。PR の本文は 概要 / 変更内容 / テスト / 手動確認 / `Closes #44`。attribution は付けない
- ⏸ 利用者確認: push と PR の作成の前に、コミットの一覧と本文案を示す
- 完了条件: PR の URL を記録し、CI (ubuntu、windows、msix) が通った

### S9. 後始末  [x] 完了
- 担当: メイン / 依存: S8
- ⏸ 利用者確認: 作業中に見つけた範囲外の問題があれば、issue にするか
- ⏸ 利用者確認: 計画を完了にしたコミットを push して、PR に含めてよいか
- 完了条件: 結果を進捗ログに書き、状態を「完了」にした

## 非スコープ

- `Env` の値を `OsString` にして、Unicode でないパスの `RMEMO_DIR` や `XDG_RUNTIME_DIR` も使えるようにすること: `Env` を使う箇所が広く変わり、必要とする人も少ない見込み
- 版を上げることと Store への提出: #43 で行う。「最新情報」にこの修正を書くかも #43 で決める

## リスク

- 正しい環境変数だけのときの動きは、今と同じ
- 対象の変数の一覧は手で書くので、後で読む変数を足したときに漏れるおそれがある。漏れても落ちず、無いものとして扱われる。一覧のそばにコメントで書いておく
- 依存ライブラリだけが読む変数 (`PATH`、`WAYLAND_DISPLAY` など) は対象にしない
- Ubuntu の実機では確かめない見込み。unix のテストは CI の ubuntu で動くが、ダイアログの実際の表示は未確認になる

## 進捗ログ

- 2027-01-02 S1: ブランチを作り、計画をコミット
- 2027-01-02 S2: `unicode_vars` と `invalid_vars` を実装。子プロセスのテストは、修正前のコードで失敗し、修正後に通る。`cargo test -p memo-core osdep` は 41 件 PASS。unix 側のテストは、この PC ではビルドできないので CI の ubuntu で確かめる
- 2027-01-02 S3: `startup_error.rs` と `StartupErrorWindow` を実装。調べる場所は、panic の記録 (`error.log`) を登録するより前の `main` の先頭にした。長い値は 200 文字に縮めて示す。ダイアログを出せないときは、標準エラー出力にだけ書いて終了コード 1 で終わる
- 2027-01-02 S4: fmt と clippy は指摘なし。memo-core 657 件、rmemo 374 件が PASS (5 件 ignored)
- 2027-01-02 S5: `/code-review` (medium) の指摘は無し
- 2027-01-02 S6: `README.md` の環境変数の節と、`CLAUDE.md` の構成表を更新
- 2027-01-02 S7: Windows 11 のデバッグビルドで確認。使わない変数だけが正しくないときは起動し、終了コード 0。`RMEMO_DIR` が正しくないときはダイアログが出て、終了コード 1、ファイルは何も作られない。見た目と文面 (1 つ、複数、長い値) は利用者が確認。正しくない文字が 200 文字より後ろにあると、表示では省かれる。Ubuntu の実機は未確認
- 2027-01-02 S8: PR https://github.com/cbtks/rmemo/pull/46 を作成。CI (ubuntu、windows、msix) はすべて通った。ubuntu では memo-core 690 件、rmemo 376 件が PASS (5 件 ignored)。unix 側のテストもここで通った
- 2027-01-02 S9: 範囲外の問題は見つからず、起票は無し

## 改訂履歴

- 2027-01-02 初版
- 2027-01-02 利用者の決定を反映。xmemo が使う変数が正しくないときは、ダイアログで示して終了する。ダイアログ、文書、実機確認のステップを足した
- 2027-01-02 利用者が承認
