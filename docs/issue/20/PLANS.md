# issue #20: Markdown のプレビューで、横に長い Mermaid の図を窓の幅まで広げ、クリックで拡大表示する

- 状態: 完了 (2026-12-23) <!-- レビュー待ち | 承認済み (YYYY-MM-DD) | 実行中 | 完了 (YYYY-MM-DD) | 中止 -->
- issue: https://github.com/cbtks/rmemo/issues/20
- ブランチ: `feature/issue20-mermaid-size`
- 作成: 2026-12-23

## 背景と目的

プレビューの本文の幅は 50em (800px) に限られ、Mermaid が図をその幅まで縮めるので、横に長い図の文字が読めない。幅 3687px の図は 21% になり、16px の文字が約 3px になる。rviewer の cbtks/rviewer#27 (PR cbtks/rviewer#28。計画は rviewer の `docs/issue/27/PLANS.md`) と同じ方式で直す。

完了条件:

1. 本文の幅より大きい図が、本来の大きさか窓の幅の小さいほうまで広がる。小さい図、リストや引用の中の図、印刷は今と変わらない
2. 図のクリック、Enter、Space で拡大表示になり、拡大縮小、移動、元に戻す、閉じる操作ができる
3. 行番号の有無と、text / safe / raw のどれでも動く。CSP は変えず、`<script>` は 2 つのまま
4. HTML の生成のテストがあり、Chrome と Firefox で表示と操作を確かめてある

## 現状の調査結果

### rmemo

- 幅の制限は `crates/memo-core/src/preview.rs:30` の `CSS` (`body { max-width: 50em; }`)。
- 図は `rewrite_code` が `<pre class="mermaid">` にする。行番号ありでは、トップレベルのブロックを `render_numbered` が `<div class="memo-ln-block">` で包み、番号 (`.memo-ln`) を左の外側に置く。
- script は `render_html` (`preview.rs:678`) が、図のある文書にだけ、head に 2 つ置く (mermaid.js と初期化。`:738`)。初期化は `startOnLoad: true` で、`if (window.mermaid)` の守りは無い。
- CSP と nonce は safe だけ (rviewer は text にも付く)。`style-src` は `'unsafe-inline'`、`script-src` は nonce だけ。
- 本文の背景色は指定が無く、`color-scheme: light dark` によるブラウザの既定の色 (rviewer は `#fff` / `#0d1117` を指定している)。

### 取り込み元 (rviewer の `727511d`)

- `crates/rviewer-core/src/preview.rs` の `MERMAID_CSS` と `MERMAID_JS`。rviewer の `/code-review` の指摘 (ピンチ、読み上げ、Enter の押し続け、窓の大きさの変更) を直した後の版。
- `xv-` で始まる名前は `xv-mm`、`xv-gap`、`xv-w`、`xv-nat`、`xv-zoom`、`xv-view`、`xv-view-close`、`xv-ln-on`、`xv-ln-block` の 9 つだけ。`xv-` を `memo-` に置き換えれば、行番号のクラス名も rmemo のものになる。

### 影響を受ける既存のテスト

| テスト | 理由 |
|---|---|
| `preview.rs` `safe_mermaid_nonce_cdn` | 初期化の script の全文を比べている |
| `preview.rs` `safe_mermaid_nonce_local`、`safe_head_order_mermaid` | script が `mermaid.initialize` で始まることを見ている |
| `preview.rs` `line_numbers_off_is_unchanged` | 図のある文書の出力全体に `memo-ln` が無いことを見ている (新しい CSS と script が含む) |
| `crates/rmemo/src/tests_menu.rs:782` (`preview_html_modes_and_line_numbers_follow_settings`) | 同上 |

`mermaid_theme_follows_browser`、`mermaid_theme_does_not_change_csp`、`mermaid_script_once`、`line_numbers_mermaid_unchanged`、`no_script_after_body_content` は、`mermaid.initialize(` が 1 回、`theme` の式、`<script` が 2 つであることを見る。どれも保つので、変更なしで通る見込み。

### 試作の結果 (2026-12-23)

