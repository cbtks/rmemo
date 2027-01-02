# issue #45: テストのたびに、一時フォルダーに rmemo-preview-* が残る

- 状態: 完了 (2027-01-02) (承認: 2027-01-02)
- issue: https://github.com/cbtks/rmemo/issues/45
- ブランチ: `feature/issue45-test-preview-cleanup`
- 作成: 2027-01-02

## 目的

- `cargo test -p rmemo` を実行しても、OS の一時フォルダーに `rmemo-preview-*` が増えないようにする
- テストだけの変更にとどめ、アプリの動きは変えない

## 現状

- この PC には 165 個ある (2027-01-02)。今日の実行では、1 回に 10〜11 個ずつ増えている。中のファイルは `doc` `a` `bom` `lf` `sjis` の試験用の名前だけで、ほかは空
- プレビューのフォルダーは `ensure_preview_dir` (`crates/rmemo/src/preview_ui.rs:48`) が作る。`keep()` で自動の削除を止め、終了の処理が `cleanup_preview` (`fileops.rs:796`) で消す
- テストの多くは終了の処理 (`quit`) を通らないので残る。画面のテストは、どれも `tests.rs` の `Fixture` を使う (`tests_remote.rs` の `R` と `tests_filedialog.rs` の `T` も中に持つ)

## 方式 (2027-01-02、利用者が案 A に決定)

- **案 A (採用)**: `Fixture` に `Drop` を足し、`cleanup_preview` を呼ぶ。変更はテストのコードの数行だけ。テストが途中で失敗しても、後始末で消える
- 案 B: `Services` に一時フォルダーの場所を足し、テストでは `Fixture` の `TempDir` を渡す。消し忘れは起きにくいが、アプリのコードも変わる
- A を選んだ理由: 調べた範囲で、`Fixture` からフィールドを取り出しているテストは無く、`Drop` を足せる。アプリと同じ `cleanup_preview` で消すので、処理も増えない
- `Drop` の中で panic すると、失敗したテストの原因が見えなくなる。`try_borrow_mut` を使い、借りられなければ何もしない

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 最新の `main` からブランチを作り、`docs/issue/45/PLANS.md` をコミットする
- 完了条件: 作業ブランチ上で `git status` がクリーン

### S2. 修正とテスト  [x] 完了
- 担当: メイン (数行なので、サブエージェントには出さない) / 依存: S1
- `crates/rmemo/src/tests.rs`: `impl Drop for Fixture` を足す
- `crates/rmemo/src/tests_menu.rs`: `preview_dir_removed_on_quit` の近くに、終了せずに `Fixture` を捨ててもフォルダーが消えるテストを足す
- 完了条件: 足したテストが、`Drop` の無いコードでは失敗し、あると通る

### S3. 全件の確認  [x] 完了
- 担当: メイン / 依存: S2
- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test -p memo-core --features testkit`、`cargo test -p rmemo`
- `cargo test -p rmemo` の前後で `rmemo-preview-*` の一覧を取って比べる
- 完了条件: すべて通り、新しく増えたフォルダーが 0 個。残るものがあれば、作ったテストを調べて直す

### S4. レビュー  [x] 完了
- 担当: メイン / 依存: S3
- `/code-review` で `main` との差分を見て、指摘を直すか、採らない理由を記録する。直したら S3 をやり直す
- 完了条件: 未対応の指摘が無い

### S5. PR  [x] 完了
- 担当: メイン / 依存: S4
- コミットは日本語で末尾に `(#45)`。PR の本文は 概要 / 変更内容 / テスト / 手動確認 / `Closes #45`。attribution は付けない
- ⏸ 利用者確認: push と PR の作成の前に、コミットの一覧と本文案を示す
- 完了条件: PR の URL を記録し、CI (ubuntu、windows、msix) が通った

### S6. 後始末  [x] 完了
- 担当: メイン / 依存: S5
- ⏸ 利用者確認: この PC に残っている `rmemo-preview-*` を消してよいか。消す前に中を見直し、空か、上の試験用の名前のファイルだけのものに限る
- ⏸ 利用者確認: 計画を完了にしたコミットを、マージの前に push して PR に含めてよいか
- 完了条件: 結果を進捗ログに書き、状態を「完了」にした

ドキュメントと実機での確認のステップは省く。アプリの動きも、テストの実行の仕方も変わらないため。

## 非スコープ

- アプリが強制終了したときに残るフォルダーの掃除: 動いているほかの xmemo のものと見分ける方法が要り、別の問題になる
- 一時フォルダーにある `.tmp*` (4 個)、`rmemo-check`、`xmemo-check`、`xmemo-s10`: テストのたびに増えるものではない。作ったものも確かめていないので触れない

## リスク

- 小さい。Windows では、使用中のファイルがあるフォルダーは消せずに残る。該当するテスト (`tests_preview.rs` の共有を許さずに開くもの) は、自分で後始末をしている

## 進捗ログ

- 2027-01-02 S1: ブランチを作り、計画をコミット
- 2027-01-02 S2: `Fixture` の `Drop` とテスト 1 件を追加。足したテストは、`Drop` の無いコードで失敗し、あると通る
- 2027-01-02 S3: fmt と clippy は指摘なし。memo-core 657 件、rmemo 375 件が PASS (5 件 ignored)。全件の実行の前後で `rmemo-preview-*` は 166 個のまま、新しく増えたものは 0 個
- 2027-01-02 S4: `/code-review` (medium) の指摘は無し
- 2027-01-02 S5: PR https://github.com/cbtks/rmemo/pull/48 を作成。CI (ubuntu、windows、msix) はすべて通った。ubuntu では memo-core 690 件、rmemo 377 件が PASS (5 件 ignored)
- 2027-01-02 S6: この PC に残っていた `rmemo-preview-*` 166 個は、利用者の了承を得て、空か試験用の名前のファイルだけであることを確かめてから消した。範囲外の問題は見つからず、起票は無し

## 改訂履歴

- 2027-01-02 初版
- 2027-01-02 利用者が案 A で承認
