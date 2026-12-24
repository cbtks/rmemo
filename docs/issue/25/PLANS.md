# issue #25: SSH の再接続のテスト reconnect_gives_up_when_server_gone がまれに失敗する

- 状態: 完了 (2026-12-25)
- issue: https://github.com/cbtks/rmemo/issues/25
- ブランチ: `feature/issue25-testkit-drop`
- 作成: 2026-12-25

## 背景と目的

`remote::tests::reconnect_gives_up_when_server_gone` (`crates/memo-core/src/remote/tests.rs:1160` 付近) が、機械が混んでいるとまれに失敗する。PR #24 と PR #29 の CI と、手元で起きた。CI のやり直しが要るので、直す。

完了の条件:

- 下の「再現の方法」の負荷で、このテストが 1 回も失敗しない。
- 全件のテストが通る。アプリのコードは変えない。

## 現状の調査結果

### 原因

- `SftpServer::drop_connections` (`crates/memo-core/src/remote/testkit.rs:195`) は、切断の合図を送るだけで、すぐ戻る。サーバーは別のスレッドなので、混んでいると、合図を処理する前に次の操作が届き、前の接続で成功する (`Ok(true)`)。
- **issue の案のまま「接続が閉じるのを待つ」だけでは、直らない。** russh 0.66.1 のサーバーは、`Handle::disconnect` で切断を送った後、クライアントが閉じるのを待つ (`src/server/session.rs:843-867`)。`drop_connections` は同期の関数で、テスト (`#[tokio::test]` は 1 スレッド) のクライアントは同じスレッドで動く。待っている間はクライアントも止まるので、互いに待ち続ける (russh の無通信の時間切れまで)。コードを読んでの判断で、実際には試していない。

### 再現

テストの実行ファイルを 12 個並行で、2 コアに限って約 40 秒繰り返した (2026-12-25、`8b94f25`)。

| | このテストだけ | `drop_connections` を使う 5 つのテスト |
|---|---|---|
| 今のコード | 1998 回中 311 回失敗 | 371 回中 105 回失敗 (すべてこのテスト) |
| 方式 A の試作 | 2077 回中 0 回 | 525 回中 0 回 |

試作はリポジトリの外で行った。試作での全件は、memo-core 666 件、rmemo 347 件が PASS。

### `drop_connections` の呼び出し元

- `remote/tests.rs`: `agent_key_that_breaks_the_connection_is_skipped_on_reconnect` (agent のスレッドから、認証の途中で呼ぶ)、`reconnect_once_after_server_drops_connection`、`reconnect_gives_up_when_server_gone`、`logger_never_gets_secrets_or_contents`
- `remote/testkit.rs`: `testkit_force_disconnect_and_stall`
- `crates/rmemo/src/tests_remote.rs`: `quit_stat_failure_is_treated_as_same`

### 関連