リポジトリの外で、rmemo の CSS に、名前を置き換えた rviewer の CSS と script を足した HTML を作り、headless の Chrome 159 で測った (Mermaid 11.4.1、CDN)。

| 窓の幅 | 今 (行番号なし / あり) | 変更後 (行番号なし / あり) |
|---|---|---|
| 1920px | 21% / 21% | 50% / 47% |
| 1200px | 21% / 21% | 31% / 28% |
| 800px | 20% / 18% | 20% / 18% |

- 図は幅 3687px のフローチャート。小さい図 (幅 207px) は 100% のまま。リストの中の図は今と同じ。
- どの幅でも、ページの横スクロールは出ず、番号は図の左に出て重ならなかった。
- 800px の窓では広げる余地が無いので変わらない。拡大表示で読む。
- クリックで拡大表示が開いた。ほかの操作、CSP の下での動き、Firefox は、rmemo では試していない (rviewer では確認済み)。

### 関連する issue

重なる open issue は無い。#21 (実行エイリアス) は別件。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- 静的確認は `make lint`、テストの全件は `make test`、部分実行は `cargo test -p memo-core preview::` と `cargo test -p rmemo preview_`。sudo は使わない。
- Windows 向けの確認 (Linux 上): `cargo check --workspace --all-targets --target x86_64-pc-windows-gnu` と `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`。
- 実際のデータ (`~/.xmemo`、`~/.rmemo`、`~/.memo`) に触れない。手で試すときは `RMEMO_DIR=$(mktemp -d) RMEMO_SINGLE_INSTANCE=0 cargo run -p rmemo --`。
- 文言とコメントは日本語。動きの OS 差は作らない。元の memo との違いは `README.md` の「元の memo との違い」に残す。
- コミットは日本語の要約 + `(#20)`。2 行目は空行。PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #20`。
- push、PR の作成、issue の起票の前に、利用者の承認を得る。

## 方式

rviewer #27 で比較して決めた方式 (窓の幅まで広げる + クリックで拡大表示) を使う。issue が同じ方式を求めているので、比較はやり直さない。

- `MERMAID_CSS` と `MERMAID_JS` を rviewer の `727511d` から写し、`xv-` を `memo-` に置き換える。図のある文書にだけ入れる。`<style>` の中の順は `CSS`、`LN_CSS` (行番号あり)、`MERMAID_CSS`。
- script は今の初期化の `<script>` の中身を `MERMAID_JS` に替える。数と nonce の付け方、CSP は変えない。
- `if (window.mermaid)` の守りも取り込む。mermaid.js を読めないときに原文を表示する動きは今と同じ。
- 広げる相手は `body` の直下の図だけ。行番号ありでは、包む `memo-ln-block` ごと広げるので、番号は図の左端に付いて動く。
- 拡大表示の操作:

  | 操作 | 動き |
  |---|---|
  | 図のクリック、図にフォーカスして Enter / Space | 開く (全体が収まる大きさ。本来の大きさより大きくはしない) |
  | ホイール、ピンチ、`+` / `-` | 拡大縮小 (上限は 800%) |
  | ドラッグ | 移動 |
  | `0` | 開いたときの大きさに戻す |
  | Esc、「閉じる」 | 閉じる |

- **rviewer から変える点は、名前と、S5 で直した 3 点のほかは、拡大表示の背景色だけ (2026-12-23、利用者が決定)**: `dialog` の `background: #fff` を `background: Canvas` にし、ダーク用の `#0d1117` の指定を消す。`Canvas` はブラウザの既定の背景色で、rmemo の本文の背景と、明暗のどちらでも同じになる。試作の Chrome では、ライトで白、ダークで `rgb(18, 18, 18)` になった。

## スコープ

### 対象

- `crates/memo-core/src/preview.rs` の CSS、script、テスト
- `crates/rmemo/src/tests_menu.rs` のテスト 1 件
- `README.md`、`CLAUDE.md`

### 非スコープ

