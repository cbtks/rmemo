# issue #28: コマンドライン引数で remote-ssh のファイル (/ssh:...) を開けるようにする

- 状態: 完了 (2026-12-25)
- issue: https://github.com/cbtks/rmemo/issues/28
- ブランチ: `feature/issue28-cli-remote`
- 作成: 2026-12-24

## 背景と目的

リモートのファイルは、ファイルのダイアログからしか開けない。`xmemo /ssh:user@host:/path` と渡しても、ローカルのパスとして扱う。#2 の S2 で、元の memo に合わせてそう決めた (`docs/issue/2/PLANS.md` の未決事項 2)。この issue でその決定を改める。

完了の条件:

- `xmemo /ssh:[user@]host[#port]:/絶対パス` で、リモートのファイルがタブで開く。
- xmemo が動いているときは、その窓のタブで開く。
- 複数の引数、ローカルとリモートの混在、誤った表記を、下の「仕様」のとおりに扱う。
- ローカルのファイルの扱いは変わらない。

## 現状の調査結果

### 引数の流れ

- `crates/rmemo/src/main.rs:64`: 引数をすべて `Vec<PathBuf>` にする。オプションの解析は無い。
- 動いている xmemo があるとき: `instance::build_message` (`crates/memo-core/src/instance.rs:284`) が `abspath` で絶対パスの文字列にして送る。受け取る側は `validate_message` (同 `:300`) で検査して `Request::Open(Vec<PathBuf>)` にし、`App::handle_request` (`crates/rmemo/src/startup.rs:60`) が `open_path` で開く。
- 自分が本体のとき: `App::startup` → `open_files` (`startup.rs:21-32`) が `abspath` してから `open_path` で開く。
- `/ssh:h:/a` は、Linux では絶対パスなのでそのまま届くが、Windows では `C:\ssh:h:\a` のような形に変わる。

### 使える部品

- `DocPath::parse` / `RemoteLocation` (`crates/memo-core/src/location.rs`): 表記の解析と整形。誤りは `LocationError`。
- `App::open_remote` (`crates/rmemo/src/remote_ui.rs:415`): ダイアログから開く処理。**別の操作が動いていれば `BUSY_MSG` を出して断る。** 順番待ちの仕組みは無い。
- `Editor::unloaded_remote` と `App::ensure_loaded` (`remote_ui.rs:512`): セッションの復元で使う「未読み込み」のタブ。表示したときに読み込み、別の操作が動いていれば 200ms ごとにやり直す。失敗や C-g での取り消しのときは、タブの中に理由と `再試行` のボタンを出す。
- `App::after_tab_change` (`app.rs:1168`): 未読み込みのタブを表示すると、`link.post` で `ensure_loaded` を呼ぶ。`App` を借りている間 (`main.rs` の `startup` など) は、次に `pump` されるまで動かない。そのため `restore_session` は、最後に `ensure_current_loaded` を直接呼んでいる。
- `App::install_opened` (`fileops.rs:247`): 空の無名タブを置き換えるか、タブを足す。置き換えたときはセッションを保存しない (呼び出し側が保存する)。
- `App::find_remote_tab` (`remote_ui.rs:377`): 同じ場所のタブを探す。
- 起動のとき、復元で表示されるタブがリモートなら、引数を開く前に読み込みが始まる (`session.rs:253`)。

### 既存のテスト

- `instance.rs` の `build_message_cases`、`validate_rejects`、`validate_accepts`、2 プロセスの転送のテスト。
- `tests_files.rs` の `app_restores_then_opens_cli_file` と、`Server` を使う転送のテスト (`:1700` 付近)。
- `tests_remote.rs` の `R` (ループバックの `testkit` のサーバー)、`busy_unloaded_tab_waits_then_loads`、`opening_unloaded_location_selects_and_loads_it`。

### 直す記載

- `README.md:104` 付近 (起動の書き方)、`:357` (引数では開かない)、`:497` (制限事項)、「元の memo との違い」の「リモートのファイル (remote-ssh) の違い」。
- `PRIVACY.md:26` と対応する英語: 「ファイルのダイアログで指定した接続先」「起動したときには接続しません」。引数で指定すると起動直後に接続するので、直す。

### 関連

