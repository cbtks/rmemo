# issue #23: Mermaid の入れ子の図が構文エラーになるのと、拡大表示でクリックの揺れが移動とみなされるのを直す

- 状態: 完了 (2026-12-23) <!-- レビュー待ち | 承認済み (YYYY-MM-DD) | 実行中 | 完了 (YYYY-MM-DD) | 中止 -->
- issue: https://github.com/cbtks/rmemo/issues/23
- ブランチ: `feature/issue23-mermaid-fixes`
- 作成: 2026-12-23

## 背景と目的

#20 で rviewer から写した `MERMAID_JS` に不具合が 2 件ある。rviewer では cbtks/rviewer#31 (コミット `fdb9752`) で直した。同じ修正を取り込む。

完了条件:

1. `<div class="mermaid">` で ` ```mermaid ` のコードブロックを囲んだ文書で、図が描かれる
2. 拡大表示を開き、4px 未満の揺れのあるクリックをした後に窓の大きさを変えると、図の全体が収まるように合わせ直される。4px 以上のドラッグでは、これまでどおり移動する
3. どちらも、Chrome と Firefox で修正の前の再現と、修正の後の動きを確かめてある

## 現状の調査結果

行番号は `crates/memo-core/src/preview.rs` (`f36b3a6`) のもの。原因はコードを読んで確かめた。rmemo のブラウザでの再現は、まだ試していない (S3 で行う)。

| # | 場所 | 原因 |
|---|---|---|
| 1 | `load` の処理の `await mermaid.run();` (296 行) | 対象が `.mermaid` の全要素。外側の `div` を、中の図ごと原文とみなす |
| 2 | `view` の `pointermove` の処理 | 1px でも動くと `moved = true` になり、`resize` が `reset` を呼ばなくなる |

- rviewer の最新の `main` (`5616f8a`) と `MERMAID_JS` を比べた。名前 (`xv-` と `memo-`) を除く差は、この 2 件の修正だけ。そのまま取り込める。
- rviewer では、2 件とも修正の前に再現し、後で直ることを確かめてある (1 は再現が Chrome だけ、修正の確認は Chrome と Firefox)。
- 既存のテストで直すのは `safe_mermaid_nonce_cdn` だけ (1796 行で `await mermaid.run();` を見ている)。
- text (HTML を文字として表示する設定) では `<div class="mermaid">` が文字になるので、1 は safe と raw だけで起きる。
- 重なる open issue は無い。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- 静的確認は `make lint`、テストの全件は `make test`、部分実行は `cargo test -p memo-core preview::`。sudo は使わない。
- Windows 向けの確認 (Linux 上): `cargo check --workspace --all-targets --target x86_64-pc-windows-gnu` と `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。
- 実際のデータ (`~/.xmemo`、`~/.rmemo`、`~/.memo`) に触れない。
- 文言とコメントは日本語。rviewer のリポジトリは読むだけで、変更しない。
- コミットは日本語の要約 + `(#23)`。2 行目は空行。PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #23`。
- push、PR の作成、issue の起票の前に、利用者の承認を得る。

## 方式

比較不要: issue に直し方が書かれており、rviewer で同じ修正が済んでいる。`fdb9752` の `MERMAID_JS` の変更をそのまま取り込む。

- 中に別の `.mermaid` を含む要素を外した一覧を作り、`mermaid.run({nodes})` に渡す。入れ子でない `<div class="mermaid">` の図は、これまでどおり描く。
- 押した位置から 4px 以上動くまでは、移動とみなさない (図も動かさない)。2 本の指の操作には、この制限をかけない。

## スコープ

### 対象

- `crates/memo-core/src/preview.rs` の `MERMAID_JS`、doc コメント、テスト

### 非スコープ