- 本文の幅 (50em) を変えること: 図以外の文章の読みやすさに関わり、issue の対象ではない。
- リストや引用の中の図を広げること: rviewer と同じ。字下げの位置と番号の扱いが複雑になる。拡大表示で読める。
- 画像 (`<img>`) の拡大表示: issue の対象ではない。
- text にも CSP を付けること (rviewer との差): 今の仕様で、この issue とは別の話。
- rviewer と CSS / script を共有する仕組み: 2 つのリポジトリはコードを写し合う運用。
- 版を上げて Store に出すこと: 出すときに別に行う。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業: `main` を最新にして `feature/issue20-mermaid-size` を作り、この計画をコミットする (`issue #20 の計画を追加 (#20)`)
- 完了条件: 作業ブランチ上で `git status` がクリーン

### S2. CSS と script の取り込みとテスト  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: `crates/memo-core/src/preview.rs`、`crates/rmemo/src/tests_menu.rs`
- 作業:
  - `/home/chiba/git/rviewer/crates/rviewer-core/src/preview.rs` (コミット `727511d`) の `MERMAID_CSS` と `MERMAID_JS` を、doc コメントごと `LN_CSS` の後に写す。`xv-` を `memo-` に置き換える。写した元 (リポジトリとコミット) を doc コメントに書く。rviewer のリポジトリは読むだけで、変えない
  - `MERMAID_CSS` の先頭の空行を取る (rmemo の `CSS`、`LN_CSS` に合わせる)。`dialog` の背景は「方式」のとおり `Canvas` にし、ダーク用の `@media` の指定を消す
  - `render_html`: 初期化の script を `<script{attr}>{MERMAID_JS}</script>` にし、`found_mermaid` のときだけ `css` の最後に `MERMAID_CSS` を足す。配色の説明のコメントは `MERMAID_JS` の doc コメントに移す
  - 既存のテストを直す:
    - `safe_mermaid_nonce_cdn`: `<script nonce="N1">{MERMAID_JS}</script>` があること、`MERMAID_JS` が `if (window.mermaid) {` で始まること、`startOnLoad: !run` と `theme` の式を含む `mermaid.initialize(...)` と `mermaid.run({querySelector: "pre.mermaid"})` を含むこと
    - `safe_mermaid_nonce_local`、`safe_head_order_mermaid`: script の先頭を `if (window.mermaid) {` にする
    - `line_numbers_off_is_unchanged`: `body_of(&a)` に `memo-ln` が無いことと、出力に `LN_CSS` が無いことを見る
    - `tests_menu.rs:782`: `<body>\n` があり、`<span class="memo-ln">` が無いことを見る。`:785` は、図の CSS だけで通らないよう `<span class="memo-ln">` があることに変える
  - テストを足す:
    - `mermaid_css_only_with_mermaid`: 行番号の有無のそれぞれで、図のある文書の `<style>` が `CSS` + (`LN_CSS`) + `MERMAID_CSS`、図の無い文書では `MERMAID_CSS` が無い
    - `mermaid_script_has_no_closing_tag`: `MERMAID_JS` (小文字にしたもの) に `</script` と `<!--` が無い
    - `mermaid_viewer_in_all_modes`: text / safe / raw のどれでも、head に `dialog.showModal();`、CSS に `dialog.memo-view {` があり、`<script` は 2 つ。`<script nonce="N"` は safe で 2 つ、text と raw で 0
    - `mermaid_uses_own_class_names`: `MERMAID_CSS` と `MERMAID_JS` に `xv-` が無く、`memo-ln-on` と `memo-ln-block` がある
- 完了条件: `cargo test -p memo-core preview::`、`cargo test -p rmemo preview_`、`make lint` が通る。「変更なしで通る見込み」のテストを直していない (直したら理由を報告する)
- コミット: `Mermaid の図を窓の幅まで広げ、クリックで拡大表示する (#20)`

