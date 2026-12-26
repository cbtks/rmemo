# issue #35: Windows で、二重起動の防止の待ち受けを止める処理が、まれに終わらない

- 状態: 実行中
- issue: https://github.com/cbtks/rmemo/issues/35
- ブランチ: `feature/issue35-server-close`
- 作成: 2026-12-26

## 背景と目的

`Server::close` (`crates/memo-core/src/instance.rs:581`) は、ダミーの接続で待ち受けのスレッドを起こし、スレッドの終わりを `join` で待つ。起こせないと、いつまでも戻らない。PR #34 の CI では、windows のジョブがこれとみられる状態で 45 分止まった。

完了の条件:

- 待ち受けのスレッドが `accept` に入る直前に `close` を呼んでも、`close` が戻る (Windows)。
- ダミーの接続を作れないときも、`close` が戻る (Linux でソケットのファイルが消えている場合)。
- どちらも、タイミングを固定したテストで確かめる。
- 閉じた後は接続できない、閉じた後に届いた要求は処理しない、という今の動きを変えない。

## 現状の調査結果

### 原因 1: Windows で、起こすための接続が捨てられる (issue の件。再現はしていない)

- `close` は `let _ = connect(&self.addr);` で繋ぐ。`let _ =` なので、接続はその場で切れる。
- `serve` (`instance.rs:599`) は、`closed` を見てから `accept` を呼ぶ。その間に接続が作られて切れると、`ConnectNamedPipe` は `ERROR_NO_DATA` を返す。interprocess 2.4.11 の `block_on_connect` (`src/os/windows/named_pipe/listener.rs`) は、その接続を捨てて次の接続を待つ。`accept` が戻らないので、`closed` を見直さない。
- Linux では、切れた接続も `accept` が返すので起きない。
- interprocess は 2.4.11 が最新で、上げても直らない。

### 原因 2: ダミーの接続を作れないと、起こせない (Linux で再現した)

- ソケットのファイルが消えていると `connect` が失敗し、スレッドは `accept` で待ち続ける。`close` は戻らない。
- リポジトリの外の写しで、`$XDG_RUNTIME_DIR` のソケットを消してから `close` を呼び、5 秒待っても戻らないことを確かめた (2026-12-26)。

### アプリへの影響

- 本体になったアプリは、`Server` を `App` が持つ (`crates/rmemo/src/app.rs:266`)。`close` を直接呼ぶところは無く、`Drop` から呼ばれる。終了のときに戻らなければ、プロセスが残る見込み。アプリでは確かめていない。

### 試作の結果 (2026-12-26、リポジトリの外)

「方式」の A と、「テスト」の 2 つのテストを試した。

| | 直す前 (Linux) | 直した後 (Linux) |
|---|---|---|
| `close_returns_when_accept_starts_late` | 成功 (Linux では起きない) | 成功 |
| `close_returns_when_socket_file_is_gone` | **失敗** (5 秒で戻らない) | 成功 |