- cbtks/memo#34 (OPEN): 元の memo の同じ要望。この issue では memo を変えない。
- #25 (OPEN): `reconnect_gives_up_when_server_gone` がまれに失敗する。全件のテストで落ちたら、この件かを確かめる。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- 静的確認: `make lint`。テストの全件: `make test`。部分実行: `cargo test -p memo-core <名前>`、`cargo test -p rmemo <名前>`。sudo は使わない。
- Windows 向けの確認: `cargo check` と `cargo clippy` に `--workspace --all-targets --target x86_64-pc-windows-gnu` を付ける (clippy は `-- -D warnings` も)。
- `~/.xmemo`、`~/.rmemo`、`~/.memo`、`~/.ssh`、本物の ssh-agent に触れない。テストの接続先は `testkit` のサーバーだけ。
- ロジックは `memo-core` に置く。`rmemo` は結線だけ。
- コミットは日本語の要約 + `(#28)`、2 行目は空行。attribution は付けない。
- PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #28`。

## 方式

### リモートの引数の開き方

| 案 | 内容 | 利点 | 欠点 |
|---|---|---|---|
| A. 順番待ち | `open_remote` を 1 つずつ順に呼ぶ待ち行列を作る | 失敗の知らせ方が、ダイアログから開くときと同じ。シンボリックリンクの重複も見つける。すべて読み込む | 待ち行列、取り消し、途中でのタブの操作の扱いを新しく作る。待っている間、窓に何も出ない |
| B. 未読み込みのタブ (推奨) | 引数ごとに未読み込みのタブを作り、表示したときに既存の `ensure_loaded` で読み込む | 新しい仕組みがほぼ要らない。別の操作との重なり、C-g、失敗と `再試行` が、復元したタブと同じように働く。引数の順にタブが並ぶ | 複数渡すと、最後のもの以外はタブを表示するまで読み込まない。失敗してもタブが残る (閉じるまで `session.json` にも残る)。シンボリックリンクで別名のファイルは、別のタブになる |

- 決定 (2026-12-24 利用者): B。

### 仕様

1. 引数の文字列が `/ssh:` で始まれば、リモートの場所として解析する。それ以外はローカル (これまでどおり)。
2. 引数は順に開き、最後に開いたタブを表示する。空の無名タブは置き換える。
3. 同じ場所 (字面、または `~/.ssh/config` で正規にした場所) のタブがあれば、そこへ移る。未読み込みか失敗したタブなら読み込む。
4. 表記が誤っていれば、`場所が不正です: <引数>: <理由>` をエラーのダイアログに出し、残りの引数は開く。動いている xmemo に渡したときは、その窓に出す。
5. Ubuntu で `/ssh:...` という名前のローカルのパスを開くときは、`/./ssh:...` と書く。相対パスから `/ssh:...` になる場合 (作業ディレクトリが `/` で `ssh:...` を渡すなど) も、ローカルとして扱う。`session.json` にも `/./ssh:...` と書き、次の起動でもローカルとして復元する。
6. 認証とホスト鍵の確認は、ダイアログから開くときと同じ。

### 受け渡しの形

- JSON の形 (`cmd`、`files`、`cwd`) と検査 (件数、長さ、NUL) は変えない。`files` の要素が `/ssh:` で始まれば、リモートの場所とみなす。
- ローカルのパスが絶対にした後で `/ssh:` から始まるときは、送る側が `/./ssh:...` に変える。受け取る側の `normpath` が元に戻す。
- 古い版の xmemo が動いているところに渡すと、これまでどおりローカルのパスとして扱われ、開けない。動いている xmemo を起動し直せば済むので、対策しない。

## スコープ

### 対象

- 起動時の引数と、二重起動の受け渡しでの `/ssh:...`。
- `session.json` での、`/ssh:` で始まるローカルのパスの区別 (2026-12-24 利用者の指摘で、非スコープから移した)。
- 上に挙げた記載の更新。

### 非スコープ

- `host:/path` や `sftp://` など、別の書き方: ローカルのパスや Windows のドライブと紛らわしい。表記は 1 つにする。
- 行番号の指定やオプション (`--help` など): 今も無く、この issue と関係が無い。
- ディレクトリを渡してダイアログを開くこと: ローカルでも行っていない。
- 複数のリモートの操作を同時に動かすこと: #2 で非スコープにした。
- cbtks/memo#34: 別のリポジトリ。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業:
  - `main` を最新にし、`feature/issue28-cli-remote` を作る。
  - `docs/issue/28/PLANS.md` をコミットする (`issue #28 の計画を追加 (#28)`)。
