# issue #2: remote-ssh (SFTP でのリモートファイルの編集) を実装する

- 状態: 完了 (2026-12-09)
- issue: https://github.com/cbtks/rmemo/issues/2
- ブランチ: `feature/issue2-remote-ssh`
- 作成: 2026-12-07

## 背景と目的

元の memo の Windows 版 (cbtks/memo の windows ブランチ `15e9cff`) には remote-ssh がある。`/ssh:[user@]host[#port]:/abs/path` の形の場所を SFTP で読み書きする機能である。#1 では規模が大きいため対象外にした (`docs/issue/1/PLANS.md:188-192`)。この issue で rmemo に移す。

完了の条件は次の 5 つ。

1. 下の「仕様」をすべて実装している。
2. `make lint` が警告なしで通り、`make test` が Ubuntu で全件 PASS する。CI では Ubuntu と Windows の両方で PASS する。
3. Windows 向けのクロスチェック (`cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`) が通る。
4. 利用者が、Ubuntu で本物の sshd を相手にした手動の受け入れ確認 (S19) を承認している。
5. 利用者が、Windows 11 で手動の受け入れ確認 (S20) を承認している。

## 現状の調査結果

### 元の版 (windows ブランチ。`git -C /home/chiba/git/memo show windows:<path>` で読める)

