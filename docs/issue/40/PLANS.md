# issue #40: M-p で、HTML、メール、CSV などのファイルを、関連付けられたアプリで開けるようにする

- 状態: 完了 (2027-01-02) (承認: 2027-01-02)
- issue: https://github.com/cbtks/rmemo/issues/40
- ブランチ: `feature/issue40-preview-associated`
- 作成: 2027-01-02

## 目的

- `.html` `.eml` `.ics` `.csv` `.tsv` など、Markdown 以外のファイルを、M-p とメニューから、関連付けられたアプリで開く (Ubuntu と Windows)
- 表示メニューの 3 つの項目名を変える
- Markdown のプレビューの動きは変えない

## 現状

- `cmd_preview` (`crates/rmemo/src/preview_ui.rs:43`) は、`.md` / `.markdown` 以外を文言だけ出して断る
- `osdep::open_url` (`crates/memo-core/src/osdep.rs:356`) は `opener::open_browser`。環境変数 `BROWSER` があればそれを使うので、関連付けで開く用途には使えない。`opener::open` は使える
- Linux の `opener` は `xdg-open` を起動するだけで結果を見ない。関連付けが無くても成功に見えるので、先に調べる必要がある
- この PC では `.csv` と `.tsv` に関連付けの登録が見当たらない。「関連付けなし」の確認に使える見込み
- メニューの文言は `menu.rs:162`、`menu.rs:173`、`main.slint:309`。`tests_menu.rs` が文言を確かめている

## 決定 (2027-01-02、利用者)

1. **対象の拡張子**: 対象外の拡張子を決めておき、それ以外は関連付けられたアプリで開く
2. **未保存の編集**: `保存して表示` / `一時ファイルを表示` / `キャンセル` から選ぶ
3. **リモートのファイル**: ステータスバーに `一時ファイルを表示します` と出し、一時ファイルを開く
4. **関連付けが xmemo 自身のとき**: 何もしない (文言も出さない)
5. **関連付けられたアプリが無いとき**: ステータスバーに `関連付けられたアプリがありません` と出すだけ

## 補った点 (2027-01-02、利用者が承認)

- **対象外の一覧** (テキスト形式で、開くとプログラムが動くか、設定が変わるもの)
  - スクリプト: `bat` `cmd` `ps1` `psm1` `psd1` `vbs` `vbe` `js` `jse` `mjs` `cjs` `wsf` `wsh` `wsc` `wsb` `hta` `py` `pyw` `pyz` `rb` `rbw` `pl` `php` `lua` `tcl` `ahk` `ah2` `au3` `sh` `bash` `zsh` `fish` `csh` `ksh` `run`
  - 設定、ショートカット、インストールの定義: `reg` `inf` `url` `scf` `msc` `application` `appinstaller` `jnlp` `settingcontent-ms` `library-ms` `search-ms` `desktop`
  - バイナリ形式 (`exe` `msi` `dll` `jar` `lnk` など) は載せない。xmemo は UTF-8 か Shift_JIS として読めないファイルを開かないので (`textio.rs` の `decode_bytes`)、M-p まで届かない
- **一覧の漏れへの備え**: Windows では、OS が危険とみなす拡張子 (`AssocIsDangerous`) と、環境変数 `PATHEXT` の拡張子も対象外にする。Linux では、実行の権限が付いたファイルも開かない
- **対象外のときの文言**: `この種類のファイルは開けません: .bat`
- **無題のタブと拡張子の無いファイル**: 5 と同じ `関連付けられたアプリがありません`
- **リモートに未保存の編集があるとき**: 2 の確認は出さず、3 のとおり、いまの本文を一時ファイルで開く
- **`.txt` など**: 対象外ではないので、メモ帳などが関連付けられていれば、それで開く

## 方式

- 拡張子の判定は `memo-core::preview` に置く。種類は Markdown、関連付けで開く、対象外、拡張子なしの 4 つ。大文字と小文字は区別せず、末尾の点と空白は除いて比べる
- `osdep` に、関連付けを調べる `association(path)` (なし / xmemo 自身 / ほかのアプリ / 分からない) と、`opener::open` で開く `open_associated(path)` を足す
  - Windows: `AssocQueryStringW` で調べる (`windows-sys` に feature `Win32_UI_Shell` を足す。新しい依存は無い)
  - Linux: `xdg-mime query filetype` と `xdg-mime query default` で調べる。`xdg-mime` が無ければ「分からない」とし、そのまま開く