- 完了条件: `git status` がクリーンで、作業ブランチにいる。

### S2. memo-core: 引数の解析と受け渡し  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: `crates/memo-core/src/location.rs`、`crates/memo-core/src/instance.rs`、呼び出し側のコンパイルを通すための `crates/rmemo/src/main.rs`、`startup.rs`、`tests_files.rs`
- 作業:
  - `location.rs` に、開く対象の型を足す。
    - `pub enum OpenTarget { Local(PathBuf), Remote(RemoteLocation), Invalid { text: String, reason: String } }` (`Debug, Clone, PartialEq, Eq`)
    - `OpenTarget::from_arg(&Path)`: 先頭が `/ssh:` なら `RemoteLocation` として解析し、失敗と UTF-8 でないものは `Invalid`。それ以外は `abspath` した `Local`。判定は `abspath` の前の文字列で行う。
  - `build_message` の引数を `&[OpenTarget]` にする。`Local` は絶対パス (`/ssh:` で始まるなら先頭に `/.` を足す)、`Remote` は `to_string()`、`Invalid` は `text` をそのまま入れる。
  - `Request::Open` を `Vec<OpenTarget>` にする。`validate_message` は、件数、長さ、NUL の検査の後、`/ssh:` で始まる要素を `Remote` か `Invalid` に、それ以外を今の処理で `Local` にする。表記の誤りでメッセージ全体を捨てない。
  - `main.rs` は、引数を一度だけ `OpenTarget` にして、`build_message` と `startup` に渡す。`rmemo` 側の `Remote` と `Invalid` の処理は S3 で書く (それまでは何もしない)。
  - 既存のテストを新しい型に合わせ、次を足す。
    - `from_arg`: ローカルの相対と絶対、`/ssh:u@h#22:/a`、IPv6、`/ssh:h` (パスが無い)、`/./ssh:h:/a` がローカルになること (Linux)。
    - `build_message` → `validate_message` の往復で、ローカル、リモート、誤った表記の順と内容が保たれること。`Local("/ssh:h:/a")` がローカルのまま戻ること (Linux)。
    - 誤った表記が混ざっても、残りが届くこと。
- 完了条件: `cargo test -p memo-core location` と `cargo test -p memo-core instance` が PASS し、`make lint` が通る。

### S3. rmemo: リモートの引数を開く  [x] 完了
- 担当: general-purpose
- 依存: S2
- 対象: `crates/rmemo/src/startup.rs`、`crates/rmemo/src/remote_ui.rs`
- 作業:
  - `remote_ui.rs` に `App::open_remote_tab(loc)` を足す。
    - `canon(&loc)` を求め、`find_remote_tab(&loc, Some(&real), None)` で同じ場所のタブを探す。あれば `select_tab` と `ensure_loaded(id, true)`。
    - 無ければ `install_opened(Editor::unloaded_remote(loc))` と `save_session_now()`。ここでは読み込みを始めない。
  - `startup.rs` の `open_files` を `open_targets(&[OpenTarget])` にし、`startup` と `handle_request` の両方から呼ぶ。`Local` は `open_path`、`Remote` は `open_remote_tab`、`Invalid` は `場所が不正です: <text>: <reason>` のエラーのダイアログ。すべて開いた後に `ensure_current_loaded()` を直接呼ぶ (起動時に `link.post` の処理がすぐに動かないため。`RMEMO_SINGLE_INSTANCE=0` では要求を取るタイマーも無い)。読み込むのは、最後に表示したタブだけになる。
  - 先頭の説明のコメントを、動きに合わせて直す。
- 完了条件: `cargo build --workspace` と `make lint` が通り、`cargo test -p rmemo tests_files` が PASS。

### S4. 結合テスト  [x] 完了
- 担当: general-purpose
- 依存: S3
- 対象: `crates/rmemo/src/tests_remote.rs`
- 作業: `R` を使い、次のテストを足す。
  - `startup` にリモートの引数を 1 つ渡すと、空のタブを置き換えて読み込む。本文、改行、`session.json` の場所を確かめる。
  - リモート 2 つとローカル 1 つを混ぜると、引数の順にタブが並び、最後のものが表示される。表示していないリモートは未読み込みのままで、表示すると読み込む。
  - 復元したリモートのタブを読み込んでいる間に別のリモートの引数を開くと、断られずに待ち、後で読み込む。
  - 開いている場所を渡すと、タブが増えずにそこへ移る。`~/.ssh/config` の別名でも同じ (`alias_config` を使う)。
  - 誤った表記は、エラーのダイアログに出て、残りの引数は開く。
  - サーバーに無いファイルは、失敗したタブになる。C-g で取り消したときも、`再試行` で読み込める。
  - `handle_request(Request::Open(...))` でも、リモートのファイルが開く。
