# issue #1: memo を Rust で実装し直す

- 状態: 完了 (2026-12-07)
- issue: https://github.com/cbtks/rmemo/issues/1
- ブランチ: `feature/issue1-rust-port`
- 作成: 2026-12-06

## 背景と目的

Python で書いた cbtks/memo を、Rust と Slint で作り直す。対象と要件は次のとおり。

- 元のアプリ:
  - Ubuntu 版: main ブランチ (`c963bcc`)。Python、GTK4、GtkSourceView 5 で書かれている。
  - Windows 版: windows ブランチ (`15e9cff`)。Python、Tkinter、paramiko で書かれている。
- 要件 (issue #1):
  - 元のアプリと同じ機能にする。
  - 実装言語は Rust にする。
  - UI には Slint を使う。
  - Ubuntu と Windows 11 で動かす。

完了の条件は次の 4 つ。

1. 下の「仕様」をすべて実装している。
2. `cargo test --workspace` が Ubuntu で全件 PASS し、CI では Ubuntu と Windows の両方で PASS している。
3. 利用者が Ubuntu で手動の受け入れ確認 (S19) を承認している。
4. 利用者が Windows 11 で手動の受け入れ確認 (S20) を承認している。

## 現状の調査結果

### rmemo リポジトリ

- 中身は `README.md` と Rust 用の `.gitignore` だけ (コミット `664b2c8`)。origin は `git@github.com:cbtks/rmemo.git`、デフォルトブランチは `main`。
- 関連する open issue と PR は無い。

### 開発環境 (2026-12-06 時点)

- OS は Ubuntu 26.04.1 LTS、デスクトップは Wayland で動いている。入力メソッドは fcitx5 5.1.19。
- Rust は rustc / cargo 1.100.1。
- 未導入のもの: `pkg-config` と `libfontconfig1-dev`。Slint は fontique を経由して fontconfig-sys を使うため、この 2 つが無いと `cargo build` が失敗する。調査用のプローブでは、`cargo check` が通るところまでしか確かめていない。
- パスワード無しで使える sudo は無い。apt での導入は利用者に依頼する。
- Windows 11 の実機はこの環境に無い。Windows での確認は CI と利用者の実機で行う。

### Slint (調査時点の最新は 1.19.1)

- ライセンスは `GPL-3.0-only OR Royalty-free 2.0 OR Software 3.0` から選ぶ。Royalty-free を選ぶ場合は、About 画面に `AboutSlint` を表示する必要がある。元の memo は MIT ライセンス。
- `FocusScope.capture-key-pressed` で、すべてのキーを TextEdit より先に受け取れる。Ctrl、Alt、Shift の修飾も判別できる。
- `TextEdit` について:
  - できること: `set-selection-offsets` (UTF-8 のバイト位置で指定)、`undo` / `redo`、`select-all`、`cut` / `copy` / `paste`。
  - できないこと: カーソル位置の取得、一部分だけ色を変える装飾、行番号、カーソル位置へのスクロール、undo の単位のまとめ方の制御。
  - 素の `TextInput` は、カーソル位置 (`cursor-position-byte-offset`) を取得できる。
- そろっている部品: `MenuBar` / `Menu` / `MenuItem`、`Palette.color-scheme` (OS のダーク設定に追従する)、Rust 側の `on_close_requested`。
- 無い部品: 動くタブ (自前で作る)、ファイルダイアログ (rfd 0.18 を使う)、クリップボード (arboard 3.7 を使う)。
- IME: winit バックエンドが Preedit / Commit を処理している。日本語入力が実際に使えるかは未確認。
- テスト: `i-slint-backend-testing` を使えば画面なしで UI のテストができる。
- 出典: https://slint.dev/terms-and-conditions 、https://docs.slint.dev/latest/docs/slint/reference/std-widgets/views/textedit/ 、registry にある slint 1.19.1 のソース。

### 元の memo の機能 (調査の要約)

- 共通のロジックはどれも GUI に依存しないモジュールに分かれていて、それぞれ pytest がある。各モジュールは数百行規模。

  | モジュール | 内容 |
  |---|---|
  | `keymap.py` | キーの正規化、キー表 (Emacs / Windows の 2 種類)、C-x と ESC の状態機械 |
  | `search.py` | smart case の検索、インクリメンタルサーチ (ISearch)、置換 (QueryReplace) |
  | `textio.py` | 文字コード、改行、BOM、原子的な保存、外部変更の検知 (DiskStamp) |
  | `storage.py` | `~/.memo`、無名メモの名前、`session.json` |
  | `theme.py` | 外観の決め方 |
  | `preview.py` | Markdown から HTML を作る。Mermaid、CSP、行番号に対応 |

- GTK に依存する部分:
  - window、tab、commands、fileops、isearch_ui、mouse。
  - 編集領域は GtkSourceView。使っている機能は、undo のまとめ、行番号、現在行の強調、表示行単位の移動、字下げ。
- Windows 版だけにある機能:
  - remote-ssh。`/ssh:user@host#port:/path` の形の場所を paramiko の SFTP で読み書きする。ローカルとリモートを切り替える自作のファイルダイアログを使う。
  - 文字コードの自動判定 (UTF-8 → CP932)。CP932 で開いたファイルは CP932 のまま保存し、表せない文字は `＿` に置き換える。
  - 新しく作る文書の改行は、保存先がローカルなら CRLF、リモートなら LF。
  - データは `%APPDATA%\memo` に置く。
  - 二重起動の防止は、名前付きパイプと JSON と authkey を使った自前の仕組み。
  - タブの帯 (◀ ▶ ▼ +)、IME で変換中の文字のフォント、Win32 API でのクリップボードの読み書き (CRLF に変換する)、エラーログ。
- Ubuntu 版との違い:
  - 右クリックで貼り付けるとき、Ubuntu 版は選択範囲を置き換えず、Windows 版は置き換える。
  - Ubuntu 版のプレビューは `/usr/bin/google-chrome` で開き、Windows 版は既定のブラウザで開く。
  - 既定のフォントは、Ubuntu 版が Noto Sans Mono CJK JP、Windows 版が BIZ UDゴシック。
- 詳しい仕様は、元のリポジトリの `README.md`、`CLAUDE.md`、`docs/issue/*/PLANS.md`、各モジュールの実装とテストにある。

## プロジェクトの流儀

新しいリポジトリなので、まだ決まりが無い。元の memo の決まりに合わせて、次のように決める。S21 で `CLAUDE.md` と `README.md` に書く。

- ビルド: `cargo build --workspace`。リリース用は `cargo build --release`。
- 実行: `make run` (中身は `cargo run -p rmemo --`)。
- テストの部分実行: `cargo test -p memo-core <テスト名の一部>`
- テストの全件実行: `make test` (中身は `cargo test --workspace`)
- 静的確認: `cargo fmt --all --check` と `cargo clippy --workspace --all-targets -- -D warnings`
- 導入と削除: `make install` / `make uninstall`。sudo は使わない。`PREFIX` の既定は `~/.local`。試すときは `PREFIX=/tmp/xxx` を渡す。
- 実際のデータ (`~/.rmemo` と Python 版の `~/.memo`) に触れないために:
  - テストでは必ず `RMEMO_DIR` を一時ディレクトリに向ける。
  - 手動確認でも `RMEMO_DIR` を一時ディレクトリに向けて試す。
- sudo: パスワード無しの許可は無い。apt での導入は、利用者に `! sudo apt install ...` で実行してもらう。
- コミットメッセージ:
  - 日本語で書く。
  - 1 行目は要約で、末尾に `(#1)` を付ける。例: `キーマップの状態機械を移植 (#1)`
  - 2 行目は空行にする。3 行目以降に、必要なら詳細を書く。
- PR 本文は次の順に書く: `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #1`
- ドキュメント: 利用者向けは `README.md`、開発の手順は `CLAUDE.md`。

## 方式

### 全体の構成 (案)

Cargo のワークスペースを、2 つの crate に分ける。

```
Cargo.toml                 ワークスペース
crates/memo-core/          GUI に依存しないロジック (Slint を使わない)
  src/keymap.rs            キーの正規化、キー表 (Emacs / Windows)、状態機械
  src/search.rs            smart case の検索、ISearch、QueryReplace
  src/textio.rs            UTF-8 / CP932、改行、BOM、原子的な保存、DiskStamp
  src/storage.rs           データディレクトリ、無名メモの名前、session.json
  src/osdep.rs             OS ごとの違い (データの場所、既定のフォント、既定の改行、URL を開く)
  src/theme.rs             外観の正規化と配色の表
  src/preview.rs           Markdown から HTML を作る (comrak を使う)
  src/editor.rs            文書のモデル (本文、カーソル、マーク、undo のまとまり、kill-line の追記)
  src/instance.rs          二重起動の防止 (ローカルソケットまたは名前付きパイプ + JSON)
crates/rmemo/              Slint の UI と実行ファイル
  ui/*.slint               ウィンドウ、タブの帯、編集領域、ミニバッファ、ステータスバー、ダイアログ
  src/*.rs                 キーの振り分け、ファイル操作、クリップボード、セッションの実行
```

- 元の memo と同じように、ロジックは `memo-core` にまとめて、画面なしの `cargo test` で確かめる。元の pytest の表形式のテストは、ほぼそのまま移せる。
- 編集のコマンドは、元の版では GtkSourceView が担っていた。新しい版では `memo-core::editor` の文書モデルに実装する。UI はその状態を描くだけにする。
- 使う crate (予定):

  | 用途 | crate |
  |---|---|
  | UI | slint 1.19 |
  | ファイルダイアログ | rfd |
  | クリップボード | arboard |
  | CP932 | encoding_rs |
  | session.json | serde / serde_json |
  | プレビュー | comrak (ブロックごとの元の行番号 sourcepos が取れる) |
  | 二重起動の防止 | interprocess |
  | 一時ファイル | tempfile |
  | 本文のデータ構造 | ropey (方式 B を選んだ場合) |

### 編集領域の作り方

決定: **B** (2026-12-06 利用者が決定。S3 の試作と比較の結果は「進捗ログ」の S3 を参照)。

| 案 | 利点 | 欠点 |
|---|---|---|
| A. Slint 標準の `TextEdit` を使い、カーソルの位置は自前で追う | 作る量が少ない。IME、選択、スクロールは Slint に任せられる | カーソル位置が取れないので、キー入力のたびに推し量る必要がありずれやすい。行番号と検索の一致箇所の強調は作れない。undo の単位を制御できない (C-w や置換を 1 回の undo でまとめられない)。表示行単位の C-n / C-p が作れない |
| B. 本文は Rust 側 (ropey) で持ち、見えている行だけ Slint の `Text` などで描く。入力は `TextInput` を見えない形で使って受ける | 行番号、現在行、検索の強調、undo のまとめ、大きなファイル、カーソル位置の取得をすべて自分で制御できる。ロジックをほぼ `memo-core` でテストできる | 作る量が多い (編集領域だけで数千行の見込み)。IME の変換中の表示と候補窓の位置、折り返し、全角と半角の幅、マウスでの選択を自前で作る必要がある |
| C. `TextInput` を直接使う (A と B の中間) | カーソル位置と選択を取得、設定できる。IME は Slint に任せられる | 行番号は別の列として、位置を合わせて描く必要がある。検索の強調と undo のまとめは、A と同じく制限がある。全文を一度に配置するので、大きなファイルでは重くなるおそれがある |

推奨: B。理由は、元の版の要件を満たすには、行番号、現在行の強調、検索の一致の表示、undo のまとめ、C-n / C-p の表示行単位の移動が欠かせないから。A と C ではこれらの一部を満たせない。ただし IME が実際に使えるかと性能は、S3 の試作で確かめてから決める。

S3 の試作 B (`prototypes/editor-b/`) で確かめ、本番に引き継ぐこと:

- 文字の幅:
  - Slint の公開 API には、文字の幅を測るものが無い。
  - 隠した `Text` の `preferred-width` で測る。1 文字だけだと整数に丸められるため、`"|" + c を 40 個 + "|"` を測り、`"||"` の幅を引いて 40 で割る。
  - 測った値は文字ごとにキャッシュする。フォントやズームが変わったら、キャッシュを捨てる。
  - 全角の幅は半角の 2 倍にはならない (Noto Sans Mono で 1.667 倍)。固定セル幅は使わない。
- CapsLock を Ctrl として使う:
  - Slint は Ctrl が押されているかを、Ctrl キーそのものの押下だけで判断している (`i-slint-core-1.19.1/input.rs:446-456`)。そのため、xkb の `caps:ctrl_modifier` が効かない。
  - feature `unstable-winit-030` の `on_winit_window_event` で、winit の `ModifiersChanged` を先に受け取る。xkb の Control が立ったら、Control の `KeyPressed` を `dispatch_event` で合成する。
  - 利用者の環境で、この方法で効くことを確認した。
- 変換中の文字 (preedit):
  - 見えない `TextInput` は、色をすべて透明にする。
  - 変換中の文字と位置は、`on_winit_window_event` で winit の `Ime::Preedit(text, Some((begin, end)))` を受けて自前で持つ。位置はバイト単位。
  - 変換中の文字は、キャレットのある行に差し込んで描き、その行の折り返しを計算し直す。
  - 見えない `TextInput` はキャレットの位置に置く。こうすると、IME の候補窓がキャレットについてくる。
- 今の文節:
  - fcitx5 (Wayland の text-input-v3) が届けるのは、文節の範囲ではなく、今の文節の先頭を指すカーソル位置の 1 点だけだった (`begin == end`)。
  - その位置に縦線のカーソルを描く。文節全体に色を付けられないことは、README に制限事項として書く。
  - `begin != end` で届く環境では、その範囲を強調する。
- 空の preedit: GNOME の Wayland では、IME の位置を更新すると、winit が空の `Preedit("")` を出すことがある。利用者の確認では、変換中の文字は消えなかった。
- X11 で試すときは、`env -u WAYLAND_DISPLAY XMODIFIERS=@im=fcitx` で起動する。winit 0.30 では `WINIT_UNIX_BACKEND` は効かない。
- ropey の行の数え方: ropey 1.x は、`\r` だけ、VT、FF、NEL、U+2028、U+2029 も行の区切りに数える。元の版の改行の扱い (`\n` と `\r\n` だけ) と合わせる。ropey の `unicode_lines` などの feature を外すか、行を自前で数える。
- 折り返しの規則: 試作は文字単位で折り返したので、行頭に「。」が来た。本番は単語の境界 (`unicode-linebreak`) と日本語の禁則処理に従う。折り返しは行ごとにキャッシュし、編集した行のキャッシュだけ捨てる。
- 性能 (試作 B、release ビルド、10 MB):
  - 読み込み 18ms
  - 1 打鍵 0.13ms
  - 全置換 45ms、その undo 17ms
  - 10 万字を超えるような長い 1 行への対策は、まだしていない。

### remote-ssh (Windows 版だけにある機能)

決定: この issue には含めず、別の issue #2 で扱う (2026-12-06 利用者が決定)。

理由: Python 版の remote-ssh は、`remote.py` が 979 行、自作のダイアログが 923 行、テストが約 2,600 行ある。単独でも大きな作業になる。

### OS ごとの違い

決定 (2026-12-06 利用者が決定): 動きの違いは「新しく作る文書の改行」だけにする。ほかの動きは両方の OS でそろえる。

| 項目 | 両方の OS での動き |
|---|---|
| 新しく作る文書の改行 | Ubuntu は LF、Windows は CRLF (OS で違う唯一の動き)。開いたファイルは、そのファイルの改行を保つ |
| 文字コードの判定 | 両方の OS で UTF-8 → CP932 の順に判定する。CP932 で開いたファイルは CP932 のまま保存する (Windows 版の動き) |
| 右クリックで貼り付けるときの選択範囲 | 両方の OS で選択範囲を置き換える (Windows 版の動き) |
| プレビューを開くブラウザ | 両方の OS で既定のブラウザ |
| C-x などの割り当ての無い Ctrl / Alt + 文字 | 両方の OS で入力しない (Windows 版の動き。元の Ubuntu 版は GTK 任せ) |

OS の環境に合わせて値だけを変えるもの (動きの違いではない):

| 項目 | Ubuntu | Windows |
|---|---|---|
| データの場所 | `~/.rmemo` | `%APPDATA%\rmemo` |
| ローカルの `mermaid.min.js` の場所 | `${XDG_DATA_HOME:-~/.local/share}/rmemo/` | `%LOCALAPPDATA%\rmemo\` |
| 既定のフォント | Noto Sans Mono CJK JP | BIZ UDゴシック。無ければ MS ゴシック |
| 二重起動の防止の通信路 | `$XDG_RUNTIME_DIR` のソケット | 名前付きパイプ |
| クリップボードの改行 | そのまま | 書くときは CRLF にし、読むときは LF に戻す (Windows の慣習) |

### 名前とライセンス

決定 (2026-12-06 利用者が決定):

- 実行ファイルの名前は `rmemo`。データの場所は Python 版と分ける (上の表)。`session.json` の形式は Python 版と互換にする。
- 環境変数は Python 版と混ざらないように、`RMEMO_DIR` (データの場所)、`RMEMO_SINGLE_INSTANCE`、`RMEMO_DEBUG` にする。
- rmemo のライセンスは MIT。Slint は Royalty-free 2.0 で使い、ヘルプメニューの About に `AboutSlint` を表示する。
- PR は 1 つにまとめる (初版のため)。

## 仕様

plans-exec とサブエージェントは、この節を実装の正とする。

- 仕様の正は、元の memo の次の版とする。
  - Ubuntu 版の機能: main の `c963bcc`
  - Windows 版の機能: windows の `15e9cff`
- 各ステップでは、該当する元のモジュール、テスト、`README.md` を読む。そのうえで、動き、表示する文言、メッセージを同じにする。
- 元の版との違いは、この節と「方式」の「OS ごとの違い」「名前とライセンス」に書いたものだけにする。
- 元のリポジトリは `git clone https://github.com/cbtks/memo.git` で取得し、上の版を checkout して参照する。

移す対象 (元の版の該当箇所):

1. キーマップ: `memo/keymap.py`
   - `EMACS_BINDINGS` と `WINDOWS_BINDINGS` の全件を移す。
   - `normalize`、`add_meta`、`strip_shift`、`Keymap.feed` (C-x と ESC の待ち)、`MINIBUFFER_KEYS`、`key_for` を移す。
   - Slint の `KeyEvent` を、元の版のキー表記 (`C-x`、`M-w`、`C-S-TAB` など) に変える層を新しく作る。
2. 検索と置換: `memo/search.py` と `memo/isearch_ui.py`
   - smart case で探す。正規表現は使わない。
   - 履歴 (検索語を 1 文字ずつ戻せる)、折り返し、`last_query` (タブ間で共有する) を移す。
   - 置換の確認キー: `y` / SPC / `n` / DEL / `!` / `q` / RET / C-g。
   - 置換全体を 1 回の undo で戻せるようにする。
   - 位置は文字 (コードポイント) の単位で数える。Slint に渡すときは UTF-8 のバイト位置に変える。
3. 編集のコマンド: `memo/commands.py`
   - 移動、マークとリージョン、kill / copy / yank、kill-line の追記、delete-char (書記素単位)、delete-backward-char、insert-tab、newline、undo / redo、select-all、scroll、beginning-of-buffer / end-of-buffer。
   - 表示するメッセージは元の版と同じにする。
4. ファイル: `memo/textio.py`、`memo/fileops.py` (Windows 版の CP932 対応を含み、両方の OS で使う)
   - 開く、保存、名前を付けて保存、再読み込み (C-l / F5)、閉じる、終了時の確認。
   - 外部での変更の検知 (DiskStamp) と、ファイルが消えたときに無名タブへ移す処理。
   - 原子的な保存。シンボリックリンクはリンク先を書き換え、元のパーミッションを保つ。Windows では置き換えに失敗したら最大 5 回やり直す。
5. セッション: `memo/storage.py`、`memo/app.py`
   - データディレクトリ、`memo-YYYYMMDD-HHMMSS.txt` の名前の付け方、1 秒のデバウンスで行う自動保存。
   - `session.json`:
     - 形式とキーは元の版と互換にする。
     - 壊れていたら `.bak` に退避する。
     - 旧キーを移行する。
     - 復元する順は、session、session に無い `memo-*.txt`、空のタブ、コマンドライン引数。
6. タブ:
   - [+] ボタン、各タブの ×、24 文字で省略する見出し、無名タブの見出し (本文の最初の行から作る)。
   - 変更があれば見出しの先頭に `*` を付ける。
   - C-TAB 系のキーで巡回する。
   - 見出しが帯に収まらないときは、◀ ▶ ▼ を出す。◀ ▶ を押すと、GTK 版と同じく今のタブを前 / 次に切り替え、見える範囲もそれに合わせて送る (2026-12-06 利用者の要望)。レイアウトの計算は `tkui/tabstrip.py` を参考にする。
   - 最後のタブを閉じたら、空のタブを作る。
7. 画面の構成 (上から): メニューバー、タブ、編集領域、ミニバッファ、ステータスバー。
   - 編集領域: 行番号と現在行の強調を出し、右端の折り返しを切り替えられる。拡大と縮小の範囲は 11pt を基準に -5 から +20。
   - ステータスバー: メッセージ、`行 N, 列 M`、改行コード (`LF` / `CRLF`)、文字コード (`UTF-8` / `Shift_JIS`)。
8. メニュー:
   - ファイル、編集、表示、ヘルプ。項目は元の版の `window.py` にあるメニューと同じにする。
   - 各項目にはキーを併記する。キーは今のキーアサインから引く。
   - メニューのアクセラレータとしてキーを登録しない。キーの処理はキーマップだけで行う。
9. マウス:
   - 左ボタンで選択を終えたら、選択範囲をクリップボードにコピーする。
   - 右クリックで、クリップボードの文字列を貼り付ける。選択範囲があれば置き換える (両方の OS で同じ)。
10. 外観: システムに合わせる / ライト / ダーク。システムの設定が変わったら追従する。配色は Windows 版の `tkui/theme.py` の LIGHT / DARK を元にする。
11. フォント: ファミリーを選ぶダイアログ (自前で作り、導入済みのフォントを一覧にする)。選んだフォントがなければ等幅フォントで代用し、保存してある名前は書き換えない。
12. プレビュー (M-p): `memo/preview.py` をすべて移す。
    - HTML タグの扱いは text / safe / raw の 3 つ。
    - safe では、CSP と nonce を付け、本文の `<meta` を無効にする。
    - Mermaid: ローカルの `mermaid.min.js` を優先し、なければ CDN から SRI 付きで読む。
    - 行番号を付ける規則も移す。
    - 一時ディレクトリに HTML を書き、ブラウザで開く。
13. ヘルプ: キー操作の一覧を表示する。今のキーアサインの表から作る。
14. 二重起動の防止:
    - 2 つ目の起動では、引数のファイルを先に起動しているウィンドウで開き、そのウィンドウを前面に出す。
    - 通信の経路は、Ubuntu では `$XDG_RUNTIME_DIR` のソケット、Windows では名前付きパイプ。
    - JSON で通信し、authkey で認証する。
    - `RMEMO_SINGLE_INSTANCE=0` で無効にできる。
15. About: ヘルプメニューに About を追加し、`AboutSlint` を表示する (Slint の Royalty-free ライセンスの条件)。
16. 導入:
    - Ubuntu: `make install` で `$(PREFIX)/bin/rmemo` と `.desktop` を置く。
    - Windows: `cargo build --release` で作った exe を使う。手順は README に書く。

## スコープ

### 対象

- 「仕様」の 1〜16 を Ubuntu と Windows 11 の両方で動かす。
- `memo-core` の単体テスト。元の pytest のうち、GUI を使わないテストを移す。
- UI の最小限の結合テスト (Slint の testing backend を使う)。
- GitHub Actions の CI (ubuntu-latest と windows-latest で、fmt、clippy、test、build を行う)。
- `README.md`、`CLAUDE.md`、`LICENSE`。

### 非スコープ

- remote-ssh と、それに付随する自作のファイルダイアログ (リモートのタブ)。理由: 規模が大きいので別の issue #2 で扱う (起票済み)。
- Windows 用のインストーラと exe の署名。理由: 元の版も配布していない。署名には費用がかかる。
- Python 版からの移行ツール。理由: `session.json` の形式を互換にするので不要。
- 元の版の Tk や GTK に固有の回避策 (GC ガード、フォントサイズの 1:2 合わせ、タイトルバーのダーク化、DPI の宣言など)。理由: Slint では不要になるはず。同じ症状が出たら、そのとき対処する。
- シンタックスハイライト。理由: 元の版にも無い。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業:
  - `git switch main && git pull --ff-only` を実行し、`git switch -c feature/issue1-rust-port` で作業ブランチを作る。
  - `docs/issue/1/PLANS.md` をコミットする。メッセージは `issue #1 の対応計画を追加 (#1)`。
- 完了条件: `git status` がクリーンで、`feature/issue1-rust-port` ブランチ上にいる。

### S2. 開発環境の整備  [x] 完了
- 担当: メイン
- 依存: S1
- 作業:
  - 利用者に `! sudo apt install pkg-config libfontconfig1-dev` を実行してもらう。
  - セッションのスクラッチパッドの一時ディレクトリに Slint の hello world を作る。`cargo run` でウィンドウが出ることを利用者に見てもらう。
    - 出なかった場合は、不足している開発用パッケージを調べて追加を頼む (候補: `libxkbcommon-dev`、`libwayland-dev`)。
- ⏸ 利用者確認: apt での導入と、ウィンドウが出たことの確認。
- 完了条件: Slint のウィンドウが Wayland 上で表示される。

### S3. 編集領域の方式を試作して比べる  [x] 完了
- 担当: general-purpose (試作)、メイン (比較結果の提示)
- 依存: S2
- 対象: `prototypes/editor-a/`、`prototypes/editor-b/` (比べ終えたら削除する。コミットはしない)
- 作業:
  - 案 A と案 B を、それぞれ最小限で作る。案 C は、A の結果を見て必要なら作る。
  - 次の点を確かめて、表にまとめる。
    1. C-x C-s の 2 打鍵のキー、C-SPC、M-w、C-g を、編集領域に届く前に受け取れるか
    2. カーソル位置 (行と桁) を常に正しく得られるか
    3. 範囲を選択して強調できるか (検索の一致を表示するため)
    4. 複数の編集を 1 回の undo にまとめられるか
    5. 日本語の IME: fcitx5 で変換中の文字が表示されるか、候補窓が正しい位置に出るか (Wayland と X11 の両方。X11 は `WINIT_UNIX_BACKEND=x11` か Xwayland で試す)
    6. 1 MB と 10 MB のファイル (10 万行程度) を開く時間、スクロールとキー入力の反応
    7. 行番号と、右端での折り返しを両立できるか
  - 確かめる項目のうち、IME は利用者に試してもらう。
- ⏸ 利用者確認: 比較の表を示し、編集領域の方式を決めてもらう (未決事項 1)。
- 完了条件: 比較の結果と決定を「方式」と「進捗ログ」に記録してある。試作のディレクトリを削除してある (B は S11 の参考に残し、S11 の完了時に削除する。改訂履歴を参照)。

### S4. ワークスペースの雛形と CI  [x] 完了
- 担当: general-purpose
- 依存: S3
- 対象: `Cargo.toml`、`crates/memo-core/`、`crates/rmemo/`、`Makefile`、`.github/workflows/ci.yml`、`rust-toolchain.toml` (任意)
- 作業:
  - 「方式」の構成どおりに、空のワークスペースを作る。`rmemo` は、空のウィンドウが出るだけの状態にする。
  - Makefile に `run`、`test`、`lint` (fmt --check と clippy)、`install`、`uninstall` を作る。
  - CI を作る。
    - ubuntu-latest: fontconfig の開発用パッケージなどを apt で入れ、`cargo fmt --check`、`clippy -D warnings`、`cargo test --workspace`、`cargo build --release` を実行する。
    - windows-latest: 同じことを実行する。
  - `.gitignore` に `prototypes/` を加える。
- 完了条件: ローカルで `make lint` と `make test` が通る。`make run` で空のウィンドウが出る。

### S5. memo-core: textio と osdep  [x] 完了
- 担当: general-purpose
- 依存: S4
- 対象: `crates/memo-core/src/{textio,osdep}.rs`
- 作業:
  - 元の windows ブランチの `memo/textio.py` と `memo/osdep.py` を移す。対象: `decode_bytes`、`encode_document`、`read_text`、`write_text`、`atomic_write_bytes`、`DiskStamp`、`disk_state`、`data_dir`、`local_data_dir`、`runtime_dir`、`default_font`、`default_newline`、`open_url`。
  - 元の版のテスト `tests/test_textio.py` と `tests/test_osdep.py` の全ケースを、Rust のテストに移す。
  - パーミッションと所有者のテストは `#[cfg(unix)]` にする。
- 完了条件: `cargo test -p memo-core textio osdep` が PASS する。移したケースの数を進捗ログに記録する。

### S6. memo-core: storage と theme  [x] 完了
- 担当: general-purpose
- 依存: S5
- 対象: `crates/memo-core/src/{storage,theme}.rs`
- 作業:
  - `memo/storage.py` と `memo/theme.py` を移す。対象は次のとおり。
    - `session.json` の読み書きと妥当性の確認、`.bak` への退避、旧キーの移行
    - 無名メモの名前の付け方と、名前が衝突したときの処理
    - `list_untitled`
    - `resolve_font`
    - `normalize_*`
  - 配色の表 (ライトとダーク) を定数として定義する。
  - `tests/test_storage.py` と `tests/test_theme.py` のケースを移す。
  - Python 版が書いた `session.json` を読めることを、テストで確かめる。
- 完了条件: `cargo test -p memo-core storage theme` が PASS する。

### S7. memo-core: keymap  [x] 完了
- 担当: general-purpose
- 依存: S4
- 対象: `crates/memo-core/src/keymap.rs`
- 作業:
  - `memo/keymap.py` をすべて移す。
  - `normalize` の入力は、GTK の keysym ではなく、OS に依存しない構造体 (キーの名前または文字と、修飾キー) にする。Slint の `KeyEvent` からその構造体を作る処理は S11 で作る。
  - `tests/test_keymap.py` の表形式のテストを移す。
- 完了条件: `cargo test -p memo-core keymap` が PASS する。

### S8. memo-core: search  [x] 完了
- 担当: general-purpose
- 依存: S4
- 対象: `crates/memo-core/src/search.rs`
- 作業:
  - `memo/search.py` (`smart_case_find`、`ISearch`、`QueryReplace`) を移す。
  - 位置は文字単位にする。小文字にすると長さが変わる文字 (İ など) も、元の版と同じ結果になるようにする。
  - `tests/test_search.py` を移す。
- 完了条件: `cargo test -p memo-core search` が PASS する。

### S9. memo-core: 文書モデルと編集のコマンド  [x] 完了
- 担当: general-purpose
- 依存: S5、S7、S8
- 対象: `crates/memo-core/src/editor.rs` (必要に応じて分ける)
- 作業:
  - 次のものを持つ文書モデルを作る。
    - 本文 (S3 で決めた方式に合わせる)
    - カーソル、マーク、`mark_active`、選択
    - undo / redo の履歴とまとまり (`begin_user_action` に当たるもの)
    - `modified`、`path` / `untitled_path`、改行コード、BOM、文字コード
    - kill-line の追記の状態
  - `memo/commands.py` のうち、表示上の行に依存しないコマンドを、このモデルの上に実装する。表示行単位の移動、scroll、IME は S11 で UI 側と合わせて作る。
  - 見出しの作り方 (`display_title`) を実装する。
  - 自動保存のデバウンスの判定は、時刻を引数で受け取る純粋な関数にする。
  - 元の版の `tests/test_commands.py` から、GUI に依存しない動き (kill-line の追記、delete-char の書記素単位、insert-tab、select-all、Windows のキーアサインでの違いなど) をテストとして書き起こす。
- 完了条件: `cargo test -p memo-core editor` が PASS する。

### S10. memo-core: preview と instance  [x] 完了
- 担当: general-purpose
- 依存: S5
- 対象: `crates/memo-core/src/{preview,instance}.rs`
- 作業:
  - preview:
    - comrak を使い、`memo/preview.py` の出力と同じ構造の HTML を作る (CommonMark + table + strikethrough、mode が 3 つ、CSP と nonce、`<meta` の無効化、Mermaid、行番号)。
    - `tests/test_preview.py` を移す。markdown-it と comrak で出力の細部が違う場合は、意味が同じ範囲で期待値を直す。直した箇所は一覧にして進捗ログに残す。
  - instance:
    - windows ブランチの `tkui/instance.py` の仕組み (JSON の形式、上限、authkey、negotiate) を、interprocess で実装する。
    - `tests/test_instance.py` に当たるテスト (2 つのプロセスで、受け渡しと認証の失敗を確かめる) を書く。
- 完了条件: `cargo test -p memo-core preview instance` が PASS する。

### S11. UI: ウィンドウと編集領域とキーの振り分け  [x] 完了
- 担当: general-purpose
- 依存: S6、S9
- 対象: `crates/rmemo/ui/*.slint`、`crates/rmemo/src/*.rs`
- 作業:
  - 画面を作る。上から、メニューバー、タブの帯 ([+]、×、◀ ▶ ▼)、編集領域 (S3 で決めた方式)、ミニバッファ、ステータスバー。
  - キーを振り分ける。
    - Slint のキーを、`memo-core::keymap` の表記に変えて引く。
    - 待ち状態 (C-x-、ESC-) を表示する。未定義のキーにはメッセージを出す。
    - IME で変換中は、キーをそのまま通す。
    - CapsLock を Ctrl として使えるようにする (「方式」の S3 の引き継ぎ事項にある回避策)。
  - 編集領域で次のものを動くようにする。
    - 表示行単位の移動、scroll
    - 行番号、現在行の強調
    - 右端での折り返し
    - 拡大と縮小
  - クリップボード (arboard) を組み込む。
    - Windows では改行を CRLF に変える。
    - Wayland では、arboard のインスタンスをアプリが終わるまで持ち続ける。
  - マウス: 選択を終えたらコピーし、右クリックで貼り付ける。左クリックでリージョンを解除する。
  - 外観を、システムに合わせる / ライト / ダークで切り替えられるようにする。
  - 変換中の文字を、本文の行に差し込んで描く。今の文節の先頭に縦線のカーソルを描く (「方式」の S3 の引き継ぎ事項)。
  - 試作 `prototypes/editor-b/` のコードを参考にする。このステップが終わったら削除する。
- 完了条件: `cargo build` が警告なしで通る。主なキーの操作を `i-slint-backend-testing` で確かめるテストを数件書き、PASS する。`prototypes/` を削除してある。

### S12. UI: ファイル操作、セッション、二重起動の防止  [x] 完了
- 担当: general-purpose
- 依存: S10、S11
- 対象: `crates/rmemo/src/{fileops,session,app}.rs`
- 作業:
  - 次の操作を、元の版の `fileops.py` と同じ確認の流れと文言で作る。
    - 開く、保存、名前を付けて保存 (rfd を使う)
    - 再読み込み
    - 閉じる
    - 終了 (`on_close_requested` と C-x C-c)
  - 確認のダイアログは自前の Slint ダイアログで作り、テストのときは差し替えられるようにする (元の版の `Dialogs` に当たる)。
  - 自動保存、session の保存と復元、コマンドライン引数、二重起動の防止を組み込む。
  - 元の版の `tests/test_files.py` の主なケースを結合テストにする。例: `session_restore`、`orphan_restored`、`restore_dedupes`、reload 系、`save_changed_overwrite`、`quit_missing`、`close_untitled` 系。
- 完了条件: `cargo test --workspace` が PASS する。

### S13. UI: インクリメンタルサーチと置換  [x] 完了
- 担当: general-purpose
- 依存: S11
- 対象: `crates/rmemo/src/isearch_ui.rs`、ミニバッファの `.slint`
- 作業:
  - `memo/isearch_ui.py` の動きを移す。対象: プロンプト (`I-search:`、Failing、Wrapped)、一致箇所の強調とスクロール、`MINIBUFFER_KEYS`、IME で入力した文字、他のコマンドのキーを押したら検索を終える処理、置換の 3 段階の入力。
  - `tests/test_search_ui.py` の主なケースを結合テストにする。
- 完了条件: `cargo test --workspace` が PASS する。

### S14. UI: メニュー、ヘルプ、フォント、プレビュー、About  [x] 完了
- 担当: general-purpose
- 依存: S11、S10
- 対象: `crates/rmemo/ui/menu.slint` など
- 作業:
  - メニューの項目と、キーの併記を作る。キーアサインを切り替えたら作り直す。
  - ヘルプのウィンドウを作る。
  - フォントを選ぶダイアログを作る。フォントの一覧は fontique か fontdb から取る。
  - プレビューを作る。一時ディレクトリに HTML を書いてブラウザで開き、終了時に片付ける。
  - About を作る。`AboutSlint` を表示する。
- 完了条件: `cargo test --workspace` が PASS する。メニューのすべての項目から、対応するコマンドを実行できる (結合テストで確かめる)。

### S15. OS ごとの仕上げ  [x] 完了
- 担当: general-purpose
- 依存: S12、S13、S14
- 対象: `Makefile`、`data/io.github.cbtks.Rmemo.desktop`、Windows 向けの設定 (`#![windows_subsystem = "windows"]`、エラーログ)
- 作業:
  - Ubuntu:
    - `make install` / `make uninstall` で `$(PREFIX)/bin/rmemo` と `.desktop` を導入、削除する。
    - `PREFIX=/tmp/xxx` で試す。
  - Windows:
    - コンソールを出さない設定にする。
    - パニックとエラーを `%APPDATA%\rmemo\error.log` に記録する。上限を超えたら切り詰める。
    - 名前付きパイプでの二重起動の防止と、ウィンドウを前面に出す処理を作る。
  - CI の windows-latest で全件 PASS させる。
- 完了条件: `make install PREFIX=/tmp/rmemo-test` と `make uninstall PREFIX=/tmp/rmemo-test` が成功する。CI がどちらの OS でも成功する (push するのは S22 なので、それまでは `act` で試すか、S22 の後に確かめる)。

### S16. テスト全件と静的確認  [x] 完了
- 担当: メイン
- 依存: S15
- 作業: `make lint` と `make test` を実行する。
- 完了条件: どちらも成功する。失敗があれば原因を特定し、該当するステップに戻る。テストの件数を進捗ログに記録する。

### S17. 性能の確認  [x] 完了
- 担当: general-purpose
- 依存: S16
- 作業: リリースビルドで、1 MB と 10 MB のファイルを開く時間と、キー入力の反応を測る。S3 で測った値と比べて大きく悪くなっていないことを確かめる。
- 完了条件: 測った値を進捗ログに記録した。

### S18. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S17
- 作業: `main` との差分をレビューする。指摘ごとに、修正するか、採らない理由を記録する。
- 完了条件: 未対応の指摘が無い。修正した場合は S16 をもう一度実行し、全件 PASS する。

### S19. Ubuntu での手動の受け入れ確認  [x] 完了
- 担当: メイン (手順の提示)、利用者 (確認)
- 依存: S18
- 作業: `RMEMO_DIR=/tmp/rmemo-try make run` で、次の確認項目を利用者に試してもらう。
  - キー操作の一覧のすべて (両方のキーアサイン)
  - 日本語の IME
  - マウス
  - タブがあふれたとき
  - 終了と再起動での復元
  - 外部での変更の検知
  - CP932 のファイル
  - プレビュー (Mermaid を含む)
  - 外観の切り替え
  - 二重起動
- ⏸ 利用者確認: 確認の結果。不具合があれば修正のステップを追加する。
- 完了条件: 利用者が承認した。

### S20. Windows 11 での手動の受け入れ確認  [x] 完了
- 担当: 利用者 (確認)、メイン (手順の提示)
- 依存: S19
- 作業:
  - Windows 11 で、ブランチを clone して `cargo build --release` するための手順を示す。
  - S19 と同じ確認項目に、Windows に固有の項目を加えて確かめてもらう。固有の項目は、`%APPDATA%\rmemo`、新しい文書の CRLF、BIZ UDゴシック、クリップボード (他のアプリとの CRLF のやり取り)、名前付きパイプでの二重起動の防止、ダークのタイトルバー。
- ⏸ 利用者確認: 確認の結果。
- 完了条件: 利用者が承認した。

### S21. ドキュメント  [x] 完了
- 担当: general-purpose
- 依存: S20
- 対象: `README.md`、`CLAUDE.md`、`LICENSE`
- 作業:
  - `README.md`: 元の memo の README の構成に合わせて、Ubuntu と Windows の導入方法、キー操作、ファイルの扱い、セッション、制限事項を書く。制限事項には、「Wayland と fcitx5 では、変換中の今の文節に色を付けられない (先頭に縦線のカーソルを出すだけ)」を入れる。Slint のライセンス表記も入れる。
  - `CLAUDE.md`: 「プロジェクトの流儀」の内容と、crate の構成を書く。
  - `LICENSE`: MIT ライセンス (著作権者は cbtks)。
- 完了条件: 書いた内容が実装と一致している。キー操作の一覧が `keymap` の表と一致していることを確かめた。

### S22. PR の作成  [x] 完了
- 担当: メイン
- 依存: S21
- 作業:
  - コミットを整理する。書式は「プロジェクトの流儀」に従う。
  - push して PR を作る。本文の構成は「プロジェクトの流儀」に従い、`Closes #1` を入れる。
  - CI が両方の OS で成功したことを確かめる。
- ⏸ 利用者確認: push と PR の作成の前に、コミットの一覧と PR の本文案を見せて承認を得る。
- 完了条件: PR の URL と、CI の結果を記録した。

### S23. 後始末  [x] 完了
- 担当: メイン
- 依存: S22
- 作業: 非スコープの項目 (remote-ssh は #2 で起票済み) と、作業中に見つけた別件について、issue にするかを利用者に確認する。承認されたものを起票する。
- ⏸ 利用者確認: 起票する項目。
- 完了条件: 起票した issue の番号を記録した。

## リスクと未決事項

### 未決事項

なし。

決定済み (2026-12-06):

- 編集領域の作り方は B (S3 で決定)。

- remote-ssh は別の issue #2 で扱う。
- OS で違う動きは、新しく作る文書の改行だけにする (「方式」の「OS ごとの違い」)。
- ライセンスは MIT。Slint は Royalty-free で使い、About に `AboutSlint` を表示する。
- 実行ファイルの名前は `rmemo`。データの場所は `~/.rmemo` と `%APPDATA%\rmemo`。
- PR は 1 つにまとめる。

### リスク

- 方式 B は、編集領域を自前で作る量が大きい。試作の見積もりでは、編集領域だけで約 3,500〜4,500 行になる。
- Slint の日本語 IME は、Ubuntu の Wayland と fcitx5 で使えることを、S3 で確かめた。X11 と Windows ではまだ確かめていない。X11 は S19、Windows は S20 で確かめる。
- CapsLock を Ctrl として使う回避策と、変換中の文字の受け取りは、Slint の不安定な API (`unstable-winit-030`) に頼っている。Slint の版を上げるときは、この 2 つを確かめ直す。
- Windows で文字の幅を測る方法 (MS ゴシック、BIZ UDゴシック) は、まだ確かめていない。
- プレビュー: markdown-it と comrak では出力の細部が違う。行番号の規則のように markdown-it の構文木に依存した部分は、完全には同じにならないおそれがある。
- Windows の実機は利用者にしか無い。CI では UI の動きの多く (IME、クリップボード、前面に出す処理) を確かめられない。
- Wayland では、arboard のクリップボードはアプリが終わると内容が消える。元の Tk 版でも同じ問題 (M-07) があった。
- Slint はバージョン 1.x で、まだ変化が速い。`Cargo.toml` でバージョンを固定し、`i-slint-backend-testing` は `=` で slint と同じバージョンにそろえる。

## 進捗ログ

<!-- plans-exec が追記する。YYYY-MM-DD S<番号>: <結果・判明したこと> -->

- 2026-12-06 S1: `feature/issue1-rust-port` を作成し、PLANS.md をコミットした。
- 2026-12-06 S2: `pkg-config` と `libfontconfig1-dev` は導入済みだった。slint 1.19.1 の hello world がビルド・リンクでき、Wayland 上でウィンドウ表示・日本語表示・閉じるボタンの動作を利用者が確認した。ウィンドウを 360x160px に固定したため中身がはみ出した (表示倍率の影響と見られる)。本体では固定サイズを使わず、レイアウトから決まる大きさ (preferred / min) を使う。
- 2026-12-06 S3: 試作 A (TextEdit) と B (ropey + 表示行だけ描画 + 見えない TextInput) を作った。A は undo のまとめが不可、1 MB で 1 打鍵約 300ms・10 MB で約 2.8 秒と重く、カーソル位置は i-slint-core の非公開 API とポーリングが必要。B は 10 MB でも 1 打鍵 0.13ms、undo のまとめ・強調・表示行 C-n/C-p・行番号が可能。案 C は A と同じ全文レイアウトの問題を抱えるため試作を省いた。利用者が B を Wayland + fcitx5 で試し、基本の日本語入力・C-s・M-%・C-/ は動作。問題: (1) GNOME の xkb-options `caps:ctrl_modifier` (CapsLock を Ctrl) が効かない、(2) 変換中の現在の文節が見分けにくい、(3) 折り返し有効時に行末付近の変換中の文字が見えない。原因調査と修正を試作 B で実施中。X11 の強制は `WINIT_UNIX_BACKEND` ではなく `env -u WAYLAND_DISPLAY` (winit 0.30)。
- 2026-12-06 S3: 試作 B を直し、利用者が再確認した。
  - (1) CapsLock: winit の ModifiersChanged から Control の押下を合成する回避策で、期待どおりに動いた。
  - (3) 折り返し: 変換中の文字を行に差し込んで折り返すようにし、行末でも全部見えるようになった。
  - 候補窓の位置: 問題なし。
  - 変換中の文字が消えることは無かった。
  - (2) 今の文節: fcitx5 が届けるのは `sel(bytes)=Some((n, n))` の 1 点 (今の文節の先頭) だけで、範囲は届かないとログで確定した。対応は、縦線のカーソルを描き、README の制限事項に書くこと。
  - 利用者が方式 B に決めた。引き継ぐことは「方式」に記録した。
  - A は削除した。B は本番の実装の参考にするため、S11 が終わるまで `prototypes/editor-b/` に残す (コミットはしない。S4 で `.gitignore` に入れる)。
- 2026-12-06 S4: ワークスペースを作った。
  - 構成: `memo-core` と `rmemo` の 2 つの crate、edition 2024、slint =1.19.1 (`unstable-winit-030` を有効にする)。
  - あわせて Makefile、`.desktop`、CI (ubuntu-latest と windows-latest) を作り、`.gitignore` に `prototypes/` を加えた。
  - `make lint` と `make test` が通った (テストは 0 件)。`make install` と `make uninstall` は、`PREFIX` をスクラッチパッドに向けて確かめた。`make run` でウィンドウが出ることは、`timeout 5` で確かめた。
  - app_id は `slint::set_xdg_app_id("io.github.cbtks.Rmemo")` で設定し、`.desktop` の StartupWMClass もこれに合わせた。Wayland で実際に効いているかは、S19 で目で見て確かめる。
  - CI の apt パッケージは、実際の runner ではまだ確かめていない。S22 で push した後に確かめる。
- 2026-12-06 S7: `keymap.rs` を移した。
  - テストは 42 件 PASS。元の test_keymap.py の 47 関数をすべて対応させ、`normalize` のケースを 10 件追加した。
  - 入力は `KeyInput { key: Key::Char | Named | Modifier, ctrl, alt, shift }` で受ける。
  - キーアサインは enum `Scheme` で持つ。S6 で JSON の文字列から作るときは、`normalize_scheme` と `as_str` を使う。
  - `should_swallow` (割り当ての無い Ctrl / Alt + 文字は入力しない) を、両方の OS で使う形で移した。C-c の例外が意味を持つのは Emacs 配置だけ。
  - `COMMAND_LABELS` と `help_text` も keymap に置いた。
  - S11 で Slint の KeyEvent を変換するときの注意は、`keymap.rs` の冒頭の doc コメントに書いた。
- 2026-12-06 S8: `search.rs` を移した。
  - テストは 28 件 PASS。元の 22 件を 1 対 1 で移し、6 件を追加した。追加したのは İ などの文字、100 万字の文書での置換、プロンプトとメッセージ。
  - 位置は文字単位で、入力は `&str`。
  - QueryReplace は、元の文書を前から 1 回だけ走査するようにした。全体の計算量は O(n)。
  - ropey から `&str` を作る費用をどうするかは、S9 で決める。
- 2026-12-06 S5: `textio.rs` と `osdep.rs` を移した。
  - テストは textio 42 件、osdep 14 件が PASS。元の test_textio.py の 38 関数はすべて移した。test_osdep.py は 17 件のうち 12 件を移した。
    - `system_prefers_dark` は移していない。外観は Slint の Palette で判定するため。
    - `open_url` はブラウザを起動してしまうので、テストしていない。
  - 追加した依存: encoding_rs、tempfile、opener。
  - CP932:
    - encoding_rs は WHATWG の Shift_JIS なので、Python の cp932 に合わせて補った。¥ と ‾ は `＿` に置き換える。¢ £ ¬ ‖ 〜 と外字 (U+E000〜E757) は、手で書いた対応表で変換する。
    - Python と違うのは、IBM 拡張の漢字を保存したときのバイト列だけ。Python は 0xED/0xEE 台、こちらは 0xFA 台になる。どちらも読めば同じ文字になる。
  - OS ごとの関数は、`Os` と `Env` を引数に取る形にし、どちらの OS の動きも Linux 上でテストできるようにした。
- 2026-12-06 S5〜S10 の依存: S6、S9、S10 を並行して進めるため、使う依存を先に memo-core の Cargo.toml にまとめて加えた (serde、serde_json、ropey、unicode-segmentation、comrak、interprocess、getrandom、base64、sha1、sha2)。ropey は `default-features = false, features = ["simd"]` にして、行の区切りを LF だけにした。
- 2026-12-06 S6: `storage.rs` と `theme.rs` を移した。
  - テストは storage 25 件、theme 4 件が PASS。元の test_storage.py の 17 関数はすべて移した。test_theme.py の `pick_scheme` と `color_scheme_name` は GtkSourceView と Adw 用なので移していない。
  - 確かめたこと: Python 版が書いた session.json を読み、書き戻すと内容が完全に一致する。Windows 版のリモートのタブ (`/ssh:...`) を含む session.json を読んでも落ちない。
  - ローカル時刻は、UI 側が `LocalTime` で渡す。
  - `HtmlMode` は storage にある。S10 のプレビューでもこれを使うよう指示した。
  - 配色の表 `Palette` (LIGHT / DARK) は、元の tkui/theme.py から移した。検索で一致した箇所の色と、変換中の文字の色は仮の値で、S11 で調整する。
  - 未知のキー (`remote_last` など) は、次に保存するときに消える。
- 2026-12-06 S9: 文書モデル `editor.rs` と、その下の `editor/{history,commands,tab,tests}.rs` を作った。
  - テストは 85 件 PASS。元の test_commands.py のうち、GTK に依存しない関数をほぼすべて移した。test_window.py、test_mouse.py、test_files.py の関係する部分も移した。
  - 移していないもの:
    - S11 に回す: 表示行での移動、scroll、IME
    - S12 に回す: ファイル I/O を伴うもの
  - 作りの要点:
    - コマンドは `run_command(name, &CommandCtx) -> Option<Outcome>` で実行する。結果の `Outcome` に、メッセージとクリップボードに入れる文字列を載せて返す。
    - undo のまとまりは、入れ子にできる。
    - `modified` は、undo で保存した時点まで戻ると未変更に戻る。
  - 元の GTK の挙動を確かめずに推測した点。S19 の手動確認で見る:
    - 複数行を字下げするとき、空行を飛ばす。
    - undo / redo の後のカーソルの位置。
    - 選択があるときの C-f / C-b は、端に畳まない。
    - Backspace で Hangul / Thai の特例を扱わない。
  - S11 で UI 側が受け持つこと (詳細は `editor.rs` の冒頭の doc コメント):
    - 表示行での移動の目標の列
    - 矢印キーなどで動かすときの `move_to`
    - IME の確定した文字を `type_text` に渡すこと
- 2026-12-06 S10: `preview.rs` と `instance.rs` を移した。
  - テストは preview 69 件、instance 36 件が PASS。instance のテストには、2 つのプロセスでの受け渡しと、2 つのプロセスが同時にサーバになろうとする場合を含む。memo-core 全体では 345 件が PASS し、`make lint` も通った。
  - preview の作り:
    - comrak の AST を加工して作る。行番号は sourcepos から付ける。
    - text モードでは、生の HTML を文字に変える。
    - 危険な URL (javascript: など) のリンクは外す。markdown-it はソースの表記をそのまま文字として残すが、comrak では中身の文字だけが残る。
  - markdown-it との違いで、期待値を直したのは 1 か所だけ: 取り消し線が `<s>` ではなく `<del>` になる。
  - text モードで、`a` の行の直後に `<div>` の行が続くとき、markdown-it は 1 つの段落にするが、comrak では 2 つの段落になる。
  - instance の作り:
    - 認証は HMAC-SHA256 の challenge-response で、HMAC は sha2 を使って書いた。
    - メッセージは「4 バイトの長さ + JSON」。
    - Windows の名前付きパイプは、interprocess ではタイムアウトを設定できない。受信側は、同時に処理する接続を 8 までにした。
  - Windows 向けの確認: `rustup target add x86_64-pc-windows-gnu` を入れ、`cargo check -p memo-core --all-targets --target x86_64-pc-windows-gnu` が通ることを確かめた。Windows での実行は、CI で確かめる。
- 2026-12-06 S11: 画面を作った。
  - 作ったもの: メニューバー (骨組み)、タブの帯 (◀ ▶ ▼ [+])、編集領域 (方式 B)、ミニバッファ (枠だけ)、ステータスバー。
  - キーの振り分け:
    - CapsLock を Ctrl として使える。
    - IME で変換中のキーは、そのまま通す。
    - 割り当ての無い Ctrl / Alt + 文字は入力しない。
  - 編集領域:
    - 行番号、現在行の強調、折り返し (UAX#14 と禁則処理)
    - 縦と横のスクロールバー、ズーム
  - マウス: ドラッグで選択、ダブルクリックで単語、トリプルクリックで行。選択を終えたらコピーし、右クリックで貼り付けて選択範囲を置き換える。
  - その他:
    - クリップボードは arboard を使う。Windows では CRLF に変える。
    - 外観は、システムに合わせる / ライト / ダーク。
    - 変換中の文字は本文の行に差し込んで描き、今の文節の先頭に縦線を描く。
  - memo-core に追加したモジュール:
    - `layout` (折り返しと表示行)
    - `tabstrip` (元の tkui/tabstrip.py を移した)
    - `selection` (単語と行の選択)
  - テストは memo-core 378 件、rmemo 20 件が PASS (i-slint-backend-testing を使い、ウィンドウを開かない)。`make lint` と、Windows 向けの `cargo check` も通った。`prototypes/` は削除した。
  - 性能 (10 MB、テスト用の固定幅フォント):
    - 1 打鍵 0.17〜0.23ms
    - C-n 約 0.2ms
    - 120 万字の 1 行への 1 打鍵は、27〜80ms (最適化していない)
  - 決めたこと:
    - 窓の見出しは `rmemo — {見出し}` にする。
    - 選択があるときの Left / Right は、選択の端に畳む。
    - トリプルクリックは、改行も含めて行を選ぶ。
  - 未解決:
    - 外観をライト / ダークに強制しても、メニューバーだけはシステムの色のまま。
    - GNOME の Wayland では data-control が無いので、arboard は Xwayland 経由で動くはず。他のアプリとの貼り付けは、まだ手で確かめていない。
  - 片付け: サブエージェントが終わらないシェル (標準入力を待つ `cat`) を残していたので、止めた。
- 2026-12-06 S12: ファイル操作、セッション、自動保存、コマンドライン引数、二重起動の防止を組み込んだ。
  - ファイル操作: 開く、保存、名前を付けて保存、再読み込み、閉じる、終了。
  - ダイアログ:
    - trait `Dialogs` にまとめた。ファイルの選択は rfd、確認は自前の Slint のダイアログ (上から 1/3、左右中央) を使う。テストでは `FakeDialogs` に差し替える。
    - 追加した依存: rfd 0.18、chrono。
  - テストは rmemo 79 件、memo-core 378 件が PASS。元の test_files.py の主なケースを結合テスト 59 件に移した。`make lint` と、Windows 向けの `cargo check` も通った。
  - 起動を確かめた: 実機で `timeout 5` で起動し、session.json が書かれた。二重起動では、後から起動したほうが終了コード 0 で終わった。
  - 元の版と変えた点:
    - 無名メモを削除するときの確認の補足に、実際のデータの場所を出す。
    - 名前を付けて保存の初めの名前: Windows では、使えない文字を `_` に置き換える。
    - 名前を付けて保存の初めの場所: 名前のあるタブは、そのファイルのあるフォルダから始める。
    - 保存の文字コードとメッセージは、windows ブランチに合わせた。上書きは元の文字コードのまま、名前を付けて保存は UTF-8。
    - 無名タブの自動保存ファイルは LF で書く。
    - ズームと折り返しを変えたときも、session を保存する。
  - S12 の対象外だが直したもの: storage.rs で、範囲外の `active` を 0 ではなく最後のエントリに丸めるようにした。元の版の期待に合わせたもの。
  - 実機では未確認: rfd のファイルダイアログ (Wayland の portal)、確認ダイアログの見た目、ウィンドウを前面に出す処理。
- 2026-12-06 S13: インクリメンタルサーチと置換の UI (`isearch_ui.rs`) を作った。
  - テストは rmemo 126 件が PASS。元の test_search_ui.py の主なケースを、結合テスト 47 件に移した。移していないのは、GTK の delegate に固有の 1 件だけ。
  - 元の版と変えた点:
    - フォーカスが外れたことを、Slint の has-focus では判定できない。ウィンドウが非アクティブになっても落ちるため。代わりに、クリック、タブの切り替え、メニューから別のコマンドを実行したときに、検索を終える。
    - 一致した箇所へのスクロールは、最小限だけ動かす。元の版の scroll_to_mark(0.1) とは違う。
    - 検索中に C-g を押すと、検索を中断するだけで、リージョンは解除しない。元のコードに合わせた。
  - 性能: 検索語に大文字が無いとき、ISearch はキーを押すたびに文書全体を小文字にする。10 MB での速さは S17 で測る。
- 2026-12-06 S11 の手動確認: 利用者が S11 の版 (`a532169`) を試した。
  - OK だった項目: 日本語入力、CapsLock を Ctrl として使うこと、マウス、折り返しとズーム、外観の切り替え。
  - 指摘 1 (タブの帯):
    - ◀ ▶ を押したら、今のタブも切り替えてほしい。GTK 版と同じ動き。
    - ◀ ▶ などのボタンが大きすぎる。
  - 指摘 2 (外観): 今の外観がシステム / ライト / ダークのどれか、メニューで分からない。
  - 対応: 指摘 1 と指摘 2 を、S14 の作業に加えた。
- 2026-12-06 S14: メニュー (全 44 項目)、キー操作一覧、フォントの選択、プレビュー、About を作った。
  - ウィンドウの作り: キー操作一覧と About は、別のウィンドウにした。フォントの選択は、メインのウィンドウに重ねて出す。
  - テストは rmemo 159 件、memo-core 378 件が PASS。メニューのすべての項目から、対応するコマンドを実行できることを確かめた。
  - メニューの今の状態の表示:
    - Linux で Slint が描くメニューは、チェックの印を描かない。そこで、ラベルの先頭に印を付けた。
    - ラジオ項目は、選んでいるものが `●`、ほかが `○`。
    - チェック項目は、オンが `✓`、オフが全角の空白。
  - 外観をライト / ダークに強制したとき: `Palette.color-scheme` を上書きする。システムの外観は、表示しないプローブのウィンドウで読む。メニューバーの色が実際に追従するかは、手動で確かめる。
  - S11 の手動確認での指摘への対応:
    - ◀ ▶ を押すと、今のタブを前 / 次に切り替える。端では止まる。
    - ボタンの見た目を 18x18px にした。
    - [+] に、キーを添えた説明 (ツールチップ) を付けた。
  - 元の版と変えた点:
    - プレビューは、既定のブラウザで開く。失敗したときのメッセージは「ブラウザを起動できません: …」。
    - フォントの選択は、自前の一覧にした。等幅かどうかは、fontique の monospace の分類で判定する。
    - キーアサインで、今選んでいるものをもう一度選んだ場合は、元の版に合わせた。メッセージを出し、session を保存するが、メニューは作り直さない。
- 2026-12-06 S15: OS ごとの仕上げを入れた。
  - 共通:
    - エラーログ: `<data_dir>/error.log` に書く。両方の OS で使う。200KB を超えたら、後ろの 100KB だけ残す。
    - `make install` / `make uninstall` を、`PREFIX` をスクラッチパッドに向けて確かめた。`desktop-file-validate` も OK。
  - Windows 向け (windows-sys を使う):
    - コンソールを出さない。
    - 前面に出す処理: 送る側で AllowSetForegroundWindow を呼ぶ。受ける側は SW_RESTORE と、200ms だけ最前面にする方法で前に出す。
    - タイトルバーを、ダークの外観に合わせて暗くする。
    - フォントの代わりを順に探す: BIZ UDゴシック → BIZ UDGothic → MS ゴシック → MS Gothic。
  - CI: desktop-file-utils と、install / uninstall を確かめるステップを加えた。
  - Windows 向けの `clippy -D warnings` (gnu target) は通った。Windows での実行と CI はまだ確かめていない。S22 で push した後に CI を確かめるまで、このステップは完了にしない。
- 2026-12-06 S12〜S14 の手動確認: 利用者が `14ec9ad` の版を試した。
  - OK だった項目: ファイル、セッション、外部での変更、検索と置換、メニュー、フォントの選択、プレビュー、二重起動。
  - 指摘:
    - キー操作一覧と About の窓の見出しが、文字化けする。
    - About の Slint のロゴが、大きすぎる。
  - 原因の見立て:
    - GNOME の Wayland では、winit が sctk-adwaita で窓の枠を自分で描く。
    - sctk-adwaita の `ab_glyph` は、1 つのフォントだけで描き、無い文字を別のフォントで補わない。そのため日本語が化ける。
  - 対応: 修正をサブエージェントに任せた。
  - 片付け: S15 のサブエージェントが、標準入力を待つ python のシェルを残していたので、止めた。
- 2026-12-06 窓の見出しの文字化けを直した。
  - 直し方: Linux だけ、winit の feature `wayland-csd-adwaita-crossfont` を有効にした。crossfont は、無い文字を別のフォントで補う。
  - crossfont を vendor した理由:
    - sctk-adwaita 0.10.1 が求める crossfont 0.8 は、fontconfig-sys 5 に依存する。
    - Slint の fontique は fontconfig-sys 6 に依存する。
    - 両方が `links="fontconfig"` を持つので、同時には使えない。
  - そのため、crossfont 0.9.0 (Apache-2.0) を `third_party/crossfont` に置き、`[patch.crates-io]` で差し替えた。winit が crossfont 0.9 に対応したら外す。
  - CI の apt に `libfreetype-dev` を加えた。
  - About の AboutSlint は、200x110px に収めた。
  - 利用者が 3 点を確かめ、どれも OK だった: キー操作一覧と About の見出し、日本語のタブ名でのメインの窓の見出し、ロゴの大きさ。
- 2026-12-06 S16: `make lint` は警告 0 件。`make test` は memo-core 378 件と rmemo 164 件が PASS、1 件は ignored (速さを測るテスト)。Windows 向けの `cargo check` も通った (`85aa350`)。
- 2026-12-06 S17: リリースビルドで速さを測った。測るテストは `crates/rmemo/src/tests_perf.rs` (`cargo test --release -p rmemo -- --ignored --nocapture --test-threads=1 perf_`)。i-slint-backend-testing でウィンドウなし、テスト用の固定幅フォント、日本語と ASCII を混ぜた 1 行約 80 字のファイル。コードは直していない。
  - 開く (読み込み、デコード、最初の描画): 1 MB 3.2ms、10 MB 22ms、10 MB の CP932 25ms (S3 の B: 10 MB 18ms)。
  - キー入力 (10 MB、1 回あたりの中央値。最大も 2ms 未満。先頭、中間、末尾で差は小さい):
    - 折り返しなし: 入力 0.18ms、Backspace 0.18ms、Return 0.08ms、C-n / C-p 0.15ms、C-v / M-v 0.22ms、M-> / M-< 0.14ms
    - 折り返しあり (F2): 入力 0.22〜0.26ms、Backspace 0.23〜0.25ms、Return 0.16ms、C-n / C-p 0.17〜0.24ms、C-v / M-v 0.27〜0.44ms、M-> / M-< 0.21〜0.27ms
    - 1 MB も同じ値 (ファイルの大きさにほぼ依らない)。S3 の 1 打鍵 0.13ms、S11 の 0.17〜0.23ms と同程度。
  - ISearch (10 MB): 検索語に大文字が無いと、1 キーごと、C-s、C-r の 1 回が 27〜35ms (文書全体の小文字化が原因。一致の有無、ASCII か日本語かに依らない)。大文字を含む検索語は 1.2ms (C-r は 6ms)。100ms を大きく下回るので、キャッシュはしていない。
  - 置換: `!` で 109,890 件を 72ms、その undo は 37ms (S3 の全置換 45ms、undo 17ms)。
  - 保存: C-x C-s 6ms、無名タブの自動保存は作成を含めて 8ms (2 回目 5ms)。
  - 120 万字の 1 行 (改行なし): 読み込みと描画 17ms。1 打鍵は、折り返しなしで先頭 26ms、中間 52ms、末尾 78ms。折り返しありで先頭 84ms、中間 122ms、末尾 162ms。C-f は折り返しなしで 39〜117ms、ありで 74〜239ms。S11 の 27〜80ms と同じ桁で、長い 1 行の対策は未実施 (カーソルより前の文字数に比例する)。通常の行の長さでは問題にならないので、今回は直さない。
  - 結果: S3 の値から大きく悪くなっていない。通常の行の長さでは、どの操作も 1ms 未満 (ISearch を除く)。
- 2026-12-06 S18: `/code-review` (`main...HEAD`) の指摘は 8 件。5 件を直し、3 件は直さなかった。
  - 直した 5 件:
    - (2) ファイルダイアログを出せなかったとき、コールバックに `None` を渡して呼ぶ。終了の処理が止まらない。
    - (3) 検索欄で複数の文字をまとめて消したとき、`ISearch::backspace_to` で検索語を正しく戻す。
    - (4) error.log を 0600、データのディレクトリを 0700 で作る。
    - (5) セッションの今のタブが壊れていたとき、それより手前で最後に残ったタブを選ぶ。元の版の fileops.py と同じ。
    - (8) 仮名の後の「ー」を、手前の仮名と同じ単語として選ぶ。
  - 直さなかった 3 件:
    - (1) Ctrl+H/I/M/[ が取り違えられるという指摘。
      - winit は Ctrl+H を `"h"` として渡すので、問題は起きない。
      - 制御文字で届くのは、BackSpace などのキーそのものを押したときだけ。
      - これを確かめるテストを足した。
    - (6) 複数行を Tab で字下げしたあと、選択が消えるという指摘。元の版の `commands.py` も選択を解除するので、そのままにした。
    - (7) 保存したあとのディスクの記録に、わずかな隙間があるという指摘。元の版の `tab.py` と同じ作りで、直すと影響が広いので見送った。
  - テスト: memo-core 380 件、rmemo 168 件が PASS、4 件は ignored。`make lint` と、Windows 向けの clippy も通った。
  - 事故: 修正の途中のテストが、本物の `~/.rmemo/error.log` (250 バイト) を作った。いまはテストから書かないようにしてある (`cfg(not(test))`)。ファイルを消すかどうかは、利用者に任せた。
- 2026-12-06 S19 の 1 回目: 利用者が `7c1600c` の版を試した。
  - OK だった項目: CP932、タブがあふれたとき、元の GTK 版と同じ動きかどうかの推測、X11 の IME、Dock のアイコン。
  - キー操作一覧のキー: 両方のキーアサインで、C-[ を除いて OK。
    - C-[ は ESC / Meta の代わりにならない。
    - 元の memo にもこの機能は無く、利用者も要らないとした。そのため、仕様は変えない。手順に入れたのは、手順を作るときの誤り。
  - 指摘:
    - キー操作一覧の窓を、スクロールできない。
    - 「ひらがなー」の「ー」の右半分をダブルクリックすると、次の空白が選ばれる。
    - 検索欄で、マウスで範囲選択して BackSpace を押すと、選んだ文字ではなく、検索語の末尾の文字が消える。
  - 対応: 3 つの指摘の修正を、サブエージェントに任せた。
- 2026-12-06 S19 の 1 回目の指摘を直した。
  - キー操作一覧の窓:
    - `ScrollView` の中身の大きさを決めるようにした。
    - ホイール、↑↓、PageUp / PageDown、Home / End、C-n / C-p、C-v / M-v で動かせる。
  - ダブルクリックとトリプルクリック:
    - クリックした位置を、文字の境目に丸めずに使う。ポインタの下にある文字で単語や行を選ぶ (`layout::char_at_x`)。
    - 行末より右をダブルクリックすると、最後の単語を選ぶ。
  - 検索欄:
    - 選択している部分があるときは、BackSpace、Delete、C-h で、その部分を消す。
    - そのあと、`on_minibuffer_edited` で検索語を合わせる。
  - テスト: memo-core 380 件、rmemo 175 件が PASS。
- 2026-12-06 S19 の 2 回目: `4486516` の版で、キー操作一覧のスクロール、ダブルクリック、検索欄での選択した部分の削除を、利用者が確かめた。どれも OK だった。これで利用者が承認し、S19 を完了にした。
- 2026-12-06 S20: Windows でソースを取れるように、ブランチ feature/issue1-rust-port だけを push した (PR はまだ作らない)。利用者の承認を得ている。
- 2026-12-06 S20: push したあと、最初の CI は両方の OS で失敗した。
  - 原因: このリポジトリは、SHA-256 のオブジェクト形式を使っている。actions/checkout@v5 は SHA-1 のリポジトリを作ってから取得するので、「couldn't find remote ref」で失敗した。
  - 対応: ci.yml の取得の手順を書き換えた。`git init --object-format=sha256` のあと、`github.sha` を depth 1 で fetch する。認証には `github.token` を使う。
  - この手順は、手元で取得できることを確かめた。
- 2026-12-07 S20 の 1 回目: 利用者が Windows 11 で `019df65` の版を試した。
  - OK だった項目:
    - キー操作一覧のキー (両方のキーアサイン)
    - タブがあふれたとき
    - 終了と再起動での復元
    - 外部での変更の検知
    - CP932
    - プレビュー
    - 外観の切り替え
    - 新しい文書が CRLF になること
    - フォント
    - クリップボード
    - コンソールの窓が出ないこと
    - データの場所 (%APPDATA%)
    - 最小化していた窓が二重起動で前面に出ること
  - 指摘:
    - (W1) MS-IME:
      - 変換候補の一覧が、入力中の文字を覆って隠す。
      - 文節は見分けられるが、ダークのときは見づらい。
    - (W2) クリックした位置がずれる。実際より下の位置をクリックしたように動く。
      - メニューバーとタブの帯の間に、1 行分のすき間が空く。
      - 外観を切り替えると、直ることがある。
    - (W3) 名前を付けて保存のファイルの種類が「All Files」しかない。
    - (W4) 二重起動でファイルを渡したあと、先に起動していた rmemo で IME を日本語入力に切り替えられなくなる。
      - 先に起動していた窓を最小化しておくと、W4 も W2 も起きない。
    - (W5) 外観とタイトルバー:
      - システムはダークの設定。ライトに強制して起動し直すと、タイトルバーが黒い。メニューバーと IME の候補の一覧もダークになる。
      - ダークに強制すると、プルダウンのメニューの配色がダークにならない。
- 2026-12-07 S20 の W1〜W5 を、ソースを読んだ推測で直した。詳細は `docs/issue/1/WINDOWS.md` の表を参照。
  - CI の windows-latest で落ちたテストが 8 件あった。テストが Linux を前提に書かれていたためで、テストのほうを直した。
    - 改行の既定
    - OS のエラーの文言
    - 既定のフォント
    - `file:///C:/` の URI からパスに戻す処理
  - 利用者の発案で、Windows 側でも Claude Code に調べてもらう。指示書は `docs/issue/1/WINDOWS.md`。
    - 作業するのは `fix/issue1-windows` ブランチ。
    - 報告は `docs/issue/1/WINDOWS-REPORT.md`。
  - テスト (Linux): memo-core 380 件と rmemo 176 件が PASS。Windows 向けの clippy も通った。
- 2026-12-07 CI (run 47668180910、`e980682`): ubuntu-latest と windows-latest の両方で成功した。S15 の完了条件のうち、CI の部分を満たした。
- 2026-12-07 S20: Windows 側の Claude Code が調べた結果 (`docs/issue/1/WINDOWS-REPORT.md`) を取り込んだ。
  - 取り込み方: `fix/issue1-windows` の 2 つのコミットを cherry-pick した。
  - W1、W3、W5: Ubuntu 側の修正で、直っていた。
  - W2:
    - 本当の原因: muda の `SetMenu` で、クライアント領域が縮む。ところが femtovg の GL の描画面は、古い高さのまま残る。
    - 直し方: `winos::fit_frame_to_menu` で、窓をメニューバーの高さの分だけ高くする。
    - 推測で入れた、250ms ごとの補正は外した。
    - 起動のたびに窓が 20px ずつ縮む不具合も、これで直った。
  - W4:
    - 本当の原因: Windows で `show()` を呼び直すこと。`focus_window` (Alt の偽装) ではなかった。
    - Ubuntu 側の修正で直っていた。IME を許可し直す処理は外した。
  - 既知の制限 (README に書く):
    - IME の変換候補の色は、システムに従う。
    - uxtheme の序数 133 / 135 / 136 と、muda の非公開のメッセージ 201 に頼っている。
    - W2 の回避は、Slint を更新したときに確かめ直す。
  - session.json の先頭に BOM があると、壊れたものとして扱う。元の版の storage.py も `json.loads(raw.decode("utf-8"))` で同じ扱いなので、変えない。
  - 取り込んだあと、Linux の lint で、Windows 以外では使わない `fit_frame_to_menu` が dead_code の警告になった。`cfg_attr` で許可した。
  - テスト:
    - Linux: memo-core 380 件と rmemo 176 件が PASS。Windows 向けの clippy も通った。
    - Windows: Windows 側の実行で、363 件と 175 件が PASS。
- 2026-12-07 S20: 利用者が Windows で、W1〜W5 を手作業でも確かめた。どれも OK。これで利用者が承認し、S20 を完了にした。`fix/issue1-windows` ブランチは、main に取り込んでから消す (S23)。
- 2026-12-07 S21: `README.md` を書き直し、`CLAUDE.md` と `LICENSE` (MIT、cbtks) を作った。
  - README の構成: インストール、使い方、両方のキーアサインのキー表、画面、ファイルの扱い、セッション、元の memo との違い、制限事項、テスト、ライセンス。
  - README のキー表は、`keymap` の表から作った。`keymap::tests::readme_key_tables_match_keymap` が、両者の一致を確かめる。
  - F2 (折り返し) は S3 の試作にしかなく、元の版にも無いので、割り当てていない。README では、メニューから切り替えると書いた。
  - テスト: memo-core 381 件と rmemo 176 件が PASS。
- 2026-12-07 S22: PR #3 (https://github.com/cbtks/rmemo/pull/3) を作った。CI は `6cf01f9` で、ubuntu-latest と windows-latest の両方で成功した。push と PR の作成は、利用者の承認を得て行った。

## 改訂履歴

- 2026-12-06 初版
- 2026-12-06 利用者のレビューを反映した。
  - remote-ssh を別の issue #2 として起票し、非スコープにした。
  - OS で違う動きを、新しく作る文書の改行だけにした。CP932 の判定、右クリックで選択範囲を置き換える動き、既定のブラウザ、割り当ての無い Ctrl / Alt + 文字の扱いは、両方の OS でそろえる。
  - 既定のフォントとデータの場所は、OS ごとの既定のままにする。
  - ライセンスを MIT と Slint の Royalty-free に決めた。
  - 名前を `rmemo`、データの場所を `~/.rmemo` と `%APPDATA%\rmemo`、環境変数を `RMEMO_*` に決めた。
  - PR を 1 つにまとめることにした。
  - S2 から方針の確認を外した。
  - 状態を「承認済み」にした。
- 2026-12-06 S3 の結果を反映した。
  - 編集領域の方式を B に決めた。試作で分かったことを「方式」に記録した。
  - 試作 B は削除せず、S11 の参考として残すことにした。
  - S11 に、CapsLock の回避策、変換中の文字の描き方、試作の削除を加えた。
  - S21 の README に、今の文節についての制限事項を加えた。
  - 「未決事項」と「リスク」を更新した。
- 2026-12-06 利用者の要望で、タブの帯の ◀ ▶ の動きを、Windows 版 (表示の範囲を送るだけ) から GTK 版 (今のタブも切り替える) に変えた。仕様 6 にあたる。
- 2026-12-06 利用者の決定: crossfont 0.9.0 を `third_party/crossfont` にコピーして使う (案 a)。理由は、Wayland で窓の見出しの日本語が化けるのを防ぐため。winit が crossfont 0.9 に対応したら外す。