- 10 より前の版の `mermaid.min.js` での入れ子の図: `mermaid.run` が無く、描く対象を選べない。
- 入れ子の図を窓の幅まで広げること: #20 で決めたとおり、広げるのは本文の直下の図だけ。拡大表示はできる。
- 版を上げて Store に出すこと: 出すときに別に行う。
- 拡大表示で 2 本の指を置き、動かさずに 1 本目を離すと、残った指の揺れが移動とみなされること (S5 で見つけた): 起きるのはまれで、影響は窓の大きさに合わせ直されないことだけ。rviewer にも同じコードがあり、直すなら両方を揃える。
- リモートのテスト `reconnect_gives_up_when_server_gone` がまれに失敗すること (S7 の CI で見つけた): この変更とは関係が無い。rviewer の cbtks/rviewer#21 と同じ症状で、`testkit` の `drop_connections` が切断の完了を待たないためと見られる。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業: `main` を最新にして `feature/issue23-mermaid-fixes` を作り、この計画をコミットする (`issue #23 の計画を追加 (#23)`)
- 完了条件: 作業ブランチ上で `git status` がクリーン

### S2. 修正とテスト  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: `crates/memo-core/src/preview.rs`
- 作業: `git -C /home/chiba/git/rviewer show fdb9752 -- crates/rviewer-core/src/preview.rs` を見て、`MERMAID_JS` に同じ修正をする
  - `view`: `points` の後に `start` と `dragging` を足す。`pointerdown` で、`points` が空のときに `start` に押した位置を入れ、`dragging` を `false` にする。`pointermove` で、`dragging` でなく、ポインターが 1 つで、`start` からの距離が 4px 未満なら何もせずに戻る。それ以外は `dragging = true` にして、今の処理を続ける。コメントも写す
  - `load` の処理: `await mermaid.run();` を、`nodes` を作る行と `await mermaid.run({nodes});` に替える。コメントも写す
  - `MERMAID_JS` の doc コメント: 「コミット 727511d から写し、3 点を直した」の後に、入れ子の図の除外と、クリックの揺れの無視を rviewer の `fdb9752` から取り込んだことを足す
  - テスト `safe_mermaid_nonce_cdn`: `await mermaid.run();` を見ている行を `await mermaid.run({nodes});` に替え、`.filter((e) => !e.querySelector(".mermaid"))` を含むことも見る
  - コミットする (`Mermaid の入れ子の図とクリックの揺れの扱いを直す (#23)`)
- 完了条件: `cargo test -p memo-core preview::` と `make lint` が通る。rviewer の `MERMAID_JS` (`xv-` を `memo-` に置き換えたもの) との差が無い

### S3. ブラウザでの確認  [x] 完了
- 担当: general-purpose
- 依存: S2
- 作業:
  - 作業用のフォルダ (リポジトリの外) に、次の図を含む Markdown を作る: 横長のフローチャート、`<div class="mermaid">` で囲んだコードブロック (div の開始と終了のタグの前後に空行を置く)、入れ子でない `<div class="mermaid">`
  - `memo-core` を path で参照する一時的な cargo プロジェクトから `render_html` を呼び、修正の前 (`f36b3a6`。一時フォルダの `git worktree` を使い、終わったら消す) と後の HTML を作る。リポジトリには何も足さない
  - headless の Chrome と Firefox に本物の入力を送って確かめる。プロファイルは一時的なものを使い、利用者のものに触れない。snap の Firefox は `/tmp` を読めないことがあるので、そのときはループバックの HTTP サーバーから開く
    1. safe と raw、行番号の有無のそれぞれで、囲んだ図が前は構文エラーの表示になり、後は描かれてクリックで拡大表示できる。ほかの 2 つの図は、前後とも描かれる
    2. 横長の図の拡大表示で、2px 動くクリックの後に窓を小さくすると、前は合わせ直されず、後は全体が収まる大きさで中央に来る
    3. 後の版で、3px では図が動かず、5px 以上のドラッグでは指した点に付いて動き、その後に窓の大きさを変えても倍率が保たれる
    4. 後の版で、クリック、Enter、Space、ホイール、`+` / `-` / `0`、Esc、「閉じる」が動く。2 本指のピンチは Chrome の模擬の入力で確かめる
    5. Chrome で、safe の CSP の違反が無い
- 完了条件: 全項目の結果を進捗ログに書いた。問題があれば S2 に戻る。1 か 2 が修正の前に再現しないときは、作業を止めて利用者に報告する

### S4. テスト全件  [x] 完了
- 担当: メイン
- 依存: S2 (S3 と並べて行ってよい)
- 作業: `make lint`、`make test`、「プロジェクトの流儀」の Windows 向けの check と clippy
- 完了条件: すべて成功。失敗したら原因を調べて S2 に戻る