- 完了条件: `cargo test -p rmemo tests_remote` が PASS。

### S5. テストの全件  [x] 完了
- 担当: メイン
- 依存: S4
- 作業: `make lint`、`make test`、Windows 向けの `cargo check` と `cargo clippy`。
- 完了条件: すべて通る。失敗があれば原因を特定し、該当のステップに戻る。

### S6. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S5
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く。
- 完了条件: 未対応の指摘が無い。直したら S5 をやり直して PASS。

### S7. ドキュメント  [x] 完了
- 担当: general-purpose
- 依存: S6
- 対象: `README.md`、`PRIVACY.md`、`CLAUDE.md`、`packaging/msix/STORE.md`
- 作業:
  - `README.md`: 起動の書き方に `/ssh:...` の例を足す。`:357` と `:497` の「開かない」を直す。複数渡したとき、失敗したとき、`/./ssh:...` の書き方、zsh などで `[::1]` を引用符で囲むことを書く。「元の memo との違い」に足す。
  - `PRIVACY.md` (日本語と英語): 接続先の指定に引数を足し、「起動したときには接続しません」に、引数で渡したときは接続することを書く。
  - `CLAUDE.md`: `location` と `instance` の行に `OpenTarget` を足す。
  - `STORE.md`: 掲載文と注記を見て、食い違いがあれば直す。無ければ変えない。
- 完了条件: `cargo test -p memo-core readme` が PASS し、記載が実装と一致している。

### S8. 手動確認  [x] 完了
- 担当: 利用者 (メインが手順を示す)
- 依存: S7
- ⏸ 利用者確認: 実際のサーバーを使うので、利用者が試す。`RMEMO_DIR` を一時ディレクトリにする。
  - Ubuntu: 起動していないときと、動いているときの両方で開く。
  - Windows: PowerShell から同じことを試す。Git Bash では `/ssh:...` がパスの変換を受けるおそれがあるので、確かめて、変わるなら README に `MSYS_NO_PATHCONV=1` を書く。
- 完了条件: 結果を進捗ログに書いた。試さなかったものは、そう書く。

### S9. PR 発行  [x] 完了
- 担当: メイン
- 依存: S8
- 作業: コミットを整理し、push して PR を作る。
- ⏸ 利用者確認: push の前に、コミットの一覧と PR 本文の案を示して承認を得る。
- 完了条件: PR の URL を記録し、CI (ubuntu、windows、msix) が通った。

### S10. 後始末  [x] 完了
- 担当: メイン
- 依存: S9
- 作業: 非スコープの項目と、作業中に見つけた別の不具合を issue にするかを確かめる。
- ⏸ 利用者確認: 起票する項目。
- 完了条件: 起票した番号を記録した。

## リスクと未決事項

### 未決事項

1. ~~開き方は A と B のどちらにするか~~ → 2026-12-24 利用者が B に決定。
2. ~~版を上げるか~~ → 2026-12-24 利用者が決定。この PR では上げず (1.1.0 のまま)、次に Store に出すときに上げる。

### リスク

- ~~復元で表示されるタブがリモートだと、引数の場所より先にそちらへ接続する。~~ → 2026-12-24 S8 で直した (進捗ログ)。
- 外部のプログラムが `xmemo /ssh:...` を起動すると、利用者の操作なしに SSH の接続が始まる。未知のホスト鍵は必ず尋ねる (既定は `接続しない`) が、既知のホストには、ssh-agent や鍵でそのまま接続する。ファイルを開くだけで、コマンドは実行しない。

## 進捗ログ