- cbtks/rviewer#21 (OPEN): 同じ症状。`testkit.rs` は似ているが、同じではない。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- 静的確認: `make lint`。テストの全件: `make test`。部分実行: `cargo test -p memo-core --features testkit <名前>`。sudo は使わない。
- Windows 向けの確認: `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。
- `~/.xmemo`、`~/.ssh`、本物の ssh-agent に触れない。
- コミットは日本語の要約 + `(#25)`、2 行目は空行。attribution は付けない。
- PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #25`。

## 方式

| 案 | 内容 | 利点 | 欠点 |
|---|---|---|---|
| A. サーバー側から落として待つ (推奨) | 合図を受けたら、セッションの処理を捨ててソケットを閉じ、`drop_connections` は全接続が閉じるまで待つ | 確実。直すのは `testkit.rs` だけで、呼び出し元は変えない。試作で効果を確かめた | SSH の切断のメッセージを送らなくなる (回線が急に切れたのと同じ形になる) |
| B. メッセージを送り、少し待ってから落とす | A の前に `disconnect` を送る | 切断のメッセージも試せる | クライアントが止まっている間は必ず時間切れまで待つ。待つ時間の決め方が要る |
| C. テストの側で待つ | クライアントが切断に気付くまで、テストで待つ | サーバーを変えない | `RemoteManager` に、テストのための口が要る。呼び出し元を 1 つずつ直す |

- 決定 (2026-12-25 利用者): A。
- A で失うもの: 切断のメッセージを受け取ったときのクライアントの動きは、テストされなくなる。今のテストに、それを名指しで確かめるものは無い。

## スコープ

### 対象

- `crates/memo-core/src/remote/testkit.rs` の `drop_connections` と、接続の処理。

### 非スコープ

- cbtks/rviewer#21: 別のリポジトリ。直した後、同じ直し方を伝えるかを S7 で確かめる。
- アプリの再接続の処理 (`remote/mod.rs`): 不具合は見つかっていない。
- ほかのまれに失敗するテストの調査: 今は報告が無い。
- `quit_stat_failure_is_treated_as_same` (`crates/rmemo/src/tests_remote.rs`) が、名前のとおりの確認になっていないこと (S4 のレビューで見つけた): 接続を切っても繋ぎ直して stat が成功するので、stat の失敗を通らない。前からの問題で、この issue の原因とは別。S7 で issue 化を確かめる。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業: `main` を最新にし、`feature/issue25-testkit-drop` を作る。`docs/issue/25/PLANS.md` をコミットする (`issue #25 の計画を追加 (#25)`)。
- 完了条件: `git status` がクリーンで、作業ブランチにいる。

### S2. testkit の修正とテスト  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: `crates/memo-core/src/remote/testkit.rs`
- 作業:
  - `Shared.kill` を `broadcast::Sender<std::sync::mpsc::Sender<()>>` にする。
  - `drop_connections` は、`std::sync::mpsc::channel` を作って送る側を `kill` で配り、受ける側を `recv_timeout` (10 秒) で待つ。各接続は、閉じた後に受け取ったものを捨てるので、すべて閉じると `Disconnected` になる。それ以外 (時間切れ) は panic で `接続が閉じない` とする。接続が無いときは、すぐ戻る。
  - `serve` の接続ごとのタスクは、`run_stream` を `start_stream` に変え、鍵の交換からセッションの終わりまでを 1 つの `Box::pin` した処理にする。`kill` を受けたら、それを `drop` してソケットを閉じ、その後で受け取ったものを捨てる。鍵の交換の途中の接続も、同じように閉じる。
  - 使わなくなる `Disconnect` の import を外す。`drop_connections` の説明 (両方) に、閉じるまで待つことと、切断のメッセージを送らずに閉じること (russh はメッセージの後にクライアントを待つため) を書く。
  - テストを足す: `testkit_drop_connections_waits_until_closed`。接続して `drop_connections` を呼び、戻った直後 (間に `await` を挟まない) から始めた SFTP の操作が失敗すること。接続が無いときに呼んでも、すぐ戻ること。
- 完了条件: `cargo test -p memo-core --features testkit remote::` が PASS し、`make lint` が通る。

### S3. 全件と負荷での確認  [x] 完了
- 担当: メイン
- 依存: S2
- 作業:
  - `make lint`、`make test`、Windows 向けの clippy。
  - 「再現」と同じ負荷 (12 並行、2 コア、約 40 秒) で、このテストだけと、`drop_connections` を使うテストを繰り返す。
- 完了条件: すべて通り、負荷での失敗が 0 回。回数を進捗ログに書く。

### S4. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S3
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く。
- 完了条件: 未対応の指摘が無い。直したら S3 をやり直す。

### S5. ドキュメント  [-] 省略
- 理由: テスト用のサーバーだけの変更で、利用者向けの動きも開発の手順も変わらない。関数の説明は S2 で直す。手動確認も同じ理由で要らない。

### S6. PR 発行  [x] 完了
- 担当: メイン
- 依存: S4
- 作業: コミットを整理し、push して PR を作る。
- ⏸ 利用者確認: push の前に、コミットの一覧と PR 本文の案を示して承認を得る。
- 完了条件: PR の URL を記録し、CI (ubuntu、windows、msix) が再実行なしで通った。

### S7. 後始末  [x] 完了
- 担当: メイン
- 依存: S6
- ⏸ 利用者確認: cbtks/rviewer#21 に、原因と直し方をコメントするか。
- 完了条件: 結果を進捗ログに書いた。

## リスクと未決事項

### 未決事項

1. ~~方式 A でよいか~~ → 2026-12-25 利用者が A に決定。

### リスク

- Windows では、急に閉じたときのクライアントのエラーの種類が違うことがある。アプリの判定 (`is_dead`) が切断とみなさなければ、テストが失敗する。手元では確かめられないので、CI の windows のジョブで見る。失敗したら、アプリの不具合かもしれないので、テストに合わせて直さず、原因を調べて利用者に知らせる。

## 進捗ログ

- 2026-12-25: 負荷での再現、原因の確認、方式 A の試作を行い、計画を作成。
- 2026-12-25: 利用者が計画を承認 (方式は A)。
- 2026-12-25 S1: `feature/issue25-testkit-drop` を `origin/main` から作成し、計画をコミット。
- 2026-12-25 S2: 完了。`testkit.rs` を直し、テストを 1 件足した。小さい変更なので、メインが行った。`remote::` の 118 件が PASS。
- 2026-12-25 S3: 完了。全件は memo-core 667 件、rmemo 347 件が PASS。`make lint` と Windows 向けの clippy も通った。負荷での失敗は、このテストだけで 1794 回中 0 回、`drop_connections` を使うテスト (足したものを含む) で 194 回中 0 回。
- 2026-12-25 S4: 完了。`/code-review` (high) の指摘は軽いもの 3 件。
  - 直した: 受け取り済みの SFTP の操作は待たないことを、`drop_connections` の説明に書いた。
  - 直した: 足したテストが、負荷が無いと待たない実装を見逃すおそれ。戻ったときの接続の数が 0 であることも確かめるようにした。待たない実装に一時的に変えると、負荷なしで失敗することを確かめた。
  - 直さない: `quit_stat_failure_is_treated_as_same` の問題 (非スコープに記載)。
  - 直した後の S3 のやり直し: 全件 PASS。負荷での失敗は、1798 回中 0 回と 196 回中 0 回。
- 2026-12-25 S6: 完了。PR は https://github.com/cbtks/rmemo/pull/30 。CI は ubuntu、windows、msix が、再実行なしで通った。
- 2026-12-25 S7: 完了。cbtks/rviewer#21 に原因と直し方をコメントした。`quit_stat_failure_is_treated_as_same` の問題を #31 として起票した。

## 改訂履歴

- 2026-12-25 初版
- 2026-12-25 承認に合わせて、方式の決定を反映