### S3. ブラウザでの確認  [x] 完了
- 担当: general-purpose (自動の確認)、メイン (利用者への依頼)
- 依存: S2
- 作業:
  - 作業用のフォルダ (リポジトリの外) に、横長、小さい、縦長、リストの中、引用の中、構文エラーの図と、リンク (`click A href`) のある図を含む Markdown を作る。`memo-core` を path で参照する一時的な cargo プロジェクトから `render_html` を呼び、HTML にする。リポジトリには何も足さない
  - headless の Chrome と Firefox に本物の入力を送り、行番号の有無 × text / safe / raw × 窓の幅 1920 / 1200 / 800px で、縮小率、横スクロールの有無、番号と図の重なりを確かめる。ブラウザのプロファイルは一時的なものを使い、利用者のものに触れない。snap の Firefox は `/tmp` を読めないことがあるので、そのときはループバックの HTTP サーバーから開く
  - 1920px で「方式」の表の操作のすべて (ピンチは模擬の入力)、フォーカスとスクロール位置の復元、図の中のリンクでは開かないことを確かめる
  - Chrome で、CSP の違反が無いこと、ダーク (拡大表示と本文の背景が同じ色)、印刷 (PDF。図が広がらない)、mermaid.js を読めないときの原文の表示も確かめる
- ⏸ 利用者確認: `RMEMO_DIR` を一時フォルダにした xmemo から横長の図のある文書をプレビューし、Chrome と Firefox で見やすさと操作 (特にタッチパッド) を確かめてもらう
- 完了条件: 上の全項目の結果を進捗ログに書いた。問題があれば S2 に戻る

### S4. テスト全件  [x] 完了
- 担当: メイン
- 依存: S2 (S3 の利用者の確認を待つ間に行ってよい)
- 作業: `make lint`、`make test`、「プロジェクトの流儀」の Windows 向けの check と clippy
- 完了条件: すべて成功。失敗したら原因を調べて S2 に戻る

### S5. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S3、S4
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く。写したコードの不具合は rviewer にもあるので、S8 の候補として控える
- 完了条件: 未対応の指摘が無い。直したら S4 をやり直し、表示と操作に関わるなら S3 の該当部分もやり直す

### S6. ドキュメント  [x] 完了
- 担当: メイン (小さな変更なので自分で行う)
- 依存: S5
- 対象: `README.md`、`CLAUDE.md`
- 作業:
  - `README.md` の「Markdown のプレビュー」(287 行目の Mermaid の項目の後): 図の広がり方 (リスト、引用、`<details>` の中と印刷では広げない。行番号は図の左端に付く)、拡大表示の操作の表、図の中のリンクはリンク先を開くこと、手元の `mermaid.min.js` が 10 より前の版では広げず拡大表示もできないことを書く
  - `README.md` の「元の memo との違い」に 1 項目足す
  - `CLAUDE.md` の `preview` の行に、図の拡大表示 (`MERMAID_CSS`、`MERMAID_JS`。rviewer から写したもの) を足す
  - `PRIVACY.md` は直さない (保存するもの、通信先、外部に渡すものが変わらない)。`packaging/msix/STORE.md` も直さない (掲載文の「Mermaid の図に対応」は今のままで正しい)
- 完了条件: 記載が実装と一致している。`cargo test -p memo-core readme_key_tables` が通る
- コミット: `Mermaid の図の広がり方と拡大表示の操作を記載 (#20)`

### S7. PR 発行  [x] 完了
- 担当: メイン
- 依存: S6
- 作業: コミットを整理し、push して PR を作り、CI (ubuntu、windows、`msix`) を確かめる。結果と完了の記録も同じブランチに push する
- ⏸ 利用者確認: コミットの一覧と PR の本文案を示し、push (完了の記録を含む) と PR の作成の承認を得る
- 完了条件: CI が通り、PR の URL を記録した

### S8. 後始末  [ ] PR の作成の後に行う (結果は利用者に伝え、ここには記録しない)
- 担当: メイン
- 依存: S7
- 作業: 非スコープの項目と、作業中に見つけた別件 (rviewer に戻すべき修正を含む) を起票するか確認する
- ⏸ 利用者確認: 起票する項目
- 完了条件: 結果を利用者に伝えた

## リスクと未決事項

未決事項: なし。次の点は利用者が決めた (2026-12-23)。