- xmemo 自身の判定: Windows は実行ファイル名 `xmemo.exe` か、アプリ ID の先頭 `cbtks.xmemo_`。Linux は `io.github.cbtks.Rmemo.desktop`
- 順番: 未読み込みのタブ → 拡張子 → 関連付け → リモートか未保存かの確認 → 開く。開けないと分かっているときは、保存の確認を出さない
- 確認は今の `Dialogs::choose` を使う。`保存して表示` は `save_tab` を通し、保存が成功したときだけ開く (外部での変更の確認なども今のまま働く)
- 一時ファイルは、プレビューの一時ディレクトリに元の拡張子で書く。文字コード、改行、BOM は文書に合わせる (`textio::encode_document`)。xmemo の終了時に消す
- `Services` に `association` と `open_associated` を足す。テストでは差し替え、本物のアプリは起動しない
- パッケージ版で保存先が `LocalCache` に振り替えられたファイルは、外部のアプリから見える実在のパスを渡す (`osdep::is_redirected` を使い、`\\?\` は外す)
- コマンド名 `preview-markdown` と `session.json` の形式は変えない

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- `main` を最新にしてブランチを作り、`docs/issue/40/PLANS.md` をコミットする
- 完了条件: 作業ブランチ上で `git status` がクリーン

### S2. Windows の関連付けの調べ方を確かめる  [x] 完了
- 担当: general-purpose / 依存: S1
- 使い捨てのプログラムで `.html` `.eml` `.ics` `.csv` `.tsv` `.txt` と未登録の拡張子を `AssocQueryStringW` で調べる。アプリは起動しない
- 確かめること: ストアアプリ (この PC の `.ics`) を「あり」、未登録を「なし」、xmemo 自身を「自身」と判定できるか。未登録で `OpenWith.exe` が返るなら「なし」と扱う
- 完了条件: 使うフラグと判定の条件を進捗ログに書いた。判定できなければ、方式を利用者に相談する

### S3. memo-core  [x] 完了
- 担当: general-purpose / 依存: S2
- 対象: `preview.rs` (判定、対象外の一覧、一時ファイル名)、`osdep.rs`、`Cargo.toml`、`keymap.rs:260` (説明を `ファイルのプレビュー` に変える)、README のキー表 2 か所 (一致を確かめるテストがあるので同時に直す)
- テスト: 拡張子の判定 (対象外の全件、大文字、`a.html.bat`、`a.bat.`、拡張子なし、リモート)、実行の権限 (Linux)、xmemo 自身の判定、`xdg-mime` の出力の解釈、振り替えられたパスの変換
- 完了条件: `cargo test -p memo-core` が PASS

### S4. rmemo  [x] 完了
- 担当: general-purpose / 依存: S3
- 対象: `preview_ui.rs`、`app.rs`、`main.rs`、`menu.rs`、`ui/main.slint`、`tests.rs`、`tests_menu.rs`、`tests_remote.rs`
- 項目名: `ファイルのプレビュー (M-p)`、`　Markdown のHTMLタグ`、`Markdownに行番号をつける` (この前にチェックの印 `✓ ` か全角の空白が付き、HTMLタグの項目と同じ字下げになる)
- テスト: 変更なしで元のパスが渡る、未保存の 3 つの選択 (保存の失敗と取り消しを含む)、リモートの一時ファイルと文言、一時ファイルの中身 (Shift_JIS、CRLF、BOM)、xmemo 自身で何も起きない、関連付けなし、対象外、無題、起動の失敗、一時ファイルを書けない、ファイルが消えている、未読み込みのタブ、メニューの文言と並び
- 完了条件: `cargo test -p rmemo` が PASS。Markdown のプレビューの既存のテストは、対象外の文言のほかは変えずに通る

### S5. 全件の確認  [x] 完了
- 担当: メイン / 依存: S4
- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
- 完了条件: すべて通る

### S6. レビュー  [x] 完了
- 担当: メイン / 依存: S5
- `/code-review` で `main` との差分を見て、指摘を直すか、採らない理由を記録する。直したら S5 をやり直す
- 完了条件: 未対応の指摘が無い

### S7. ドキュメント  [x] 完了
- 担当: general-purpose / 依存: S6
- `README.md`: 機能の一覧、プレビューの節 (節の名前はリンクされているので残し、関連付けで開く説明を足す)、項目名、対象外の一覧、一時ファイルの注意、「元の memo との違い」
- `PRIVACY.md` (日本語と英語): 外部のアプリに元のファイルか一時ファイルの場所を渡すこと、一時ファイルが残る場合、開いたアプリの通信。最終更新日も直す
- `packaging/msix/STORE.md`: 説明と機能、`runFullTrust` の理由、審査担当者向けの注記のメニュー名
- `CLAUDE.md`: `preview` と `osdep` の行
- 完了条件: 古い項目名と文言が、過去の計画のほかに残っていない (grep で確かめる)

### S8. 実機での確認  [x] 完了
- 担当: 利用者とメイン / 依存: S7
- `RMEMO_DIR` を一時ディレクトリにして起動し、`.html` `.eml` `.ics` `.csv` `.tsv`、関連付けなし、未保存の 3 つの選択、メニューの字下げを Windows で見る
- ⏸ 利用者確認: パッケージ版を `package.ps1 -Run` で試すか。外すと Store 版のデータ (無名メモを含む) も消える
- ⏸ 利用者確認: Ubuntu の実機で確かめられるか。できなければ、PR に未確認と書く
- 完了条件: 結果を進捗ログに書いた

### S9. PR  [x] 完了
- 担当: メイン / 依存: S8
- コミットは日本語で末尾に `(#40)`。PR の本文は 概要 / 変更内容 / テスト / 手動確認 / `Closes #40`。attribution は付けない
- ⏸ 利用者確認: push と PR の作成の前に、コミットの一覧と本文案を示す
- 完了条件: PR の URL を記録し、CI (ubuntu、windows、msix) が通った

### S10. 後始末  [x] 完了
- 担当: メイン / 依存: S9
- ⏸ 利用者確認: 非スコープの項目を issue にするか
- 完了条件: 起票した番号か、起票しないことを記録した

## 非スコープ

- 一時ファイルをアプリ側で編集したときに、元のファイルやサーバーへ書き戻すこと: 変更の監視と衝突の扱いが要り、別の機能になる
- 版を上げることと Store への提出: 出す時期を別に決める
- `Env::from_process` が、Unicode でない環境変数があると panic する疑い (`std::env::vars()`): もとからあり、今回の変更と関わらない

## リスク

- 対象外を列挙する方式は、知らない拡張子を開いてしまうことがある。許可する拡張子を列挙する方式より危険が残るので、「補った点」の「一覧の漏れへの備え」で補う
- Ubuntu で、NTFS などの全ファイルに実行の権限が付いて見えるマウントでは、どのファイルも開けない。理由は文言で分かる
- 一時ファイルの HTML では、相対パスの画像や CSS が出ない。アプリ側で編集しても、元のファイルには反映されない
- Windows では、アプリ (Excel など) が一時ファイルを掴んでいると、もう一度書くことも、xmemo の終了時に消すこともできない。書けないときは `プレビューを作成できません: <理由>` と出す。消せなかったものは残る

- `.html` は既定のアプリでそのまま開くので、中のスクリプトも動く。エクスプローラーで開くのと同じ。Markdown のプレビューのような制限は掛からないので、README に書く
- Linux では、`.csv` などの MIME の種類に既定のアプリが無いと「なし」になる。上位の種類 (`text/plain`) のアプリには回さない

## 進捗ログ

- 2027-01-02 S1: `main` からブランチを作り、計画をコミットした
- 2027-01-02 S2: 計画の方式で判定できる。`AssocQueryStringW` はフラグ 0、verb `open` で呼ぶ (`ASSOCF_INIT_IGNOREUNKNOWN` は `.tsv` でメモ帳を返すので使わない)。判定の順番:
  1. APPID が `cbtks.xmemo_` で始まる → 自身
  2. EXECUTABLE のファイル名が `xmemo.exe` → 自身、`OpenWith.exe` → なし、そのほか → ほかのアプリ
  3. EXECUTABLE が 0x80070483 (関連付けなし) → APPID か DELEGATEEXECUTE が取れれば、ほかのアプリ (`.vcf` などのストアアプリは EXECUTABLE を返さない)。どちらも取れなければ、なし
  4. EXECUTABLE がそのほかのエラー → 分からない (そのまま開く)
  - `AssocIsDangerous` は `.html` `.eml` `.csv` `.ics` `.txt` では false なので、拒否に使える。`.py` `.rb` `.sh` `.application` `.search-ms` も false なので、自前の一覧も要る
  - この PC では `.csv` `.tsv` `.eml` が「なし」、`.txt` `.md` が xmemo 自身、`.html` `.ics` `.log` が「ほかのアプリ」。実際に開く動きとパッケージ版の中からの判定は S8 で見る
- 2027-01-02 S3: memo-core の判定と API を実装。651 件 PASS。Windows の代替ストリームの表記 (`a.bat::$DATA` など) も対象外にした。Linux だけのコード (`xdg-mime`、実行の権限) はこの PC ではビルドできず、CI の ubuntu で確かめる。Linux の関連付けは実ファイルが要るので、リモートは一時ファイルを書いた後に調べる
- 2027-01-02 S4: M-p の分岐、未保存の確認、項目名を実装。テストは `tests_preview.rs` (新規)、`tests_remote.rs`、`tests_menu.rs`。補った文言: 起動の失敗は `アプリを起動できません: <理由>`、消えたファイルは `開けません: <パス>: <理由>`、確認の見出しは `保存していない変更があります`。`保存して表示` の後は、保存の結果の文言を残す
- 2027-01-02 S5: fmt と clippy は指摘なし。memo-core 651 件、rmemo 367 件が PASS (5 件 ignored)
- 2027-01-02 S6: `/code-review` (medium) の指摘は 6 件。直した後、memo-core 651 件、rmemo 369 件が PASS
  - 直した: 対象外の一覧に `rbw` `au3` `ah2` `jnlp` `wsb` を足す (`slk` `iqy` `rdp` は、開くアプリが自分で確認を出すデータの形式なので入れない)
  - 直した: 実行の権限で断るときは `実行の権限が付いているファイルは開けません` と出す (Linux)
  - 直した: 掴まれて消せない一時ファイルがあっても、残りは終了時に消す
  - 直した: `xdg-mime` の答えを待つのは 1 回 2 秒まで (Linux)。過ぎたら「分からない」として開く
  - 直した: 一時ファイルで Shift_JIS に表せない文字を置き換えたら、数を文言に足す
  - 確かめる (S8): Ubuntu の snap のアプリが、`$XDG_RUNTIME_DIR` の下の一時ファイルを開けるか。Markdown のプレビューも同じ場所を使っている
- 2027-01-02 S7: `README.md`、`PRIVACY.md`、`STORE.md`、`CLAUDE.md` を更新。古い項目名は過去の計画のほかに残っていない。`STORE.md` の「最新情報」は 1.2.0 の文のままなので、次の版を出すときに書き直す
- 2027-01-02 S8: Windows 11 のデバッグビルドで、利用者が確認。各拡張子の動き、未保存の 3 つの選択、項目名は期待どおり。行番号の項目の字下げは、実際の表示を見て「Markdown のHTMLタグ」と同じ深さに直した (直した後の表示はテストだけで確認)。直した後、rmemo 369 件が PASS
  - パッケージ版と Ubuntu の実機は、利用者の判断で未確認のまま進め、PR に書く。Ubuntu の snap のアプリの件も未確認
- 2027-01-02 S9: PR https://github.com/cbtks/rmemo/pull/41 を作成。CI (ubuntu、windows、msix) はすべて通った。ubuntu では memo-core 684 件、rmemo 371 件が PASS (5 件 ignored)。Linux だけのコードもここでビルドとテストを通った
- 2027-01-02 S10: 起票した。#42 (一時ファイルの編集の書き戻し)、#43 (版を上げて Store に公開。パッケージ版の確認を含む)、#44 (Unicode でない環境変数で異常終了する疑い)、#45 (テストの後に `rmemo-preview-*` が残る)

## 改訂履歴

- 2027-01-02 初版
- 2027-01-02 利用者の決定 5 点を反映。対象外を列挙する方式、未保存の確認、リモートの一時ファイルに変え、補った点を「確かめてほしいこと」に書いた
- 2027-01-02 対象外の一覧からバイナリ形式を外した (利用者の指摘)
- 2027-01-02 利用者が承認
- 2027-01-02 レビューを受けて、対象外の一覧に 5 つ足した (S6)
- 2027-01-02 利用者の指示で、行番号の項目の字下げを 1 段浅くした (S8)