### S5. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S3、S4
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く。rviewer にもある不具合は、S8 の候補として控える
- 完了条件: 未対応の指摘が無い。直したら S4 と、S3 の該当部分をやり直す

### S6. ドキュメント  [x] 完了
- S5 の指摘により、`README.md` の「広げない図」に、HTML のタグで囲んだ図を足した。ほかは変更なし。`CLAUDE.md` の `preview` の行 (rviewer から写して直したもの) も今のままで正しい。`PRIVACY.md` と `STORE.md` に関わる変更は無い。写した元の記録は、S2 で doc コメントに書く

### S7. PR 発行  [x] 完了
- 担当: メイン
- 依存: S5
- 作業: コミットを整理し、push して PR を作り、CI (ubuntu、windows、`msix`) を確かめる。結果と完了の記録も、マージの前に同じブランチに push する
- ⏸ 利用者確認: コミットの一覧と PR の本文案を示し、push (完了の記録を含む) と PR の作成の承認を得る
- 完了条件: CI が通り、PR の URL を記録した

### S8. 後始末  [ ] PR の作成の後に行う (結果は利用者に伝え、ここには記録しない)
- 担当: メイン
- 依存: S7
- 作業: 非スコープの項目と、作業中に見つけた別件を起票するか確認する
- ⏸ 利用者確認: 起票する項目
- 完了条件: 結果を利用者に伝えた

## リスクと未決事項

未決事項: なし。

リスク:

- 4px 未満のごく小さいドラッグでは、図が動かなくなる。rviewer と同じ動きなので受け入れる。
- 2 件とも、画面なしのテストでは script の文字列しか見られない。動きは S3 で確かめる。

## 進捗ログ

- 2026-12-23 S1: 最新の `main` (`f36b3a6`) から `feature/issue23-mermaid-fixes` を作った。
- 2026-12-23 S2: 完了。`preview::` の 74 件と `make lint` が通った。rviewer の `MERMAID_JS` との差は名前だけ。小さな差分を写すだけなので、サブエージェントに出さずメインが行った。
- 2026-12-23 S4: 完了。S3 と並べて行った。`make lint`、`make test` (memo-core 659 件、rmemo 333 件。5 件は ignored)、Windows 向けの check と clippy が通った。
- 2026-12-23 S3: 完了。headless の Chrome 159 と Firefox 162 で、2 件とも修正の前に再現し、後で直った (数値は両方で同じ)。(1) safe と raw、行番号の有無のどれでも、囲んだ図は前が構文エラー、後は描かれて拡大表示が開く。ほかの 2 つの図は前後とも描かれる。(2) 2px 動くクリックの後に 1280x800 から 700x500 にすると、前は倍率が 0.244 のままはみ出し、後は 0.134 で中央に来る。後の版で、3px では動かず、5px 以上のドラッグでは同じだけ動いて、窓の大きさを変えても倍率が保たれる。クリック、Enter、Space、ホイール、`+` / `-` / `0`、Esc、「閉じる」が動いた。Chrome で、模擬のピンチが動き、CSP の違反は無し。確かめていないのは、実機のタッチとタッチパッド、Firefox のピンチ。
- 2026-12-23 S5: 完了。`/code-review` high の指摘は 2 件 (どちらも軽微)。(1) 囲んだ図が広がらないことが README に無い: 直した (S6)。(2) 2 本の指の片方を離した後の揺れが移動とみなされる: 直さず、非スコープに理由を書いた (S8 で起票を確認する)。
- 2026-12-23 S4 (S5 の修正の後): 同じ項目をやり直し、すべて通った (件数は同じ)。
- 2026-12-23 S7: 完了。https://github.com/cbtks/rmemo/pull/24 を作った。CI (ubuntu、windows、`msix`) は、ubuntu の 1 つが `reconnect_gives_up_when_server_gone` で失敗し (「非スコープ」)、そのジョブの再実行ですべて通った。

## 改訂履歴

- 2026-12-23 初版
- 2026-12-23 承認
- 2026-12-23 レビューの指摘により、省略していた S6 で README を 1 か所直した