- 直した後、`instance::` のテスト 42 件がすべて通った。Windows 向けの clippy も通った。
- この開発機では Windows のテストを動かせない。原因 1 の再現と、直ったことは、CI で確かめる。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- 静的確認: `make lint`。テストの全件: `make test`。部分実行: `cargo test -p memo-core <名前>`。sudo は使わない。
- Windows 向けの確認: `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。実行は CI と実機だけ。
- `~/.xmemo` と、本物の `$XDG_RUNTIME_DIR` のソケットに触れない。テストは `Fixture` の一時ディレクトリを使う。
- コミットは日本語の要約 + `(#35)`、2 行目は空行。attribution は付けない。
- PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #35`。

## 方式

| 案 | 内容 | 利点 | 欠点 |
|---|---|---|---|
| **A. 接続を持ったまま待つ (推奨)** | ダミーの接続を、スレッドが終わるまで切らない。接続を作れなかったときは、スレッドが終わっている場合だけ `join` し、そうでなければ待たずに戻る | 数行で済む。切れていない接続は `ERROR_PIPE_CONNECTED` になり、`accept` が必ず返す。待ち受け中の動きは変わらない | 接続を作れなかったときは、スレッドが残る。そのとき宛先には誰も繋げないので害は小さく、アプリの終了ならプロセスと一緒に消える |
| B. 終わるまで繋ぎ直す | スレッドが終わるまで、間を空けてダミーの接続を繰り返す | 1 回目が捨てられても、次で起こせる | 繰り返しと間隔の調整が要る。原因 2 は直らず、上限を別に決める必要がある |
| C. 待たせない `accept` にする | `accept` をすぐ戻る形にし、一定の間隔で `closed` を見る | ダミーの接続が要らない。原因 1 と 2 の両方が直る | 待ち受けている間ずっと、定期的に動く。要求の受け取りが間隔の分だけ遅れる。Windows では受けた接続の設定も変わるので、確かめることが増える |
| D. `join` をやめる | 起こすだけで、終わりを待たない | 最も簡単で、必ず戻る | `close` から戻った時点で、待ち受けが止まっている保証が無くなる。原因 1 ではスレッドが残り、宛先が使われたままになる |

決定: **A** (2026-12-26、利用者が決定)。

A の形 (試作したもの):

```rust
// accept で待っているスレッドを、ダミーの接続で起こす。接続は、スレッドが終わるまで切らない。
// Windows では、accept に入る前に切れた接続は捨てられ、次の接続を待ち続ける (#35)
let wake = connect(&self.addr);
if let Some(t) = self.thread.take()
    // 繋げなければ起こせないので、終わりを待たない (unix でソケットのファイルが消えたときなど)
    && (wake.is_ok() || t.is_finished())
{
    let _ = t.join();
}
drop(wake);
```

## スコープ

### 対象

- `crates/memo-core/src/instance.rs` の `Server::close` と、そのテスト

### 非スコープ

- interprocess への報告: 捨てた接続の次を待つのは、`accept` としては正しい動きで、不具合とは言い切れない。
- CI の `timeout-minutes: 45` を短くすること: 止まったときの待ち時間が減るだけで、原因は直らない。キャッシュが無いときに要る時間も調べていない。
- 接続を受けた後のスレッド (`handle`) が、Windows で時間切れにならないこと: `close` はこのスレッドを待たないので、今回の件とは関係が無い。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業: `main` を最新にし、`feature/issue35-server-close` を作る。`docs/issue/35/PLANS.md` をコミットする (`issue #35 の計画を追加 (#35)`)。
- 完了条件: `git status` がクリーンで、作業ブランチにいる。

### S2. テストの追加  [ ] 未着手
- 担当: メイン (小さい変更のため)
- 依存: S1
- 対象: `crates/memo-core/src/instance.rs` の `mod tests` (`live_server_address_in_use` の後)
- 作業: まだコミットしない。
  - 補助の関数 `closes_in_time(server) -> bool`: 別のスレッドで `close` を呼び、5 秒以内に戻れば true。戻らなくても、テストは止まらずに失敗する。
  - `close_returns_when_accept_starts_late` (両方の OS): listener を直接作り、300ms 待ってから `accept` を 1 回呼ぶスレッドで `Server` を組み立てる。`close` が時間内に戻ることを確かめる。`closed` を見た後、`accept` の前に `close` が呼ばれた状態を表すことを、コメントに書く。
  - `close_returns_when_socket_file_is_gone` (`#[cfg(unix)]`): `start` の後に 200ms 待ち、`Fixture` のソケットを消す。`close` が時間内に戻ることを確かめる。
- 完了条件: `cargo test -p memo-core close_returns` を Linux で動かし、`close_returns_when_socket_file_is_gone` だけが失敗する (直す前なので)。

### S3. 修正  [ ] 未着手
- 担当: メイン (数行の変更のため)
- 依存: S2
- 対象: `crates/memo-core/src/instance.rs` の `Server::close`
- 作業: 「方式」の A の形にする。`close` の説明に、繋げないときはスレッドの終わりを待たないことを足す。テストだけの差分は、S5 で使うので作業用の場所に残す。修正とテストを 1 つにコミットする (`二重起動の防止の待ち受けを止める処理が、必ず戻るようにする (#35)`)。
- 完了条件: `cargo test -p memo-core instance::` が全件 PASS。

### S4. 確認とレビュー  [ ] 未着手
- 担当: メイン (`/code-review`)
- 依存: S3
- 作業:
  - `make lint` と Windows 向けの clippy を同時に動かし、その後に `make test`。
  - `instance::tests::close_returns` を 50 回繰り返す (Linux。1 分以内)。
  - `main` との差分を `/code-review` でレビューし、指摘を直すか、採らない理由を進捗ログに書く。
- 完了条件: すべて PASS。繰り返しでの失敗が 0 回。未対応の指摘が無い。直したら、このステップをやり直す。

### S5. Windows での再現と修正の確認、PR 発行  [ ] 未着手
- 担当: メイン
- 依存: S4
- ⏸ 利用者確認: push の前に、コミットの一覧と PR 本文の案を示し、一時的なブランチの push と削除も含めて承認を得る。
- 作業:
  - 一時的なブランチ `tmp/issue35-repro` (`main` + S2 のテストだけ) を push し、CI の windows のジョブの結果を見る。
  - 作業ブランチを push して PR を作り、CI を見る。上と同時に進めてよい。
  - 結果を記録した後、`tmp/issue35-repro` をリモートと手元から消す。
- 完了条件:
  - 一時的なブランチの windows のジョブで、`close_returns_when_accept_starts_late` が失敗する (原因 1 の再現)。
  - PR の CI (ubuntu、windows、msix) がすべて通り、同じテストが windows でも通る。
  - 一時的なブランチの windows でテストが通ってしまったら、原因の見立てが誤っている。PR をマージせず、分かったことを利用者に示して相談する。

### S6. ドキュメント  [-] 省略
- 理由: 利用者向けの使い方も開発の手順も変わらない。`README.md` に、この不具合の記載は無い。

### S7. 後始末  [ ] 未着手
- 担当: メイン
- 依存: S5
- 作業: 非スコープの項目と、作業中に見つけた別の不具合を、issue にするかを確かめる。
- ⏸ 利用者確認: 起票する項目 (あれば)。
- 完了条件: 結果を進捗ログに書いた。

## リスクと未決事項

### 未決事項

- 無し。方式は A、範囲は原因 1 と 2 の両方に決まった (2026-12-26、利用者が決定)。

### リスク

- Windows の原因 1 は、まだ見立て。S5 で確かめる。
- Windows の `connect` は、空いているパイプが無いと、空くまで上限なしで待つ。前の接続が捨てられるか、次の待ち受けが作られれば空くので、待ち続けることは無い見込み。これは今と同じ動きで、CI で見る。
- 手動確認は要らない見込み。アプリの終了でこのタイミングを狙って起こすことはできず、テストで確かめる。

## 進捗ログ

- 2026-12-26: 原因 1 をコードで確かめ、原因 2 を Linux で再現した。方式 A を試作し、計画を作成。

## 改訂履歴

- 2026-12-26 初版
- 2026-12-26 利用者が承認。方式を A に決め、原因 2 も一緒に直すことにした
