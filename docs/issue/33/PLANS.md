# issue #33: /ssh: のエラーの文言「場所が不正です」を rviewer が目印に使っていることを、コードに書く

- 状態: 完了 (2026-12-26)
- PR: https://github.com/cbtks/rmemo/pull/34
- issue: https://github.com/cbtks/rmemo/issues/33
- ブランチ: `feature/issue33-ssh-marker-comment`
- 作成: 2026-12-26

## 背景と目的

rviewer は、xmemo が引数の `/ssh:` に対応しているかを、実行ファイルの中に文言「場所が不正です」(UTF-8) があるかどうかで見分けている。文言を変えると、rviewer はエラーも出さずに、サーバーのファイルではなく手元の写しを開くようになる。rmemo のコードからは、このことが分からない。

完了の条件:

- `crates/rmemo/src/startup.rs` の文言の箇所に、変えてはいけない理由と、変えるときに直す場所がコメントで書いてある。
- アプリの動きと文言は変えない。

## 現状の調査結果

- 文言は `App::open_target` (`crates/rmemo/src/startup.rs:49`) の `format!("場所が不正です: {text}: {reason}")` だけにある。アプリのほかのコードには無い (`session.rs:302` は「場所が不正な**ため**…」で、目印とは一致しない)。
- rviewer 側は `crates/rviewer-core/src/xmemo.rs:19` の `const MARKER: &str = "場所が不正です";`。実行ファイルをバイト列として探す。文言の後ろ (`: {text}: {reason}`) は見ていない。
- 目印は release ビルドにも入る。`3235d51` の release と debug のビルドにはあり、`/ssh:` に対応する前のビルド (2026-12-23) には無いことを確かめた (2026-12-26)。
- 文言を変えると、`startup_reports_invalid_args_and_opens_the_rest` (`crates/rmemo/src/tests_remote.rs:2650`) が失敗する。エラーの全文を比べているため。ただし、失敗しても rviewer が頼っていることまでは分からない。
- Windows の Store 版は、文言ではなくパッケージの版 (1.1.0.0 より新しいか) で見分ける。今の版は `Cargo.toml` もマニフェストも 1.1.0 のまま。出すたびに版を上げることは、`CLAUDE.md` と `packaging/msix/STORE.md` の「提出の手順」に既にある。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- 静的確認: `make lint`。テストの全件: `make test`。部分実行: `cargo test -p rmemo <名前>`。sudo は使わない。
- Windows 向けの確認: `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。
- `~/.xmemo`、`~/.ssh`、本物の ssh-agent に触れない。
- コミットは日本語の要約 + `(#33)`、2 行目は空行。attribution は付けない。
- PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #33`。

## 方式

比較不要: issue が、コメントを書くことと、その場所を指定している。

## スコープ

### 対象

- `crates/rmemo/src/startup.rs` の `OpenTarget::Invalid` の箇所のコメント

### 非スコープ

- 版を出力するオプションを xmemo に足し、文言に頼らない形にすること: issue の範囲を超え、rviewer の変更も要る。
- 目印だけを確かめるテスト: 文言を変えれば既存のテストが失敗するので、足さない。
- 版を 1.1.0 より上げること: 次に Store に出すときに、決まった手順で上げる。
- Windows で、二重起動の防止の待ち受けを止める処理 (`Server::close`、`crates/memo-core/src/instance.rs:581`) が、まれに終わらないこと (S6 の CI で見つけた): この issue とは別の、前からある不具合。待ち受けのスレッドが `closed` を見てから `accept` に入るまでの間に、`close` がダミーの接続を作って切ると、interprocess 2.4.11 の `block_on_connect` が `ERROR_NO_DATA` を受けてその接続を捨て、次の接続を待ち続ける。`close` はスレッドの終わりを待つので戻らない。コードを読んだ見立てで、再現はしていない。#35 で扱う。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業: `main` を最新にし、`feature/issue33-ssh-marker-comment` を作る。`docs/issue/33/PLANS.md` をコミットする (`issue #33 の計画を追加 (#33)`)。
- 完了条件: `git status` がクリーンで、作業ブランチにいる。

### S2. コメントの追加  [x] 完了
- 担当: メイン (数行の変更のため)
- 依存: S1
- 対象: `crates/rmemo/src/startup.rs` の `open_target`
- 作業: `OpenTarget::Invalid { text, reason } => {` の直後に、次のコメントを足す。コードは変えない。

  ```rust
  // 「場所が不正です」は変えない。rviewer (cbtks/rviewer) が、xmemo が引数の `/ssh:` に
  // 対応しているかを、実行ファイルの中にこの文言 (UTF-8) があるかで見分けている。変えると、
  // rviewer はエラーを出さずに、サーバーのファイルではなく手元の写しを開くようになる。
  // 変えるときは、rviewer の `crates/rviewer-core/src/xmemo.rs` の `MARKER` も直す
  ```

  コミットする (`/ssh: のエラーの文言を rviewer が目印に使っていることをコメントに書く (#33)`)。
- 完了条件: `git diff main -- crates` が、コメントの追加だけになっている。

### S3. 確認  [x] 完了
- 担当: メイン
- 依存: S2
- 作業: `make lint`、`make test`、Windows 向けの clippy。Windows 向けは出力先が別なので、`make lint` と同時に動かしてよい。
- 完了条件: すべて PASS。

### S4. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S3
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く。
- 完了条件: 未対応の指摘が無い。直したら S3 をやり直す。

### S5. ドキュメント  [-] 省略
- 理由: コメントだけの変更で、利用者向けの動きも開発の手順も変わらない。

### S6. PR 発行  [x] 完了
- 担当: メイン
- 依存: S4
- 作業: コミットを整理し、push して PR を作る。手動確認は「アプリの動きが変わらないので、無し」とする。
- ⏸ 利用者確認: push の前に、コミットの一覧と PR 本文の案を示して承認を得る。
- 完了条件: PR の URL を記録し、CI (ubuntu、windows、msix) が通った。

### S7. 後始末  [x] 完了
- 担当: メイン
- 依存: S6
- 作業: 非スコープの項目と、作業中に見つけた別の不具合を、issue にするかを確かめる。
- ⏸ 利用者確認: 起票する項目 (あれば)。
- 完了条件: 結果を進捗ログに書いた。

## リスクと未決事項

### 未決事項

- 無し。

### リスク

- コメントなので、文言の変更を止める力は無い。変えたときに気付くきっかけは、既存のテストの失敗と、このコメントの 2 つ。

## 進捗ログ

- 2026-12-26: rviewer 側の見分け方と、release ビルドに文言が入ることを確かめ、計画を作成。
- 2026-12-26 S1、S2: ブランチを作り、`startup.rs` にコメントを足した。コードの変更は無い。
- 2026-12-26 S3: memo-core 667 件、rmemo 347 件が PASS (ほかに rmemo の 5 件は速さの測定で対象外)。`make lint`、Windows 向けの clippy も PASS。
- 2026-12-26 S4: `/code-review` (low) の指摘は無し。
- 2026-12-26 S6: 利用者の承認を得て push し、PR #34 を作成。CI は 2 回分のうち、pull_request の回は ubuntu、windows、msix がすべて通った。push の回は、windows のテスト `instance::tests::live_server_address_in_use` が終わらず、45 分の制限で打ち切られた (ubuntu と msix は通った)。
  - 差分はコメントだけで、同じコミットのもう一方の回では同じテストが通っているので、前からある不具合とみなす。原因の見立ては「非スコープ」に書いた。
- 2026-12-26 S7: 利用者の承認を得て、`Server::close` が終わらないことがある不具合を #35 として起票。ほかの非スコープの項目は起票しない。

## 改訂履歴

- 2026-12-26 初版
- 2026-12-26 利用者が承認 (内容の変更なし)