1. **拡大表示の背景色**: `Canvas`。rmemo は本文の背景色を指定していないので、rviewer の `#fff` / `#0d1117` を写すと、ダークで本文の背景と色がずれる。

リスク:

- 利用者が置いた `mermaid.min.js` が 10 より前の版だと `mermaid.run` が無い。`MERMAID_JS` はその場合、今と同じ `startOnLoad: true` に任せる (図は描くが、広げず、拡大表示も付けない)。
- 写したコードは rviewer と別々に育つ。写した元のコミットを doc コメントに残し、後で差を追えるようにする。

## 進捗ログ

- 2026-12-23 S1: 最新の `main` (`0a7418e`) から `feature/issue20-mermaid-size` を作った。
- 2026-12-23 S2: 完了。`preview::` の 74 件、rmemo の `preview_` の 14 件、`make lint` が通った。rviewer との差は、名前、背景色 (`Canvas`)、先頭の空行、字下げだけ (script の本体は名前のほかは同一)。変更なしで通る見込みとしたテスト 5 件は、直さずに通った。
- 2026-12-23 S4: 完了。S3 の確認と並べて行った。`make lint`、`make test` (memo-core 659 件、rmemo 333 件。5 件は ignored)、Windows 向けの check と clippy が通った。
- 2026-12-23 S3 (利用者の確認): 横長、小さい、リストの中、リンクのある図を含む文書で、見やすさと操作を確かめ、OK とした (S5 の修正の前の版)。
- 2026-12-23 S5: `/code-review` high の指摘は 4 件。(1) 拡大表示で図の文字が 16px から 13px に縮み、シーケンス図は等幅になる (`pre` の書体を複製に写していた)。`svg` の値を写すように直した。(2) 生の HTML の `<div class="mermaid">` の図が描かれなくなる。`mermaid.run()` を引数なしにし、これまでどおり描く (広げるのと拡大表示は `pre` の図だけ)。(1) と (2) は Chrome で再現と修正を確かめた。(3) 倍率の変わらない操作 (横のスワイプなど) の後に、窓の大きさに合わせ直さなくなる。直した。(4) README が未記載: S6 で書く。(1)〜(3) は rviewer の `727511d` にもある (S8 で扱う)。
- 2026-12-23 S4 (S5 の修正の後): 同じ項目をやり直し、すべて通った (memo-core 659 件、rmemo 333 件。5 件は ignored)。
- 2026-12-23 S6: 完了。`README.md` (「Markdown のプレビュー」と「元の memo との違い」) と `CLAUDE.md` を直した。
- 2026-12-23 S3 (自動の確認): 完了。S5 の修正の後の HTML を、headless の Chrome 159 と Firefox 162 に本物の入力を送って確かめた。行番号の有無 × text / safe / raw × 窓の幅 3 通りで、横スクロールと、番号と図の重なりは無し。幅 4669px の図は、1920px の窓で 40% (行番号ありは 37%)、1200px で 24% (22%)、800px で 15〜16% (15%)。小さい図と縦長の図は 100%。「方式」の表の操作のすべて、フォーカスとスクロール位置の復元、リンクでは開かないこと、S5 で直した 3 点は、両方とも期待どおり。ダークでは、拡大表示と本文の背景が同じ色 (Chrome は `rgb(18, 18, 18)`、Firefox は `rgb(28, 27, 34)`)。Chrome では、CSP の違反が無いこと、印刷で広がらないこと、mermaid.js を読めないときの原文の表示も確かめた。確かめていないのは、Windows での表示、10 より前の版の `mermaid.min.js`、Firefox の印刷と CSP。
- 2026-12-23 S5: 完了。未対応の指摘は無い。
- 2026-12-23 S7: 完了。https://github.com/cbtks/rmemo/pull/22 を作り、CI (ubuntu、windows、`msix`) がすべて通った。

## 改訂履歴

- 2026-12-23 初版
- 2026-12-23 承認。拡大表示の背景色を `Canvas` に決定
- 2026-12-23 レビューの指摘により、写した script を 3 点直した (S5)。S6 を S5 の再確認と並べて行う