- 2026-12-24: issue #28 を起票し、計画を作成。
- 2026-12-24: 利用者が計画を承認 (方式は B、版は 1.1.0 のまま)。
- 2026-12-24 S1: `feature/issue28-cli-remote` を `origin/main` から作成し、計画をコミット。
- 2026-12-24 S2: 完了。`location` 17 件、`instance` 40 件、`tests_files` 65 件が PASS。UTF-8 でない `/ssh:` の引数を動いている xmemo に渡すと、置換文字を含む場所として開こうとして失敗したタブになる (自分が本体のときはエラーのダイアログ)。まれで害が無いので、対策しない。
- 2026-12-24 S3、S4: 完了。結合テストを 10 件足した。途中の引数が、既にある未読み込みか失敗したタブの場所だと、そのタブの読み込みもその場で始まり、最後のタブは待ってから読み込む (断られない)。
- 2026-12-24 S5: 完了。`make lint`、`make test` (memo-core 665 件、rmemo 343 件が PASS、5 件 ignored)、Windows 向けの check と clippy が通った。
- 2026-12-24 S6: 完了。`/code-review` (high) の指摘 5 件。
  - 直した: ダイアログや終了の確認を出している間に別の起動から場所が届くと、読み込みがリモートの操作を占有し、続きの保存が失敗する。`ensure_loaded` で、その間は待つようにした。
  - 直した: 途中の引数が既存の未読み込みか失敗したタブの場所だと、そのタブの読み込みも始まる (S3 の記録)。最後に表示したタブだけを読み込むようにした。
  - S7 で直す: README と PRIVACY.md の記載。
  - 直さない: UTF-8 でない `/ssh:` の引数 (S2 の記録のとおり)。`/./ssh:...` で開いたローカルのファイルが、次の起動でリモートのタブになること (前からある制限で、非スコープ)。
  - 直した後の全件は、memo-core 665 件、rmemo 345 件が PASS。`make lint` と Windows 向けの clippy も通った。
- 2026-12-24 S7: 完了。README、PRIVACY.md (日本語と英語)、CLAUDE.md を直した。前回表示していたタブがリモートなら、前から起動直後に接続していたので、PRIVACY.md の書き方を実際の動きに合わせた。STORE.md は食い違いが無いので変えていない。
- 2026-12-24 S8 の前: 利用者から、`/./ssh:...` で開いたファイルがリモートのタブとして復元される制限は許容できない (直すのが難しければ、`/ssh:` で始まるローカルのファイルを一切扱わないようにする) との指摘。区別が失われるのは `session.json` の読み書きだけで、直すのは難しくなかったので、直した (`location::local_to_text` / `local_from_text`)。隔離したルートに本物の `/ssh:h:/a.txt` を置き、引数で開く、保存、復元を通して、ローカルのままであることを確かめた (一時的なテスト。コミットしていない)。
- 2026-12-24 上の修正の後の全件: memo-core 666 件、rmemo 346 件が PASS。memo-core は 1 回目に `reconnect_gives_up_when_server_gone` が #25 と同じ形で失敗し、流し直して全件 PASS。`make lint` と Windows 向けの clippy も通った。
- 2026-12-24 S8: 利用者が Ubuntu で手順 1〜4 (起動していないとき、動いているとき、混在、誤った表記) を確かめ、正しく動いた。
- 2026-12-24 S8: 利用者の指摘。`xmemo /ssh:host:/path README.md` で、README.md が表示されるのに、起動時に host のパスワードを尋ねた。原因は引数ではなく、前回表示していたリモートのタブの読み込みを、引数を開く前に始めていたこと (元の memo と同じ順)。引数を開いて表示するタブが決まってから始めるように直した。再現するテストを足し、memo-core 666 件、rmemo 347 件、`make lint`、Windows 向けの clippy が通った。
- 2026-12-24 S8: 完了。修正の後、利用者が Ubuntu で、リモートのタブを表示して終了した後に `/ssh:... README.md` で起動しても接続せず、タブを選ぶと接続することを確かめた。Windows の実機と Git Bash では確かめていない。
- 2026-12-25 S9: 完了。PR は https://github.com/cbtks/rmemo/pull/29 。CI は ubuntu、windows、msix が通った。ubuntu の 1 ジョブが `reconnect_gives_up_when_server_gone` (#25 と同じ形) で失敗し、再実行して通った。
- 2026-12-25 S10: 完了。新しい issue は起票しない (利用者が了承)。#25 に、手元の Ubuntu でも 1 回失敗したことをコメントした。

## 改訂履歴

- 2026-12-24 初版
- 2026-12-24 承認に合わせて、方式と版の決定を反映
- 2026-12-24 利用者の指摘により、`session.json` での `/ssh:` で始まるローカルのパスの区別をスコープに入れた