| ファイル | 行数の目安 | 内容 |
|---|---|---|
| `memo/location.py` | 約 180 | 場所の表記の解析と書式化、正規化、`same_place`、`display_name` / `display_full`、`default_newline` |
| `memo/remote.py` | 979 | paramiko の `Transport` を直接使う。主な内容は次のとおり。<br>- 接続、認証、known_hosts、`~/.ssh/config`、ProxyJump<br>- 接続のプール、1 回だけの再接続<br>- 読み込み、原子的な保存、listdir、realpath、canonical |
| `memo/tkui/remote_ui.py` | 約 700 | 主な内容は次のとおり。<br>- 作業スレッドでの実行と C-g での取り消し<br>- 認証とホスト鍵のダイアログ<br>- 開く、保存、再読み込み、終了時の確認<br>- セッション復元の遅延読み込み |
| `memo/tkui/filedialog.py` | 923 | 開くと名前を付けて保存に共通の自作ダイアログ。タブはローカルとリモートの 2 つ (#36) |
| `tests/sftp_server.py` | 435 | paramiko の試験用 SFTP サーバー (下記) |
| `tests/test_location.py` 他 | 約 2,600 (テスト全体) | 約 220 関数ある。内訳は test_location、test_remote、test_tk_remote、test_tk_filedialog |
| `docs/issue/22/PLANS.md`、`docs/issue/36/PLANS.md` | | 設計の決定、非スコープ、既知の制限 |

`tests/sftp_server.py` の作りは次のとおり。

- 127.0.0.1 の空きポートで待ち受ける。
- 一時ディレクトリを根にした POSIX の名前空間を見せる。
- 次の動きを切り替えられる。
  - 認証の方式 (パスワードと公開鍵)
  - posix-rename の有無
  - rename の失敗の注入
  - direct-tcpip (踏み台)
  - 切断

仕様の細部と表示する文言は、下の「仕様」に要約した。原文の `ファイル:行` も添えた。

### rmemo 側 (統合する箇所)

- 文書のパスは、どこでも `Option<PathBuf>` で持っている。
  - `memo-core/src/editor.rs:130` の `Editor.path`
  - `editor/tab.rs:140` の `from_file`、`:177` の `saved`
  - `rmemo/src/dialogs.rs:33` の `PathCb`
  - `session.json` の `TabEntry.path` だけは `String` (`storage.rs:102`)。リモートの場所もそのまま入る。
- ファイルの I/O は `rmemo/src/fileops.rs` と `memo-core/src/textio.rs` に集まっている。
  - `fileops.rs` の主な関数は次のとおり。
    - `open_path` (`:154`)、`read_file` (`:145`)
    - `same_path` / `resolve` (`:47-51`)
    - `disk_state_of` (`:211`)、`do_reload` (`:235`)
    - `write_tab` (`:284`)、`save_tab`
    - 終了時の確認
  - `textio` の `decode_bytes`、`encode_document`、`disk_state` は、バイト列だけで完結する。リモートでもそのまま使える。
  - ローカルに結び付いているのは、`read_text`、`write_text`、`atomic_write_*`、`disk_stamp` だけ。
- 読み込みの大きさに上限は無い。リモートには 20 MB の上限を新しく設ける。
- リモートの場所を壊す箇所が 4 つある。
  - `startup.rs:29` が `abspath` を通す。
  - `instance.rs:284-293` の `build_message` が `abspath` を通す。
  - `instance.rs` の `validate_message` が `normpath` を通す。
  - `session.rs:271` が `resolve` と `is_file` を通す。
  - いまは、`/ssh:` のタブを復元しようとすると「見つからないため復元しませんでした」で捨てる (`storage.rs:13-14` に注記がある)。
- `storage.rs:11-12` の作りでは、未知のキー (Python 版の `remote_last`) は保存のたびに消える。
- 非同期の仕組みは無い。
  - UI はすべて同期の処理で、ワーカースレッドも `invoke_from_event_loop` も使っていない。
  - 後続の処理は `Link::post` (`app.rs:94-130`) で積む。`Rc` / `RefCell` で作ってあり、`Send` ではない。
  - 倣える先例が 1 つある。`startup.rs:39` の `poll_timer` は、100ms ごとに `Server::drain()` を呼ぶ。
- 文字を入力できるダイアログは無い。
  - `ModalDialog` (`ui/dialog.slint`) にはボタンしか無い。
  - 入力欄のあるモーダルの例は、フォントの選択 (`ui/fontdlg.slint:63`) にある。
  - `modal_open()` (`fileops.rs:100`) は、ダイアログを足したらここにも足す。
- C-g (`keyboard-quit`) は `app.rs:1002` の `run_command` で処理する。順は次のとおり。
  1. 検索の取り消し
  2. ミニバッファを閉じる
  3. リージョンの解除
- エコー (`App.echo`) はキーを打つたびに消える (`app.rs:~724`)。
- ファイルのダイアログは rfd 0.18 (`dialogs.rs:~132`)。テストでは `FakeDialogs` に差し替える。
- `osdep::Env` (`osdep.rs:33-70`) は home と環境変数を持つ。`get` は private。`osdep.rs:135` に「リモートの新規文書は LF。範囲外 (issue #2)」の注記がある。
- テストの足場は `rmemo/src/tests.rs:18-100` の `Fixture` と `tests_files.rs:27-120`。
  - データの場所と `Env.home` は一時ディレクトリになる。
  - テストの数は、memo-core が 381 件、rmemo が約 180 件。
- CI の Ubuntu で入れる apt のパッケージに、SSH の C ライブラリは無い。
- 開発機には `/usr/sbin/sshd`、`ssh-agent`、`~/.ssh/id_ed25519` がある。手動の確認に使える。自動のテストでは使わない。

### 候補の crate (2026-12-07 時点の crates.io)

| crate | 版 | 要点 |
|---|---|---|
| `russh` + `russh-sftp` | 0.66.1 / 4.0.0 | すべて Rust で書かれている (tokio の上で async)。主な点は次のとおり。<br>- クライアントとサーバーの両方を持つ。<br>- ssh-agent (Unix のソケット、Windows の名前付きパイプと pageant) に対応する。<br>- `check_known_hosts_path` (ハッシュ化した行も読める)、`channel_open_direct_tcpip`、`posix_rename`、`canonicalize`、`symlink_metadata` がある。<br>- 暗号の実装は、既定が `aws-lc-rs` で、`ring` も選べる。<br>- 関連 crate に `russh-config` (`~/.ssh/config` の解析) がある。 |
| `ssh2` | 0.9.7 | libssh2 のバインディング。<br>- Linux では OpenSSL が要る (`vendored-openssl` を使う手もある)。<br>- サーバーの機能が無いので、自動のテストに本物の sshd が要る。CI の Windows では用意しにくい。 |
| OpenSSH の `ssh` / `sftp` コマンドを呼ぶ | — | `~/.ssh/config` を完全に解釈する。<br>- 認証のプロンプトには askpass が要る。<br>- 出力の解析が壊れやすい。<br>- 自動のテストに本物の sshd が要る。 |

### 関連 issue と PR

- 元の版の #34 (コマンドラインでの `/ssh:...`) は起票されたまま。
- rmemo には、#2 のほかに関連する open issue は無い。

## プロジェクトの流儀

出典は `CLAUDE.md`、`Makefile`、`.github/workflows/ci.yml`、PR #3 の本文、`git log`。

- ビルド: `cargo build --workspace`
- テスト:
  - 全件は `make test` (= `cargo test --workspace`)。
  - 部分実行は `cargo test -p memo-core <名前の一部>` または `cargo test -p rmemo <名前の一部>`。
- 静的確認: `make lint` (fmt --check と clippy `-D warnings`)。コミットの前に通す。
- Windows 向けの確認: `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`
- 実データに触れない:
  - テストと手動の確認では、`RMEMO_DIR` を一時ディレクトリに向ける。
  - **この issue では `~/.ssh` と ssh-agent も実データとして扱う。** テストでは、`Env.home` を一時ディレクトリにし、`SSH_AUTH_SOCK` を渡さない。本物の `~/.ssh/known_hosts` に書き込むテストは作らない。
  - 手動の確認は `RMEMO_DIR=$(mktemp -d) RMEMO_SINGLE_INSTANCE=0 cargo run -p rmemo --` で行う。`~/.ssh` を使う手動の確認は、利用者の承認を得てから行う (S19)。
- 権限: sudo は使わない (この repo には許可リストが無い)。
- コミット:
  - メッセージは日本語。1 行目は要約で、末尾に `(#2)` を付ける。2 行目は空行。
  - 例: `場所の表記 (location) を移植 (#2)`
  - 進捗の記録は `S<n> の結果を記録 (#2)` の形にする。
- PR 本文の構成: `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #2`
- 置き場所:
  - ロジックは GUI に依存しない `memo-core` に置き、画面なしでテストする。
  - キーの処理は `memo-core::keymap` だけで行う。
  - OS ごとの値は `memo-core::osdep` に集め、`Os` と `Env` を引数に取る。
- 元の版との違い: 元の memo の動き、文言、メッセージに合わせる。意図した違いだけを、この PLANS.md の進捗ログと `README.md` の「元の memo との違い」に残す。
- キーを足したら、`README.md` のキー表を直す (テスト `readme_key_tables_match_keymap`)。
- ドキュメント: 利用者向けは `README.md`、開発向けは `CLAUDE.md`。

## 方式

### 決定済み (計画で提案し、2026-12-07 S2 で利用者が承認)

- **場所の型**: memo-core に `enum DocPath { Local(PathBuf), Remote(RemoteLocation) }` を作り、`Editor.path` などを置き換える。
  - 文字列での形は `/ssh:...`。`session.json` の形式は変えない。
  - 文字列のまま `PathBuf` に通す案は採らない。`abspath`、`normpath`、`file_name`、Windows の `\` で壊れるためである。
- **非同期**: リモートの操作は、ワーカースレッド 1 本で実行する。
  - そのスレッドは tokio の current_thread のランタイムを持つ (russh を選んだ場合)。
  - 結果は `Send` な enum にして mpsc で送る。UI 側は `slint::Timer` で受け取り、`Link` に流す (`poll_timer` と同じ作り)。
  - 同時に動かす操作は 1 つだけにする (元の版と同じ)。
  - C-g は取り消しの合図を送る。取り消した操作の結果は捨てる。
- **認証の入力**: `Dialogs` に `ask_secret(kind, prompt, cb)` を足す。
  - 本物は `dialog.slint` に新しく作る入力欄付きのモーダル (`InputType.password`) で、`FakeDialogs` は答えのキューを持つ。
  - ホスト鍵の確認は、既存の `choose` を使う。
- **テスト用の SFTP サーバー**: Rust で、元の `tests/sftp_server.py` と同じ機能のものを作る (russh を選んだ場合は russh のサーバーと russh-sftp のサーバーを使う)。
  - memo-core の feature `testkit` の後ろに置き、rmemo の dev-dependency からも使う。
  - ローカルのループバックで動くので、CI の Ubuntu と Windows の両方で動く。
- **`~/.ssh/config` の解析**: `russh-config` は使わず、memo-core に自前のパーサーを置く (S2 で追加)。
  - 理由: `russh-config` は Host の一覧を返せない。行末のコメント、`=` の区切り、`Include` を扱えない。環境変数で隔離できない (`parse_home`)。
- **版の固定**: `russh` と `russh-sftp` は `=` で固定する (S2 で追加)。CLAUDE.md に、Slint と同じ注記を足す。
- **nodelay**: クライアントの `client::Config` と、テスト用サーバーの `server::Config` の両方で、`nodelay: true` にする。両方で設定しないと、1 回の操作に約 43ms かかった (S2 で判明)。

### 決定 (2026-12-07 S2 で利用者が決定)

- A: **(1) 両方の OS で使う。**
- B: **(1) russh 0.66.1 + russh-sftp 4.0.0。**
- D: **ring** (`default-features = false`)。features は `ring`、`flate2`、`cipher-aes-ctr`、`cipher-aes-gcm`、`kex-dh`、`kex-ecdh`、`key-ecdsa`、`key-rsa`、`key-encryption`、`hash-sha1`。
- C: **(1) 自作のダイアログ** (ローカルとリモートのタブ。rfd をやめる)。
- Windows 向けのクロスチェック: 利用者が `gcc-mingw-w64-x86-64` を導入する。ring は C のコードを含むので、mingw のコンパイラが要る。CLAUDE.md の手順に書き足す (S18)。

比べた候補 (記録として残す):

| 論点 | 候補 | 推奨 |
|---|---|---|
| A. Ubuntu 版でも使えるようにするか | (1) 両方の OS で使う。<br>(2) Windows 版だけにする (元の版と同じ)。 | **(1)**。CLAUDE.md の方針「OS 差は新規文書の改行だけ」に合う。実装は OS に依存しないので、手間はほぼ増えない。 |
| B. SSH の crate | (1) russh + russh-sftp。<br>(2) ssh2 (libssh2)。<br>(3) OpenSSH のコマンドを呼ぶ。 | **(1)**。主な理由は次の 3 つ。<br>- すべて Rust で書かれ、C の依存が無い。<br>- サーバーがあるので、自動のテストを両方の OS の CI で動かせる。<br>- エージェントは Windows の名前付きパイプにも対応している。<br>欠点は 3 つ。tokio が依存に入る。aws-lc-rs のビルドに cmake か NASM が要ることがある (`ring` に替えれば避けられる)。API の変更が多い。 |
| C. ファイルのダイアログ | (1) 元の版と同じ、自作のダイアログにする (Slint)。ローカルとリモートのタブを持ち、rfd をやめる。<br>(2) ローカルは rfd のまま使う。リモートだけの自作ダイアログを足し、「開く」のときにどちらかを選ばせる。<br>(3) リモートは場所の文字列をミニバッファに打って開く。ダイアログは作らない。 | **(1)**。元の版 (#36) に合わせる。両方の OS で同じ動きになる。規模はいちばん大きく、元の版で 923 行ある。(2) は操作が元の版と変わる。(3) はリモートの一覧が無く、元の版の機能に届かない。 |
| D. `aws-lc-rs` と `ring` (B が (1) のとき) | 既定 (aws-lc-rs) か ring か | **ring**。機能は同じ。Windows (MSVC) で NASM が要らない。サイズの差は約 0.15 MB (S2)。 |

## 仕様

元の版に合わせる。表示する文言は、元のソースから一字一句写す (下の各行の出典を参照)。違いは「元の版との違い」に挙げたものだけにする。

### 場所の表記 (`windows:memo/location.py`)

- 形式は `/ssh:[user@]host[#port]:/abs/path`。
  - IPv6 は `[::1]` と書く。ポートは 1〜65535 で、ASCII の数字だけを使う。
  - パスは `/` で始め、`posixpath.normpath` と同じ規則で正規化する。
- `port=None` と `#22` は、別の値として持つ。比べるときは同じものとみなす。
- エラーの文言は `location.py:36-122` の 13 種類。
- タブの名前は basename (ルートなら `/`)。`display_full` は `[user@]host[#port]:path`。
- 新しく作る文書の改行は、リモートなら LF。ローカルは OS の既定 (Ubuntu は LF、Windows は CRLF)。
- ローカルとリモートの間で名前を付けて保存しても、元の改行を保つ。

### 接続 (`windows:memo/remote.py`)

- 時間の制限は、接続、バナー、認証がそれぞれ 10 秒。SFTP の 1 回の応答待ちが 30 秒。keepalive は 30 秒。
- `~/.ssh/config` で解釈するのは、`HostName`、`User`、`Port`、`IdentityFile`、`ProxyJump`、`ProxyCommand` だけ。
  - `ProxyCommand` に `none` 以外が書いてあれば、エラーにする。
  - ファイルのダイアログの接続先の一覧は `config_hosts()` で作る。ワイルドカードは除き、定義の順に並べる。
- ProxyJump はカンマ区切りで、何段でもよい。
  - 各段の書式は `[ssh://][user@]host[:port]`。
  - 各段ごとに、config で解決し、ホスト鍵を確かめ、認証する。
- 認証の順 (`remote.py:499-584`):
  1. none
  2. ssh-agent の鍵。署名に失敗して接続が壊れたら、その鍵を除いて接続し直す。
  3. 暗号化されていない鍵ファイル。`IdentityFile` を使う。無ければ `id_ed25519`、`id_ecdsa`、`id_rsa`、`id_dsa` の順に探す。
  4. 暗号化された鍵。パスフレーズを最大 3 回尋ねる。
  5. パスワード。最大 3 回尋ねる。
  - 秘密の値は保存せず、ログにも出さない。
- ホスト鍵:
  - 照合に使う名前は、port 22 なら `HostName`、それ以外なら `[HostName]:port`。
  - `known_hosts` はハッシュ化した行も読む。追記は平文で、ファイルは 0600、ディレクトリは 0700 にする。
  - 未知のホストは、`choose` で確かめる。
    - ボタンは「接続して記録」と「接続しない」で、既定は「接続しない」。
    - 文言は `remote_ui.py:212-220`。
  - 鍵が一致しなければ、3 行のメッセージを出して拒否する。上書きの手段は用意しない。
  - known_hosts にある鍵の種類だけを受け入れる。
- 接続の使い回し:
  - 接続のプールのキーは `(host 小文字, user, port or 22)`。config で解決する前の字面で作る。
  - `EOFError` と切断のときに限り、1 回だけ接続し直す。
  - 応答待ちの時間切れのときは、その接続を閉じる。
- 認証の入力のダイアログ:
  - 見出しは「パスフレーズ」または「パスワード」。入力は `*` で隠す。ボタンは「OK」と「キャンセル」。
  - Esc と C-g は取り消し。

### ファイルの操作

- 読み込み:
  - 20 MB まで。stat の size と、読んだあとの長さの 2 段で確かめる。
  - 文字コードは `textio::decode_bytes` (UTF-8 → CP932) で判定する。
- 外部での変更の検知:
  - mtime (秒の単位) と size を `DiskStamp` で比べる。
  - 確かめるのは、再読み込み、保存の直前、終了時。
- 同じファイルかの判定:
  - `canonical`: config で解決した host、user、port を使う。
  - `realpath`: SFTP の realpath を使う。ファイルが無ければ、親を realpath してから名前を付け足す。
- 原子的な保存 (`remote.py:914-979`):
  1. symlink なら、リンク先を解決する。
  2. 一時ファイル `.tmp-<hex8>.part` を作り、0600 にしてから書く。
  3. 既存のファイルなら、書けるかを `_check_writable` の規則で確かめる (読み取り専用なら拒否する)。
  4. 元の mode に戻す。新規なら 0644 にする。
  5. posix-rename で置き換える。
     - 使えない (EOPNOTSUPP / ENOSYS) と分かったら、その接続では使わない。
     - 代わりに、既存のファイルを `.bak-<hex4>` に退避してから rename し、失敗したら元に戻す。
  6. 一時ファイルは、どの失敗のときも消す。
- 一覧:
  - ディレクトリを先に、`casefold` した名前の順に並べる。
  - ドットで始まるものも出す。先頭に `..` を付ける。

### 非同期と取り消し (`windows:memo/tkui/remote_ui.py`)

- 同時に動かせるのは 1 つだけ。動いている間は `BUSY_MSG` を出す。
- 進捗の文言 (例:「{host} に接続しています...」「読み込んでいます: {X}」) と、完了と失敗の文言は、`remote_ui.py` から写す。
- C-g の動き:
  - 動いている操作を取り消し、「リモートの操作を取り消しました」と出す。
  - 優先の順位は、`keyboard-quit` の分岐のいちばん先にする。Windows のキー表の ESC も同じ。
- 開いたあとの動き:
  - 字面か real が同じタブがあれば、そのタブに移って読み直す。
  - 空の無名タブは置き換える。

### 保存、再読み込み、終了

- 保存の直前の判定:
  - changed なら、「上書き保存」「キャンセル」で確かめる。
  - missing なら、無名タブに移して「ファイルが削除されました」と出す。
- 保存に失敗したときは、3 択で尋ねる。
  - 選択肢は「再試行」「ローカルに名前を付けて保存」「キャンセル」。
  - 本文は「変更は失われていません。」。
- 名前を付けて保存で、ほかのリモートのタブと同じ場所になるときは断る。
- 終了するときは、非同期の保存が終わるのを待つ。失敗してキャンセルしたら、終了しない。
- リモートのタブは自動保存しない。

### セッションの復元

- `session.json` のタブは `{"path": "/ssh:...", "untitled": false, "cursor": N}`。
- トップレベルに `remote_last` を持つ。
  - 中身は `{host, dir, tab, local_dir}`。
  - 何も覚えていなければ書かない。
  - 元の版の古い形も読む。
- 起動したときは接続しない。リモートのタブは「未読み込み」で作り、本文にプレースホルダを出す (`editor.py:203-204`)。
- 未読み込みのタブを表示したときに読み込む。失敗したら次のようにする。
  - タブの中に理由と「再試行」のボタンを出す。
  - エコーに「読み込めません: ...」と出す。
- 未読み込みのタブの扱い:
  - 保存できない (`NOT_LOADED_MSG`)。
  - 閉じても確認を出さない。
  - 外部での変更を確かめない。
  - ステータスバーの文字コードは空にする。
- 場所の書き方が不正なら、「場所が不正なため復元しませんでした: ...」と出す。

### ファイルのダイアログ (決定 C (1)。`windows:memo/tkui/filedialog.py`)

- 開くと名前を付けて保存に共通。
  - タブは「ローカル」と「リモート」。Ctrl+Tab で切り替える。
  - 共通の部品は、ファイル名の欄、種類、状態の表示、ボタン。
- ローカルのタブ:
  - 場所の欄と、一覧 (`..`、ディレクトリを先、ディレクトリの末尾に区切りの文字) がある。
  - Windows ではドライブを選べる。隠しファイルとシステムのファイルは除く。
  - `.txt` の補い方の規則と、上書きの確認がある。
- リモートのタブ:
  - 接続先 (`config_hosts()` と自由入力)、「接続」、場所の欄、一覧がある。
  - `~` か空ならホームを開く。
  - 決めるときは、一覧で確かめられない場所だけサーバーで stat する。
  - `.txt` は補わない。
- 一覧を取得している間は、ダイアログの状態の表示に進捗を出す。
- Esc と C-g の動き:
  - ダイアログが始めた操作だけを取り消し、ダイアログを閉じる。
  - 閉じるときに `remote_last` を更新し、セッションを保存する。
- 名前を付けて保存の初期の状態 (`fileops.py:105-127`):
  - リモートのタブで呼んだら、リモートのタブで、そのファイルの親から始める。
  - ローカルのタブで呼んだら、ローカルのタブで始める。
  - 無名のタブで呼んだら、最後の状態から始める。

### その他

- ステータスバーとタブ:
  - ステータスバーの右に、リモートの場所 (`display_full`) を出す。ローカルのタブでは出さない。
  - タブのツールチップには `display_full` を出す。
  - ウィンドウの見出しは `rmemo — {*name}` のまま。
- プレビュー:
  - リモートの Markdown もプレビューできる。
  - 一時ファイルの名前は、場所の文字列から作る。
  - 相対パスの画像は出ない (元の版と同じ制限)。
- `RMEMO_DEBUG=1` のキーの記録: 認証の入力のダイアログが開いている間は、打った文字を `error.log` に書かない。

### 元の版との違い (意図したもの)

- Ubuntu でも使える (決定 A)。
- paramiko が無いとき (`RemoteUnavailable`) の動きは無い。必ず組み込むため。
- C-g で取り消したとき、待っている I/O を実際に中断できる。元の版は、時間切れまで作業スレッドが残った。
  - 文言と、その後の動き (結果を捨てる) は同じ。
- `gcguard` は要らない (Python と Tk に固有の問題への対策のため)。

## スコープ

### 対象

- 上の「仕様」のすべて (決定 A〜D に従う)。
- 元の版の test_location、test_remote、test_tk_remote、test_tk_filedialog のうち、GUI に依存しないもの。Slint で再現できるものも移す。
- README、CLAUDE.md の更新。

### 非スコープ

- **コマンドラインと二重起動の転送での `/ssh:...`**: 元の版でも非スコープで、別の issue (#34) になっている。
  - 決定 (2026-12-07 利用者): 元の版と同じく、ローカルのパスとして扱う (いまの動きを変えない)。
- **ProxyCommand**: 元の版でも対応していない。エラーで知らせる。
- **`~/.ssh/config` の、上の 6 つ以外のキー** (`Match`、`Include`、`IdentitiesOnly`、`UserKnownHostsFile` など): 元の版と同じ。
- **外部での変更の自動の検知** (フォーカスが戻ったときや定期的に確かめる): ローカルでも行っていない。
- **ホスト鍵の不一致を、上書きして受け入れる手段**: 元の版でも無い。known_hosts を手で直す。
- **一覧の列、並べ替え、新しいフォルダー、名前の変更、削除、隠しファイルの表示の切り替え**: 元の #36 でも非スコープだった。
- **複数のリモート操作を同時に動かすこと**: 元の版でも 1 つだけ。
- **SSH 以外のリモート (FTP、WebDAV など)**: issue の範囲外。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業:
  - `git switch main && git pull --ff-only` を実行する。
  - `git switch -c feature/issue2-remote-ssh` を実行する。
  - `docs/issue/2/PLANS.md` をコミットする。メッセージは `remote-ssh の対応計画を追加 (#2)`。
- 完了条件: `git status` がクリーンで、`feature/issue2-remote-ssh` にいる。

### S2. 方式の試作と決定  [x] 完了
- 担当: general-purpose (試作) とメイン (結果の提示)
- 依存: S1
- 対象:
  - 試作は `/tmp/claude-1000/...` のスクラッチ (scratchpad) か、`crates/` の外に作る。リポジトリには入れない。
- 作業:
  1. russh 0.66 と russh-sftp 4 で、試作のプログラムを作る。次のことを確かめる。
     - 同じプロセスの中で russh のサーバーと russh-sftp のサーバーを立て、クライアントから接続できる。
       - パスワード認証と公開鍵認証ができる。
       - stat、read、write、`posix_rename`、`canonicalize`、`read_dir`、`symlink_metadata`、`set_metadata` (chmod) が動く。
     - `check_known_hosts_path` で、ハッシュ化した行を照合できる。照合の名前が `[host]:port` の形になる。
     - `channel_open_direct_tcpip` で得たストリームの上に、もう 1 段の SSH を張れる (ProxyJump)。
     - 暗号化された鍵 (ed25519) をパスフレーズで読める。
     - エージェントのクライアントの API がある (Unix は `SSH_AUTH_SOCK`、Windows は名前付きパイプ)。
     - C-g の取り消しの代わりに、`tokio::select!` で、待っている read を中断できる。
     - `russh-config` で、仕様の 6 つのキーと Host の一覧を得られるか。足りなければ自前で解析する。
     - ビルドの要件:
       - 既定 (aws-lc-rs) と `ring` で、`cargo build` が通るか。
       - `cargo check --target x86_64-pc-windows-gnu` が通るか。
       - CI の apt に足すパッケージが要るか。
       - release のバイナリがどれだけ大きくなるか。
  2. 結果を表にして、未決 A〜D と「決定済み (この計画での提案)」の 4 項目を、利用者に示す。
  3. 決定を、「方式」節と進捗ログに書く。B が (1) 以外になったら、S5 から S7 の作業を、その crate に合わせて書き直す。テスト用のサーバーが作れない場合は、本物の sshd を使う統合テストに変え、`#[ignore]` にする。
- 完了条件: 未決 A〜D がすべて「決定」になり、PLANS.md に記録してコミットした。
- ⏸ 利用者確認: 未決 A〜D と、提案した 4 項目 (場所の型、非同期、認証の入力、テスト用のサーバー) の決定。

### S3. memo-core: location、DocPath、osdep  [x] 完了
- 担当: general-purpose
- 依存: S2
- 対象:
  - `crates/memo-core/src/location.rs` (新規)
  - `osdep.rs`
  - `lib.rs`
- 作業:
  - `RemoteLocation { user: Option<String>, host: String, port: Option<u16>, path: String }` を作る。
    - 次のものを `windows:memo/location.py` から移す。
      - `parse` / `Display`
      - `normalize_remote_path`
      - 検証の規則
      - `same_place`
      - `display_name` / `display_full`
    - エラーの文言は、13 種類を一字一句同じにする。
  - `enum DocPath { Local(PathBuf), Remote(RemoteLocation) }` を作る。
    - `DocPath::parse(&str)` は、`/ssh:` で始まるならリモートとして解析する。
    - `Display` は、`session.json` に書く文字列にする。
    - `file_name()` は、タブの名前に使う。
    - `is_remote()` を持つ。
  - `osdep` に次のものを足す。
    - `ssh_dir(os, &Env)`: `Env.home/.ssh` を返す。
    - `ssh_auth_sock(&Env)`: Unix のときだけ。
    - `default_newline_for(os, &DocPath)`: リモートなら LF。
    - `osdep.rs:135` の注記を直す。
  - テスト: `tests/test_location.py` の表を移す。次のものを含める。
    - parse して書式化して戻る往復 8 件
    - 不正な表記 24 件
    - 表示
    - `same_place`
    - `default_newline`
- 完了条件: `cargo test -p memo-core location` と `cargo test -p memo-core osdep` が PASS し、`make lint` が通る。

### S4. memo-core: ssh_config  [x] 完了
- 担当: general-purpose
- 依存: S3
- 対象: `crates/memo-core/src/sshconfig.rs` (新規。自前のパーサー。S2 の決定により russh-config は使わない)
- 作業:
  - 次の解決を、元の `remote.py:309-351` と同じ結果になるように作る。
    - `HostName`、`User`、`Port`、`IdentityFile` (`~` を展開する)
    - `ProxyJump` (`none` なら無効)
    - `ProxyCommand` (`none` 以外ならエラー)
    - 規則は paramiko の `SSHConfig` に合わせる。Host のパターンは `* ? !` を使い、最初に一致した値を使う。
  - `config_hosts()` を作る (ワイルドカードを除き、定義の順、`#` から後を無視し、`"` を外す)。
  - `parse_hop(spec)` を作る (`[ssh://][user@]host[:port]`、IPv6 は `[::1]:22`)。
  - 文言 (`~/.ssh/config を読めません: ...` など) は、元の版と同じにする。
  - テスト: test_remote.py の config と `_parse_hop` の部分を移す。
- 完了条件: `cargo test -p memo-core sshconfig` が PASS する。

### S5. memo-core: テスト用の SFTP サーバー (testkit)  [x] 完了
- 担当: general-purpose
- 依存: S2
- 対象:
  - `crates/memo-core/src/remote/testkit.rs` (新規)
  - `memo-core/Cargo.toml` (feature `testkit`)
  - `rmemo/Cargo.toml` の dev-dependency (`memo-core = { features = ["testkit"] }`)
- 作業:
  - `tests/sftp_server.py` と同じ機能を Rust で作る。
    - 127.0.0.1 の空きポートで待ち受ける。
    - 一時ディレクトリを根にした POSIX の名前空間を見せる。
    - 次のものを切り替えられるようにする。
      - パスワードと公開鍵
      - posix-rename の有無
      - rename の失敗の注入
      - stat のフック
      - direct-tcpip (踏み台)
      - 強制的な切断
    - Unix ではパーミッション (mode) を本物のファイルで持つ。Windows では、テストのために、mode を仮想の表として持つ。
  - フィクスチャ `SftpEnv` を作る。中身は次のとおり。
    - サーバー
    - ホスト鍵
    - クライアントの鍵
    - 一時の `home/.ssh` (config と known_hosts)
    - それを指す `Env`
  - 本物の `~/.ssh` と `SSH_AUTH_SOCK` には触れない。
- 完了条件: `cargo test -p memo-core --features testkit testkit` で、試験用のサーバーに接続して読み書きできるテストが PASS する。

### S6. memo-core: remote の接続と認証  [x] 完了
- 担当: general-purpose
- 依存: S4、S5
- 対象: `crates/memo-core/src/remote/{mod.rs,connect.rs,auth.rs,hostkey.rs}` (新規)
- 作業:
  - 秘密と確認の入力を、trait `Prompter` で受け取る (`ask_secret(kind, prompt) -> Option<String>`、`confirm_host_key(name, key_type, fingerprint) -> bool`)。秘密は使ったら消す (`zeroize` を使うかは S6 で判断し、進捗ログに残す)。
  - 仕様の「接続」節をすべて実装する。
    - 時間の制限
    - 認証の順と回数
    - エージェントの鍵が失敗したときの接続し直し
    - ホスト鍵の照合と追記
    - 鍵の種類の制限
    - ProxyJump の各段
    - プールと、1 回だけの再接続
    - `abort_connecting`
  - ログに出す文言を移す (秘密と本文はログに出さない)。ログの出し先は、rmemo の `errlog` に渡す callback にする。
  - テスト: test_remote.py の次の部分を移す。
    - known_hosts
    - 認証
    - config
    - ProxyJump
    - 接続の使い回し
    - 再接続
    - ログに秘密が出ないこと
- 完了条件: `cargo test -p memo-core --features testkit remote` が PASS する。

### S7. memo-core: remote のファイル操作  [x] 完了
- 担当: general-purpose
- 依存: S6
- 対象:
  - `crates/memo-core/src/remote/fs.rs` (新規)
  - `textio.rs` (`DiskStamp` を SFTP の属性から作る関数)
- 作業:
  - 次のものを実装する。
    - `read` / `read_with_stamp` (20 MB を 2 段で確かめる。`decode_bytes` を使う)
    - `disk_stamp`
    - `write` (原子的な保存。仕様のとおり)
    - `listdir`、`home`、`realpath`、`resolve`、`canonical`
    - エラーの対応 (`NotFound`、`PermissionDenied`、`TooLarge` など。文言は元の版と同じにする)
  - 保存は、`encode_document` で作ったバイト列を書く。
  - テスト: test_remote.py の次の部分を移す。
    - 読み書き
    - CP932
    - 20 MB を超えるファイル
    - 権限の保持
    - 一時ファイルの mode
    - symlink
    - posix-rename が無いとき
    - 置き換えの失敗
    - 読み取り専用の拒否 (所有者、グループ、root、uid が不明)
    - listdir の順
    - stamp
- 完了条件: `cargo test -p memo-core --features testkit remote` が PASS する。

### S8. memo-core: リモート操作の実行器  [x] 完了
- 担当: general-purpose
- 依存: S6
- 対象: `crates/memo-core/src/remote/worker.rs` (新規)
- 作業:
  - ワーカースレッドを 1 本作る。tokio のランタイムはその中に閉じ込め、UI 側には見せない。
  - `start(job) -> Result<OpId, Busy>` で操作を始め、`cancel()` で取り消す。結果は `try_recv()` で受け取る。
  - `Prompter` への問い合わせは、イベント (`NeedSecret` / `NeedHostKey`) として UI 側へ送る。答えは返信のチャネルで受け取る。取り消されたら None にする。
  - 取り消した操作の結果は捨てる。確立済みの接続は閉じない。
  - テスト:
    - 同時に 1 つだけ動くこと
    - 取り消し (認証を待っている間と、読み込んでいる間)
    - 遅れて来た結果を捨てること
    - プロンプトの往復
- 完了条件: `cargo test -p memo-core --features testkit worker` が PASS する。

### S9. memo-core: editor と storage を DocPath に対応させる  [x] 完了
- 担当: general-purpose
- 依存: S3
- 対象:
  - `editor.rs`
  - `editor/tab.rs`
  - `editor/tests.rs`
  - `storage.rs`
  - `preview.rs`
- 作業:
  - `Editor.path` を `Option<DocPath>` に変える。`from_file`、`saved`、`title`、`display_title` を合わせる。
  - 未読み込みのタブの状態 (`LoadState { Unloaded, Loading, Waiting, Failed(String), Loaded }` と `pending_cursor`) と、そのプレースホルダの本文を足す。
  - `new_file_newline` を DocPath に合わせる。
  - `storage::Session` に `remote_last: Option<RemoteLast>` を足し、読み書きする (古い形も読む)。
  - `storage.rs:11-14` の注記を直す。
  - preview の一時ファイルの名前は、DocPath の文字列から作る。
  - 既存のテストを合わせ、次のテストを足す。
    - `remote_last` の往復
    - Python 版が書いた session.json を読み、書き戻すと同じになること (`remote_last` を含む)
- 完了条件: `cargo test -p memo-core` が全件 PASS し (rmemo はまだビルドできなくてよい)、`make lint` が memo-core で通る。

### S10. UI: 実行器の結線、認証のダイアログ、C-g、進捗の表示  [x] 完了
- 担当: general-purpose
- 依存: S8、S9
- 対象:
  - `rmemo/src/app.rs`
  - `rmemo/src/remote_ui.rs` (新規)
  - `rmemo/src/dialogs.rs`
  - `ui/dialog.slint`
  - `ui/main.slint`
  - `fileops.rs` (`modal_open`)
  - `keys.rs` / `errlog.rs` (`RMEMO_DEBUG` のキーの記録を止める)
- 作業:
  - まず rmemo を S9 の DocPath でビルドが通るように直す (ローカルの動きは変えない)。
  - `Services` に実行器を足す。`slint::Timer` (30〜100ms) で結果とプロンプトを受け取り、`Link` に流す。操作が動いている間だけ回す。
  - `Dialogs::ask_secret` を作る。
    - 本物は、入力を隠すモーダルで作る (`modal_open` に足す)。
    - `FakeDialogs` には `secret_answers` と、記録の場所を足す。
  - ホスト鍵の確認は `choose` で作る。
  - `keyboard-quit` の先頭で、リモートの操作を取り消す。ESC のキー表でも同じにする。
  - 進捗の文言は、元の版に合わせる (未決事項 3 の決定)。キーを打つと消え、次の進捗か、完了の文言で置き換わる。
  - `RMEMO_DEBUG` が有効でも、認証のダイアログに打った文字は記録しない。
- 完了条件: `cargo build --workspace` と、既存の `make test` が全件 PASS する。追加したプロンプトと取り消しのテストも PASS する。

### S11. UI: 開く、保存、再読み込み、終了、表示  [x] 完了
- 担当: general-purpose
- 依存: S7、S10
- 対象:
  - `fileops.rs`
  - `remote_ui.rs`
  - `tabs.rs`
  - `view.rs`
  - `ui/main.slint` (ステータスバーの場所の欄、タブのツールチップ)
  - `preview_ui.rs`
  - `startup.rs`
  - `instance.rs`
- 作業:
  - 仕様の「非同期と取り消し」と「保存、再読み込み、終了」をすべて作る。具体的には次のとおり。
    - `open_location`
    - 同じ場所の判定 (字面と real)
    - 保存の直前の判定
    - 保存に失敗したときの 3 択
    - 名前を付けて保存での重複の拒否
    - 終了時に保存を待つこと
    - 外部での変更の検知
    - 自動保存の対象外にすること
  - ローカルの `same_path` は、リモートを含むときは false を返す。
  - コマンドラインと二重起動の `/ssh:` の引数は、決定 (元の版と同じ) に従い、ローカルのパスとして扱う。`startup.rs` と `instance.rs` は変えない。
  - テスト (`rmemo/src/tests_remote.rs`、新規): test_tk_remote.py の、開くと保存に関わる部分を、testkit のサーバーを相手に移す。
- 完了条件: `cargo test -p rmemo tests_remote` が PASS する。

### S12. UI: セッションの復元と遅延読み込み  [x] 完了
- 担当: general-purpose
- 依存: S11
- 対象:
  - `session.rs`
  - `remote_ui.rs`
  - `ui/main.slint` (未読み込みのタブの本文と「再試行」のボタン)
- 作業:
  - 仕様の「セッションの復元」を作る。
    - 起動時は接続しない。
    - タブを表示したら読み込む (ほかの操作が動いていれば、200ms 後にやり直す)。
    - 失敗したら、理由と「再試行」を出す。
    - C-g で取り消したら「取り消しました」と出し、再試行できるようにする。
    - 未読み込みのタブの制約を守る。
  - テスト: test_tk_remote.py の、復元に関わる部分を移す。
- 完了条件: `cargo test -p rmemo tests_remote` が PASS する。

### S13. UI: ファイルのダイアログ  [x] 完了
- 担当: general-purpose
- 依存: S12
- 対象: 決定 C (1) に従う。
  - `rmemo/src/filedialog.rs` (新規)
  - `ui/filedialog.slint` (新規)
  - memo-core に一覧の GUI 非依存の部分 (`localfs.rs`。元の `localfs.py` に当たる)
  - `dialogs.rs`
- 作業:
  - 仕様の「ファイルのダイアログ」をすべて作る。
  - `Dialogs::open_file` / `save_file` を、`DocPath` を返す形に変える。
  - 本物の実装は、自作のダイアログに差し替える (rfd を外すかは S2 の決定に従う)。
  - キーの処理は keymap に置く。ダイアログの中のキー (Ctrl+Tab など) を README に書くかは、元の版に合わせる。
  - テスト (`rmemo/src/tests_filedialog.rs` と memo-core の `localfs`): test_tk_filedialog.py と test_localfs.py を移す。
- 完了条件: `cargo test -p rmemo tests_filedialog` と `cargo test -p memo-core localfs` が PASS する。

### S14. Windows 向けの確認と CI  [x] 完了
- 担当: general-purpose
- 依存: S13
- 対象:
  - `.github/workflows/ci.yml` (S2 で、足すパッケージが要ると分かった場合だけ)
  - `#[cfg(windows)]` のコード
- 作業:
  - `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings` が通るようにする。
  - Windows でのエージェント (名前付きパイプ) と、`%USERPROFILE%\.ssh` の解決を確かめる。
  - push する前に、ブランチの CI を回す。push は S1 のブランチへ行い、PR はまだ作らない。
- 完了条件: クロスチェックが通る (利用者が `gcc-mingw-w64-x86-64` を導入したあと)。
- ⏸ 利用者確認: CI のために作業ブランチを push してよいか (初回だけ)。

### S15. テスト全件と静的確認  [x] 完了
- 担当: メイン
- 依存: S14
- 作業: `make lint`、`make test`、`cargo test -p memo-core --features testkit` を実行する。CI の結果を確かめる。
- 完了条件: すべて PASS し、CI も Ubuntu と Windows の両方で成功する。失敗があれば、原因のステップに戻る。

### S16. 性能の確認  [x] 完了
- 担当: メイン (計画では general-purpose。小さいので自分で行った)
- 依存: S15
- 対象: `rmemo/src/tests_perf.rs` (`#[ignore]`)
- 作業: testkit のサーバー (ループバック) を相手に、20 MB に近いファイルを読む時間と保存する時間を測る。
- 完了条件: 測った結果を進捗ログに書いた。目安は、それぞれ数秒以内 (ループバックでの値)。大きく超える場合は、利用者に報告する。

### S17. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S16
- 作業:
  - main との差分をレビューする。指摘は直すか、直さない理由を進捗ログに残す。
  - 特に次の点を見る。
    - 秘密が残らないこと (ログ、`error.log`、メモリ)
    - known_hosts の扱い
    - 一時ファイルの後片付け
- 完了条件: 未対応の指摘が無い。直した場合は S15 をもう一度実行し、全件 PASS する。

### S18. ドキュメント  [x] 完了
- 担当: general-purpose
- 依存: S17
- 対象:
  - `README.md`
    - `:20`、`:325`、`:340` の「remote-ssh は無い」を直す。
    - 使い方の節を足す: 場所の書き方、認証、known_hosts、制限。
    - 「元の memo との違い」を足す。
  - `CLAUDE.md` (モジュールの表、テストで `~/.ssh` に触れないこと、`testkit` の feature)
- 完了条件: README の記述が実装と一致する。`readme_key_tables_match_keymap` が PASS する。

### S19. Ubuntu での手動の受け入れ確認  [x] 完了
- 担当: メイン (手順書を作る) と利用者 (確かめる)
- 依存: S18
- 作業:
  - 確かめる項目の一覧を作り、利用者に渡す。主な項目は次のとおり。
    - localhost の sshd で、エージェント、鍵、パスフレーズ、パスワードの各方式
    - 未知のホストと、鍵が一致しないとき
    - ProxyJump (2 段)
    - 開く、保存、外部での変更、読み取り専用
    - C-g
    - オフラインのときの復元
    - ファイルのダイアログ
    - IME で認証の入力欄に打てること
  - データは `RMEMO_DIR=$(mktemp -d)` で隔離する。`~/.ssh` と ssh-agent は、利用者の判断で使う (一時の `HOME` で試す手順も添える)。
  - 見つかった不具合は直して、確かめ直す。
- 完了条件: 利用者が承認した。
- ⏸ 利用者確認: 受け入れの可否。本物の `~/.ssh` を使ってよいか。

### S20. Windows 11 での手動の受け入れ確認  [x] 完了
- 担当: 利用者 (メインが手順書を作る)
- 依存: S19
- 作業:
  - S19 と同じ項目を確かめる。加えて次のことを確かめる。
    - Windows の OpenSSH エージェント (名前付きパイプ)
    - `%USERPROFILE%\.ssh`
    - ローカルの新規文書が CRLF で、リモートの新規文書が LF であること
    - ドライブの選択
  - 結果は `docs/issue/2/WINDOWS-REPORT.md` に記録する (#1 の形に倣う)。
- 完了条件: 利用者が承認した。
- ⏸ 利用者確認: 受け入れの可否。

### S21. PR の作成  [x] 完了
- 担当: メイン
- 依存: S20
- 作業:
  - コミットを整理する (日本語、末尾に `(#2)`)。
  - push して、PR を作る。
    - 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #2` の順にする。
    - テストの件数、性能、`/code-review` の結果、手動の確認の結果を書く。
- ⏸ 利用者確認: push と PR の作成の前に、コミットの一覧と PR 本文の案を示して承認を得る。
- 完了条件: PR の URL を進捗ログに書いた。

### S22. 後始末  [x] 完了
- 担当: メイン
- 依存: S21
- 作業:
  - 次のものについて、issue にするかを利用者に確かめる。
    - 非スコープの項目 (コマンドラインの `/ssh:`、ProxyCommand、自動の検知など)
    - 作業中に見つけた別件
  - 承認されたものを起票する。
  - `状態:` を `完了 (YYYY-MM-DD)` にする。
- ⏸ 利用者確認: 起票する項目。
- 完了条件: 起票した issue の番号を記録した。

## リスクと未決事項

### 未決事項

1. ~~未決 A〜D~~ → 2026-12-07 S2 で決定 (「方式」節)。
2. ~~コマンドラインと二重起動での `/ssh:` の引数~~ → 2026-12-07 S2 で決定。(a) 元の版と同じく、ローカルのパスとして扱う。
3. ~~進捗の文言がキー入力で消えない仕組み~~ → 2026-12-07 S10 で確かめた。元の版 (`window.py:634`) も、キーを押すたびに `echo("")` で消す。元の版に合わせ、消えない仕組みは作らない。
4. ~~`remote_last.local_dir` の扱い~~ → 2026-12-07 S13a で決めた。存在しなければ無視する。

### リスク

- **russh の API の変更が多い**: 版を `=` で固定し、CLAUDE.md の「Slint の固定」と同じ注記を足す。
- **ビルドの要件**: ring を選んだ (S2)。ring は C のコードを含むので、Windows 向けのクロスチェックに mingw-w64 が要る。CI の windows-latest (MSVC) では、NASM は要らない見込み。S14 で確かめる。
- **known_hosts のパターン**: `check_known_hosts_path` は完全一致だけを扱う。`*`、`?`、`!`、`@cert-authority`、`@revoked` は扱わない (S2)。元の paramiko の `HostKeys` の動きと比べ、差があれば S6 で補うか、進捗ログに残す。
- **誤ったパスフレーズのエラー**: 鍵の形式ごとに違う (OpenSSH 形式は `SshKey(Crypto)`、PEM は `Unpad`)。S6 で両方を「パスフレーズが違う」と扱う。
- **tokio と Slint の同居**: tokio はワーカースレッドの中に閉じ込める。Slint のイベントループとは、チャネルとタイマーだけでつなぐ。
- **テスト用のサーバーの Windows 対応**: POSIX の mode と uid を仮想で持つ必要がある。CI の Windows でだけ失敗する恐れがあるので、S14 で早めに CI を回す。
- **規模**: 元の版は、実装が約 2,600 行、テストが約 2,600 行ある。ステップは、各々をコミットできる単位に分けた。S13 (ダイアログ) は最も大きいので、必要なら S13a (ローカル) と S13b (リモート) に分ける。
- **秘密の扱い**: 次の 3 か所で漏れないようにする。S17 で重点的に見る。
  - `RMEMO_DEBUG` のキーの記録
  - `error.log`
  - パニックのメッセージ
- **実データ**: `~/.ssh/known_hosts` への追記は、利用者の環境を変える。自動のテストは一時の HOME だけを使う。手動の確認 (S19) でも、利用者に断ってから行う。

## 進捗ログ

- 2026-12-07 S1: 作業ブランチ `feature/issue2-remote-ssh` を main (`14498f4`) から作り、PLANS.md をコミットした。
- 2026-12-07 S2: russh 0.66.1 と russh-sftp 4.0.0 で試作した (リポジトリの外。aws-lc-rs 版と ring 版の両方で、全テストが PASS)。
  - 確かめたこと:
    - 同じプロセスの中のサーバーへの、パスワードと公開鍵の認証。テスト用サーバーは約 300 行。
    - SFTP の操作: stat、read、write、`posix_rename`、`canonicalize`、`read_dir`、`symlink_metadata`、`set_metadata`。
      - サーバーが拡張を広告しないと、`posix_rename` は `Ok(false)` を返す。
    - known_hosts: 平文、ハッシュ化した行、`[host]:port`。鍵の不一致は `Error::KeyChanged`。
    - ProxyJump: `channel_open_direct_tcpip` から `connect_stream` につなぐ。
    - 暗号化された鍵: `KeyIsEncrypted` と、誤ったパスフレーズを区別できる。
    - 一時ソケットの ssh-agent を経由した認証。
    - `tokio::select!` で取り消せ、取り消したあともセッションを使える。`SftpSession::set_timeout` が効く。
  - 分かったこと:
    - `russh-config` は Host の一覧を返せず、行末のコメントを扱えない。
    - nodelay を両側で設定しないと、1 回の操作に約 43ms かかる。
    - `AgentClient::connect_env` は Unix だけにある。Windows は `connect_named_pipe` か `connect_pageant`。
    - ring と aws-lc-rs のどちらでも、Linux のビルドに追加のパッケージは要らない。
    - windows-gnu のクロスチェックには、mingw-w64 が要るようになる。
    - 最小のクライアントで比べたサイズの増分は、ring が +1.78 MB、aws-lc-rs が +1.93 MB。
    - tokio 1.54.1 は、すでに Cargo.lock にある。
    - 新しい依存のライセンスは Apache-2.0、MIT、BSD-3-Clause、ISC などで、GPL 系は無い。
  - 利用者の決定:
    - A は両方の OS。
    - B は russh、D は ring。
    - C は自作のダイアログ。
    - コマンドラインの `/ssh:` は、元の版と同じ扱い。
    - 提案の 4 項目と、自前の config のパーサー、版の `=` での固定を承認した。
    - mingw は利用者が導入する。
- 2026-12-07 利用者が `gcc-mingw-w64-x86-64` を導入した。
- 2026-12-07 S3: `location.rs` (`RemoteLocation`、`DocPath`、`py_repr`) を作り、`osdep` に `default_newline_for`、`ssh_dir`、`ssh_auth_sock` を足した。
  - テスト: location 11 件、osdep 16 件、memo-core 全体で 394 件が PASS。`make lint` と、windows-gnu の clippy が通る。
  - 元の版の 13 種類の文言を、一字一句同じに移した。
  - Python との差は 3 つ。
    - `py_repr` は、表示できない文字の判定を近似で行う。まれな文字で差が出ることがある。
    - `DocPath::local` は `std::path::absolute` を使うので、`..` を畳まない。
    - ローカルの `same_place` は、存在しないファイルのときに親ディレクトリを canonicalize する。
- 2026-12-07 S4: 自前の `sshconfig.rs` を作り、`osdep::local_user` を足した。
  - テスト: sshconfig 22 件が PASS。
  - 元の版 (paramiko) との差は次のとおり。
    - `Match` は、`all`、`host`、`originalhost`、`user`、`localuser`、`final` だけを扱う。`exec` と、未知の条件の Match は適用しない (paramiko は `exec` を実行する)。
    - `Include` は無視する (paramiko と同じ)。
    - トークンは `%C`、`%l`、`%L`、`%n` を展開しない。
    - 読み込みのエラーの `{e}` は、Rust の io::Error の文言になる。
    - Windows では、Host を大文字と小文字を区別せずに照合する。
  - ローカルのユーザー名を環境変数から得られないとき、`user` は空になる。S6 で、接続の前にエラーにする。
- 2026-12-07 S5: `remote/testkit.rs` (同じプロセスの中で動く SSH と SFTP のサーバー、`SftpEnv`、`Knobs`) を作った。
  - 依存に `russh =0.66.1` (ring)、`russh-sftp =4.0.0`、`tokio` を足した。`rand` は testkit 用の optional にした。
  - テスト: testkit 8 件が PASS。RSA の鍵を作るので、デバッグビルドでは十数秒かかる。
  - ワークスペースの全件 (memo-core 424 件、rmemo 176 件) が PASS する。`make lint` と、windows-gnu の clippy が通る。
  - `sftp_server.py` との差は次のとおり。
    - ユーザーは `user`、ホームは `/home/user`。
    - uid と gid は、つまみの値を返す。
    - Windows では、mode を仮想の表で持ち、symlink は使えない。
    - 遅延 (`delay` / `delay_once`)、`fsetstat`、setstat での size と mtime の変更を足した。
- 2026-12-07 S9: `Editor.path` を `Option<DocPath>` に変えた。
  - 足したもの:
    - `LoadState`、`unloaded_remote`、`fill_loaded`、`session_cursor`、`remote_real`、`NOT_LOADED_MSG`
    - storage の `RemoteLast` と `PlaceTab`
    - preview の `render_source`
  - 未読み込みのタブでは、編集のコマンドは何もしない (移動、選択、コピーはできる)。
  - テスト: memo-core 433 件が PASS。
  - Python 版が書いた session.json (`remote_last` を含む) を読んで書き戻すと、同じになる。
  - rmemo は、S10 で直すまでビルドできない。そのため、S10 が終わるまで push しない。
- 2026-12-07 S6: `remote/{mod,auth,connect,hostkey,tests}.rs` を作った。
  - 中身は次のとおり。
    - `RemoteManager` (プール、`call`、`abort_connecting`、`canonical`)
    - 認証の順
    - known_hosts (自前の書き込みで 0600 / 0700)
    - 鍵の種類の制限
    - ProxyJump
    - ログの callback
  - testkit に、auth_none と、実際に許可する方式の広告を足した。
  - テスト: remote 72 件。memo-core 全体は、testkit 付きで 487 件が PASS。windows-gnu の clippy が通る。
  - 決めたこと:
    - `Prompter` は async にした。応答を待つ間も keepalive と取り消しが動く。応答を待つ時間は、10 秒の制限に数えない。
    - 秘密は `zeroize` (`Zeroizing<String>`) で持つ。russh の中に渡した写しは消せない。
    - ローカルのユーザー名が無いときは、新しい文言を出す: `ユーザー名を決められません。場所に user@ を書くか、~/.ssh/config に User を書いてください: {host}`。
  - 元の版との差は次のとおり。
    - ハンドシェイクとバナーの時間切れは、同じ文言になる。
    - I/O のエラーの文言は、Rust のものになる。
    - known_hosts で、そのホストの行に未知の鍵の種類があると、ファイル全体を読めないとみなし、未知のホストとして確かめる。
    - エージェントの署名の失敗では、russh の接続は壊れない。接続し直すのは、接続が実際に閉じたときだけ。
- 2026-12-07 S7: `remote/fs.rs` を作った。
  - 中身は次のとおり。
    - read / read_with_stamp / disk_stamp / stat / stat_kind / realpath / resolve / home / listdir
    - write / write_document (原子的な保存)
    - `RemoteError::Decode`、`DiskStamp::from_secs`
  - テスト: fs_tests 34 件が PASS。
  - testkit の realpath を、OpenSSH と同じ動きに直した。名前が無いときは、親を解決してから名前を付け足す。
  - 元の版との差は次のとおり。
    - listdir の並べ替えは `to_lowercase` で行う (casefold ではない)。
    - 退避の名前は `.bak-<8 桁の 16 進>` (元の版は 4 桁)。
    - 一時ファイルは、open の属性でも 0600 にする。
- 2026-12-07 S8: `remote/worker.rs` (`RemoteWorker`、`Job`、`WorkerEvent`、`SecretReply` / `HostKeyReply`、`BUSY_MSG` などの定数) を作った。
  - テスト: worker 9 件が PASS。memo-core 全体は 530 件 (2 回続けて PASS)。
  - 取り消したあとに届いた、ホスト鍵の承認を捨てるようにした。そうしないと known_hosts に書き込まれる競合があり、テストで見つけた。
  - job の future は `Send` でなくてよい (`RemoteManager::connect` が `Send` でないため)。
  - UI への申し送り:
    - 取り消しの文言と、取り消したあとの処理は、UI 側で行う。
    - `wake` はワーカースレッドで呼ばれる。
- 2026-12-07 S10: rmemo を DocPath に合わせ、`remote_ui.rs` (`RemoteUi`、30ms のタイマー、`Link` 経由で結果を受け取る) を作った。
  - 足したもの:
    - `Dialogs::ask_secret` (本物は `SecretDialog`。入力を隠し、ボタンは「OK」と「キャンセル」)
    - ホスト鍵の確認 (`choose`)
    - C-g と ESC で取り消すこと (`keyboard-quit` の先頭で行う。Windows のキー表では、C-g も取り消しに使う。元の版と同じ)
    - `RMEMO_DEBUG` のときの `<secret>` の伏せ字
  - ワーカーは、初めてリモートを使ったときに作る。
  - リモートの開く、保存、復元は、まだ仮の処理 (S11 と S12 で置き換える)。仮の処理の文言は「リモートのファイルはまだ扱えません」。
  - 進捗の文言は、元の版と同じく、キーを押すと消える (未決事項 3)。
  - テスト: rmemo 191 件 (tests_remote 14 件を含む)、memo-core 530 件が PASS。`make lint` と、windows-gnu の clippy が通る。
  - 本物の窓での IME の入力は、まだ確かめていない (S19 で確かめる)。
- 2026-12-07 S11: リモートの次の操作を作った (`remote_ui.rs` と `fileops.rs`)。
  - 開く (`open_location` / `open_remote`)
  - 保存 (保存の直前の判定、失敗したときの 3 択、BUSY_SAVE_MSG)
  - 名前を付けて保存での重複の拒否
  - 再読み込み
  - 終了時の `check_state` と、保存を待つこと
  - ステータスバーの場所の欄と、タブのツールチップ
  - テスト: tests_remote 59 件 (3 回続けて PASS)。rmemo 236 件、memo-core 530 件が PASS。
  - 元の版との差と、決めたこと:
    - タブのツールチップを、ローカルのタブにも出す。元の Windows 版に合わせた。rmemo には、これまでツールチップが無かった。README の「元の memo との違い」に書くかは S18 で確かめる。
    - 失敗の注入は、サーバーのつまみで行う (元の版は monkeypatch)。
  - 先送りにしたもの:
    - 未読み込みのタブを読み込むこと (S12)
    - ダイアログから開くことと、失敗したときのローカルのタブ (S13)。それまでは、「ローカルに名前を付けて保存」に rfd を使う。
- 2026-12-07 S12: リモートのタブの復元を作った。
  - 復元したタブは「未読み込み」で作り、表示したときに読み込む (`ensure_loaded`)。
  - ほかの操作が動いていれば、200ms 後にやり直す。
  - 失敗したら、理由と「再試行」のボタンを出す。C-g で取り消したら「取り消しました」と出す。
  - 不正な場所と重複は、復元しない。
  - 起動時に、表示中のタブがリモートなら読み込みを始める (元の版の window.py:101 と同じ)。
  - テスト: tests_remote 75 件 (3 回続けて PASS)。rmemo 252 件、memo-core 530 件が PASS。
  - 元の版との差: 別の操作が動いている間に「再試行」を押すと、待っている間だけ、失敗の文言の代わりに「未読み込み」の文言が出る。
  - 「再試行」のキーは足していない (元の版にも無い)。同じ場所を開き直しても、読み込み直せる。
- 2026-12-07 S13a: ファイルのダイアログの本体と、ローカルのタブを作った。S13 は、計画のリスクの節に従い、S13a と S13b に分けた。
  - memo-core に `localfs.rs` と `filedialog.rs` (GUI に依存しないダイアログのモデル) を足した。
  - rmemo に `filedialog.rs` と `ui/filedialog.slint` を足した。ダイアログは、MainWindow の上に重ねて出す。
  - `Dialogs::open_file` / `save_file` は `FileReq` を受け取り、`DocPath` を返す形に変えた。rfd の依存は外した。
  - `remote_last` (tab、local_dir) を、閉じたときに保存する。
  - テスト: localfs 26 件、filedialog 35 件、tests_filedialog 22 件。memo-core 591 件、rmemo 273 件が PASS。
  - 決めたこと:
    - Linux では、ドットファイルを隠さない (元の localfs.py の、Windows 以外のときの動きと同じ)。
    - 未決事項 4: 存在しない `local_dir` (Windows が書いた `C:\...` など) は無視し、Documents、次にホームから始める。
    - ダイアログの中のキー (Ctrl+Tab など) は、フォントのダイアログと同じく Slint の側で判定する。keymap と README のキー表は変えない。
  - 手で確かめるもの (S19 / S20):
    - ComboBox のポップアップ
    - Ctrl+Tab が届くか
    - 一覧をクリックしたあとの Return
    - ダークテーマ
    - Windows のドライブ欄と、隠しファイルを除くこと
- 2026-12-07 S13b: ファイルのダイアログのリモートのタブを作った。
  - 中身は次のとおり。
    - 接続先 (config_hosts から ▼ で選べ、自由に入力もできる)、接続、場所、移動、一覧
    - 決定の規則 (`_accept_remote`、`_check_remote`)
    - 初めて表示したときに、自動で一覧を取ること
    - 取り消すのは、ダイアログが始めた操作だけ
    - 進捗は、ダイアログの状態の表示に出す
    - 認証のあとで、ダイアログにフォーカスを戻す
    - `remote_last` (host、dir)
    - 名前を付けて保存の初期の状態 (fileops.py:105-127)
  - テスト: memo-core filedialog 53 件、tests_filedialog 53 件、tests_remote 83 件 (それぞれ 3 回続けて PASS)。memo-core 609 件、rmemo 312 件が PASS。
  - 元の版との差は次のとおり。
    - 接続先の欄は、TextInput に ▼ のポップアップを付けた形にした (ネイティブのコンボではない)。
    - 実行器が無いとき (テストの中だけ) は、「リモートの操作はできません」と出す。
  - 手で確かめるもの (S19 / S20):
    - ▼ のポップアップ
    - 接続先と場所での Return
    - 認証のあとにフォーカスが戻ること
    - ダークテーマ
    - 接続先の欄での IME
- 2026-12-07 S14: 利用者の承認を得て、作業ブランチを push した。CI は ubuntu-latest が成功し、windows-latest は memo-core の 58 件が失敗した。
  - 原因は `sshconfig` の `IdentityFile` の展開にあった。値の中の `~` をすべてホームに置き換えていたので、runner の 8.3 形式の短い名前 `RUNNER~1` が壊れた。
    - 実際の利用者にも起きる不具合なので、コードを直した。
    - `~` は先頭だけ展開し、`%d` などで展開した結果は、もう一度展開しない。
    - paramiko (すべての `~` を置き換える) とは、意図して変えた。
  - ほかに、パスの区切りを `/` と決めつけたテストが 3 件あった。これはテストを直した。
  - 2 回目の CI では、windows-latest で memo-core 580 件が PASS し、rmemo は 1 件が失敗した (`drive_box_is_shown_on_windows`)。
    - 原因: canonicalize が返す verbatim 形式 (`\\?\C:\…`) から、`localfs::drive_of` がドライブを取れなかった。
    - `drive_of` で、verbatim 形式を普通の形に直してから見るようにした。テストも足した。
  - 3 回目の CI (run 47845676616) は、ubuntu-latest と windows-latest の両方で成功した。
  - Windows のエージェント (名前付きパイプ `\\.\pipe\openssh-ssh-agent`) と、`%USERPROFILE%\.ssh` (`home_dir`) をコードで確かめた。実機での確認は S20 で行う。
- 2026-12-07 S15: すべて PASS した。
  - テスト: `make test` は memo-core 610 件、rmemo 312 件 (ignore 4 件)。`cargo test -p memo-core --features testkit` は 610 件。
  - 静的確認: `make lint` と、windows-gnu の clippy が通る。
  - CI: 両方の OS で成功した。
- 2026-12-08 S16: `tests_perf.rs` に `perf_remote_read_save` (`#[ignore]`) を足した。
  - 測り方: testkit のサーバー (ループバック) を相手に、19.0 MB の UTF-8 の文書で測った。release ビルドで、5 回の中央値と最大を取った。接続の時間は含めない。
  - 結果:
    - 読み込み (`read_with_stamp`): 47.0 ms / 50.0 ms
    - 保存 (`write_document_with_stamp`): 47.5 ms / 49.0 ms
  - 目安の数秒より十分に速い。実際のネットワークでは、回線の速さに左右される。
  - 実行のコマンド: `cargo test --release -p rmemo -- --ignored --nocapture --test-threads=1 perf_remote`
- 2026-12-08 S17: `/code-review high` の指摘は 9 件。8 件を直し、それぞれに回帰のテストを足した。
  - 未読み込みのタブ:
    - 検索と置換を断るようにした。読み込みが終わったら、進行中の検索を終える。
    - プレビューも断る。文言は「未読み込みのタブでは使えません (読み込んでから実行してください)」(新しい文言)。
    - 元の版には、この防ぎが無かった。置換が実際の文書を壊すため、意図して変えた。
  - known_hosts (セキュリティ):
    - これまでは、読めない行があると、照合の全体が「未知」になっていた。これを直し、paramiko と同じく、読めない行だけを飛ばす。そのため、鍵の不一致を検出できる。
    - ファイルそのものが読めないときは、承認を尋ねずに、接続を断る。
  - 保存の途中の C-g:
    - これまでは、一時ファイル (`.tmp-*.part`) と退避 (`.bak-*`) が、サーバーに残ることがあった。
    - 保存の job を `Job::new_shielded` にした。取り消したあとも、最後まで実行して後片付けをし、結果だけを捨てる (元の版と同じ)。
    - その間は、ほかの操作が BUSY になる (元の版との差)。
  - `is_dead`: `UnexpectedBehavior` は、セッションが閉じたことを示す文言のときだけ、切断とみなす。
  - Windows のキー表の C-g (リモートの取り消し) の判定を、`keymap::cancels_remote` に移した (CLAUDE.md の決まり)。
  - `localfs::expanduser` と、一覧の区切りの文字は、`Os` を引数に取るようにした。
  - `suggest_name` の doc コメントを直した。
  - README の指摘 (remote-ssh が無いという記述) は、S18 で直す。
  - テスト: memo-core 625 件、rmemo 316 件 (ignore 5 件) が PASS。リモートのテストは 3 回続けて PASS。`make lint` と、windows-gnu の clippy が通る。
- 2026-12-08 S18: ドキュメントを更新した。
  - README:
    - 「remote-ssh は無い」の記述を直した。
    - 「リモートのファイル (remote-ssh)」の節を足した。中身は、開く、場所の書き方、~/.ssh/config、認証、ホスト鍵、時間と取り消し、ファイルの扱い、制限。
    - 「元の memo との違い」を足した。
  - CLAUDE.md:
    - モジュールの表を更新した。
    - `~/.ssh` と ssh-agent に触れない決まり、`testkit`、`perf_remote` を書いた。
    - russh の版の固定と nodelay の注記、mingw の要件を書いた。
  - `readme_key_tables_match_keymap` が PASS する。
- 2026-12-08 S19: 手動の確認の手順書 `docs/issue/2/ACCEPTANCE.md` を作った (S20 と共用)。利用者の確認を待つ。
- 2026-12-09 S19: 利用者が Ubuntu で確かめた (結果は `docs/issue/2/ACCEPTANCE_linux.txt`)。NG と △ への対応は次のとおり。
  - 1-5 (NG): パスワードの欄で IME が使えた。利用者の希望により、IME を無効にする (直す)。
  - 5-1 (△): 接続中に C-g で取り消すと、ダイアログまで閉じた。
    - 利用者の希望により、操作だけを取り消してダイアログは開いたままにする。操作が無いときの Esc / C-g で閉じる。
    - 元の版 (#36。1 回で操作の取り消しと閉じるを行う) との意図した違いになる (直す)。
  - 5-3 (NG): ダイアログはモーダルなので、接続中に編集できないのは問題ない、と利用者が判断した。手順書の項目の期待が誤りだった。変更しない。
  - 8-2 (△): 一覧のダブルクリックで、開くことも移動することもできない (不具合。直す)。
  - 任意の項目 1-7 と 1-10 は、確かめていない。
- 2026-12-09 S19 の修正:
  - 1-5: パスワードの入力が開く間、`set_ime_allowed(false)` で IME を止め (Slint はフォーカスで IME を有効にするので、フォーカスの後で呼ぶ)、閉じたら戻す。止まらない IME への備えに、開いている間は winit の `Ime::Preedit` / `Ime::Commit` を捨てる (`winit_hook::drop_ime_event`、単体テストあり)。実際の IME は手で確かめる。
  - 5-1: Esc / C-g は、ダイアログが始めた操作が動いていればそれだけを取り消して開いたまま (状態の表示は「取り消しました」、本体の echo は CANCELLED_MSG)、動いていなければ閉じる。「キャンセル」のボタン (`fd-close`) は操作も取り消して閉じる。README に書いた。
  - 8-2: 原因は、1 回目のクリックの `row-clicked` で `sync` が一覧のモデルを `set_vec` で置き換え、行と TouchArea が作り直されて 2 回目がダブルクリックにならなかったこと。内容が変わらないモデルは置き換えない (`set_if_changed`)。実際のポインタ操作によるダブルクリックのテストを、ローカルとリモートの両方に足した。
- 2026-12-09 S19: 利用者が 1-5、5-1、8-2 を確かめ直して、問題なし。S19 を完了にした。S20 のために push した。
- 2026-12-09 S20 の前: CI の Windows で、ダブルクリックのテストが 2 回落ちた (テストだけの問題)。
  - 1 回目: ローカルの一覧の区切りが `\` だった。期待を OS に合わせた。
  - 2 回目: ドライブの欄が、イベントを配るときに作られて一覧をずらす。そのため、テストが先に読んだ行の位置が古かった。
  - 直したあと (ca1400c)、CI は両方の OS で PASS。
- 2026-12-09 S20: 利用者が Windows 11 で確かめた (`ca1400c`)。
  - NG は無い。結果は `ACCEPTANCE_windows.txt` にあり、まとめを `WINDOWS-REPORT.md` に書いた。
  - 最上位のディレクトリでも `..` が出るのは、元の版と同じなので、変更しない。
  - 手順書の 1-5 と 5-3 の期待を、S19 で決めた仕様に合わせて直した。
  - 利用者の受け入れの承認を待つ。
- 2026-12-09 S20: 利用者が受け入れを承認した。S20 を完了にした。
- 2026-12-09 S21: 利用者の承認を得て、push して PR を作った: https://github.com/cbtks/rmemo/pull/8 (コミットは整理せず、そのまま)。
- 2026-12-09 S22: 利用者の指示で、#9 (ファイルのダイアログの一覧で、フォルダーとファイルの前にアイコンを出す) を起票した。
  - 非スコープの項目 (コマンドラインの `/ssh:`、リモートのプレビューの画像、外部での変更の自動の検知、BUSY の文言など) は、起票しない。

## 改訂履歴

- 2026-12-07 初版
- 2026-12-07 利用者が承認
- 2026-12-07 S10: 未決事項 3 (進捗の文言) を、元の版に合わせると決め、S10 の作業の記述を直した。
- 2026-12-07 S2 の決定を反映した (方式の決定 A〜D、コマンドラインの `/ssh:`、自前の config のパーサー、版の固定、nodelay、リスク 3 件の追加)
