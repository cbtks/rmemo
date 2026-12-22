# issue #16: ウィンドウの位置を終了時に保存し、次の起動で復元する

- 状態: 完了 (2026-12-22)
- issue: https://github.com/cbtks/rmemo/issues/16
- ブランチ: `feature/issue16-window-position`
- 作成: 2026-12-22

## 背景と目的

xmemo は、終了時にウィンドウの大きさを保存して戻すが、位置は戻さない。位置も保存して戻す。ただし、前回の終了時からディスプレイの数や解像度が変わっていたら、保存した位置を捨てて、適切な位置で起動する。rviewer の cbtks/rviewer#19 (PR cbtks/rviewer#20。計画は rviewer の `docs/issue/19/PLANS.md`) と同じ方式にする。

完了条件:

1. Windows と X11 で、動かした窓が次の起動で同じ位置に出る。違う位置に一瞬出てから動くこと (ちらつき) が無い。X11 は、Wayland の上の XWayland で確かめられる範囲とする (X11 のセッションは評価できる環境が無い)。
2. ディスプレイの数、解像度、並べ方のどれかが変わっていたら、保存した位置を使わない。どの場合も、窓が画面の外に出たまま起動しない。
3. Wayland では、今と同じく大きさだけを戻し、エラーにならない。

## 現状の調査結果

### xmemo

- 保存: `App::build_session` が `window_size` (Slint の窓の大きさを拡大率で割った論理 px) を `Session` の `width`、`height` に入れる (`crates/rmemo/src/session.rs:144`、`:188`)。`session.json` の `window` (`width`、`height`) に書く (`crates/memo-core/src/storage.rs:186`、`:337`)。形式は元の memo と互換 (README の「データの場所とセッション」)。
- 復元: `restore_inner` が、窓を作る前に `set_size` で大きさを渡す (`session.rs:253`)。位置は指定せず、OS に任せている。
- 最大化したまま終了すると、最大化した大きさが保存され、次は最大化していない大きな窓で開く (コードを読んだ結果)。
- Windows では、窓ができた後に `winos::fit_frame_to_menu` でメニューバーの分だけ窓を高くする (`crates/rmemo/src/main.rs:116`、`crates/rmemo/src/winos.rs:220`)。`SWP_NOMOVE` を使うので、位置は変わらない。最大化と最小化のときは何もしない。
- 二重起動の防止で、後から起動したものは、動いている窓を前面に出す (`startup.rs` の `raise_window`)。位置は変えない。
- winit の `CustomApplicationHandler` (`BackendSelector`) はまだ使っていない。winit のイベントは `winit_hook.rs` で見ている。
- `error.log` への記録は `errlog::write`、キーの記録などは `RMEMO_DEBUG=1` のとき (`errlog::debug_enabled`)。

### Slint 1.19.1 と winit 0.30 (rviewer #19 で調べた結果)

- 窓はイベント ループが回り出してから作られる。作る前の `Window::set_position` は作るときの属性として覚えられ、窓は見えないまま作られて位置が決まり、その後に表示される。作る前に位置を渡せば、ちらつかない。
- ディスプレイの一覧 (`available_monitors`) は、窓かイベント ループからしか取れない。`BackendSelector::with_winit_custom_application_handler` で渡すハンドラの `resumed` は、窓を作る直前に `ActiveEventLoop` 付きで呼ばれる。ここで一覧を調べて `set_position` を呼べる。
- `BackendSelector` は `SLINT_BACKEND` に従う。ただし、使えない名前のときはエラーになる (今は警告して既定の方式で起動する)。
- X11 では、作るときの位置が「利用者の指定」としてウィンドウ マネージャーに渡る。従うかはウィンドウ マネージャーによる。
- Wayland では、位置の取得はエラー、設定は何もしない。`slint::Window::position()` はエラーを (0, 0) にしてしまうので使えない。winit の `outer_position()` を直接見る。winit の `is_wayland()` で Wayland かが分かる。
- ディスプレイごとに、左上の座標、大きさ (物理 px)、拡大率が取れる。タスク バーを除いた範囲は取れない。

### 確かめられる環境

- 開発機 (Windows 11) は、ディスプレイ 1 台 (1920x1080、拡大率 150%)。複数のディスプレイと、違う拡大率の組み合わせは試せない。
- ディスプレイの構成の変化は、`session.json` に保存した構成を書き換えれば、実際に解像度を変えずに試せる。
- 利用者の Ubuntu は Wayland のセッションだけ。Wayland の確認は利用者にお願いする。X11 のコードは、`env -u WAYLAND_DISPLAY` で XWayland の窓として起動すれば動かせる。ウィンドウ マネージャーは Wayland と同じ GNOME なので、X11 のセッションの確認の代わりにはならない。CI のテストは画面なしなので、判定の関数と保存の形だけを確かめる。

## プロジェクトの流儀

出典は `CLAUDE.md`。

- 開発機に `make` は無い。cargo を直接実行する。
- 静的確認: `cargo fmt --all --check` と `cargo clippy --workspace --all-targets -- -D warnings`。
- テスト: 全件は `cargo test --workspace`。部分は `cargo test -p memo-core <名前の一部>`、`cargo test -p rmemo <名前の一部>`。
- 実際のデータ (`~/.xmemo`、`%APPDATA%\xmemo`、古い `~/.rmemo`、`%APPDATA%\rmemo`、`~/.memo`、Store 版の場所) に触れない。手で試すときも `RMEMO_DIR` を一時フォルダに向け、`RMEMO_SINGLE_INSTANCE=0` を付ける。
- ロジックは GUI に依存しない `memo-core` に置き、画面なしでテストする。`rmemo` は、状態を Slint に映して、入力を `memo-core` に渡す層。OS ごとの値は `memo-core::osdep` に集める。文言とコメントは日本語。
- 動きの OS 差は作らない (例外は改行)。今回の Wayland の扱いは例外として `CLAUDE.md` に書く。
- 保存するものを変えたら、`PRIVACY.md` (日本語と英語) も直す。元の memo との違いは README の「元の memo との違い」に残す。
- Slint は `=1.19.1`。`unstable-winit-030` の API に頼る箇所が増えるので、`CLAUDE.md` の該当の記述に足す。
- コミットは日本語の要約 + `(#16)`。2 行目は空行。PR 本文は `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #16`。
- push、PR の作成、issue の起票とコメントの前に、利用者の承認を得る。

## 方式

### 復元の時機

| 案 | 内容 | 利点 | 欠点 |
|---|---|---|---|
| **A (採用)** | winit のハンドラの `resumed` で、窓を作る直前にディスプレイを調べて位置を渡す | ちらつかない。Windows と X11 で同じコード。`unsafe` が要らない | 起動の最初に `BackendSelector` を使う |
| B | 窓ができた後に動かす | 変更が少ない | 違う位置に一瞬出てから動く |
| C | 起動の前に OS の API で調べる | ちらつかない | OS ごとに別のコードと `unsafe` が要る |

A では、`BackendSelector` の `select` が失敗したら (使えない `SLINT_BACKEND` など)、`errlog::write` に書いて、位置を戻さずに今と同じ起動を続ける。

### 決めたこと (rviewer #19 の決定 1〜4 と同じ。2026-12-22、利用者)

1. **Wayland**: 今のまま大きさだけを戻す。位置は渡さず、保存もしない。Windows と X11 だけで位置を戻す。`CLAUDE.md` の「動きの OS 差は作らない」の例外になる。
2. **変わったとみなす条件**: ディスプレイの数と解像度に加えて、並べ方 (それぞれの左上の座標) が違うときも捨てる。座標の意味が変わるため。拡大率だけの変化では捨てない。
3. **捨てたときの位置**: 今と同じく OS に任せる (初めての起動と同じ)。
4. **最大化、最小化、全画面のまま終了したとき**: 大きさも位置も、前に保存した値を残す。最大化の状態そのものは戻さない。今は最大化の大きさが保存されるので、動きが変わる。X11 では全画面かを winit から取れないことがあるので、窓の中身がディスプレイと同じ大きさかでも判断する (rviewer の `/code-review` の指摘)。

### 保存の形

`session.json` に項目 `window_position` を足す。元の memo と互換の `window` (`width`、`height`) は変えない。

```json
"window_position": {
  "x": 120,
  "y": 80,
  "displays": [{ "x": 0, "y": 0, "width": 1920, "height": 1080 }]
}
```

- 値は物理 px。`x`、`y` は枠を含む窓の左上。`displays` は左上の座標の順に並べる。
- 位置が無いときは項目を書かない。形が違うときは、ほかの項目と同じく無いものとして扱う。

### 復元の判定 (`memo-core` の純粋な関数)

次をすべて満たすときだけ、保存した位置を返す。

1. 今のディスプレイの一覧が空でなく、保存したものと同じ (順序は問わない)
2. 窓の上端の帯 (幅は窓の幅、高さ 32 px) が、どれか 1 つのディスプレイと、幅 100 px 以上、高さ 16 px 以上重なる。窓の幅は、保存した論理 px に、今のディスプレイの拡大率のうち最も小さいものを掛けて物理 px にする (窓を作る前なので、どのディスプレイの拡大率になるかが決まらない。幅を小さめに見て、迷う位置では戻さない側に倒す)

## スコープ

### 対象

- 位置とディスプレイの構成の保存、復元、破棄の判定とそのテスト
- 最大化、最小化、全画面のまま終了したときに保存する値
- README、CLAUDE.md、PRIVACY.md

### 非スコープ

- 最大化の状態の復元: 要望に無い。S7 で、起票せずにこの記録にとどめると利用者が決めた (要望が出たら起票する)。
- Wayland での位置の復元: アプリからは扱えない。
- 起動中にディスプレイを外したときの移動: OS とウィンドウ マネージャーの仕事。
- 複数の xmemo の窓の位置をずらすこと: 二重起動の防止があるので、窓はふつう 1 つ。`RMEMO_SINGLE_INSTANCE=0` で複数開いたときは、最後に閉じた窓の位置を使う (大きさの保存と同じ扱い)。
- Microsoft Store 版での確認: 位置の処理はパッケージかどうかで変わらないので、自分でビルドした版で確かめる (`-Run` の登録を外すとパッケージ版のデータが消えるため、使わない)。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業: `main` を最新にして `feature/issue16-window-position` を作り、この計画をコミットする
- 完了条件: `git status` がクリーンで、作業ブランチ上にいる

### S2. 保存の形と判定 (memo-core)  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: `crates/memo-core/src/placement.rs` (新規)、`lib.rs`、`storage.rs`
- 作業:
  - `placement.rs` に `Display { x, y, width, height }`、`WindowPosition { x, y, displays }`、判定の関数 `restore(saved, now, width, min_scale)` を作る。破棄した理由 (構成が違う、画面の外、一覧が空) が分かるよう `Result` を返す。`WindowPosition` を作る関数で `displays` を並べ替える。座標の足し算はあふれないよう `i64` で行う
  - `Session` に `window_position: Option<WindowPosition>` を足し、上の形で読み書きする。読むときは寛容にし、`displays` が空か、数値でない、負の大きさ、`i32` に入らない値があれば `None`。書くときは `None` なら項目を出さない。`window` の読み書きは変えない
  - テスト (`placement`): 同じ構成で戻る、順序だけ違っても戻る、数が違う、解像度が違う、並べ方が違う、一覧が空、画面の外、上端だけ画面の外、端に少しはみ出すだけなら戻る、2 台目 (負の座標) で戻る、極端な値であふれない
  - テスト (`storage`): 読み書きの往復、項目が無い、型が違う、`None` のとき項目を出さない、`window` の形が変わらない
- 完了条件: `cargo test -p memo-core placement` と `cargo test -p memo-core storage::` が PASS。clippy が通る

### S3. 窓からの取得と復元 (rmemo)  [x] 完了
- 担当: general-purpose
- 依存: S2
- 対象: `crates/rmemo/src/placement.rs` (新規)、`main.rs`、`session.rs`、`app.rs` (サービスの差し替え)、`tests*.rs`
- 作業:
  - `placement.rs` に winit の `CustomApplicationHandler` を作る。`resumed` の最初の 1 回だけ、`available_monitors` を `Display` に変え、`restore` が位置を返せば `set_position` (物理 px) を呼び、`EventResult::Propagate` を返す。Wayland (`is_wayland()`) では何もしない
  - `main.rs` で、`MainWindow::new` の前に `BackendSelector` でハンドラを登録する。窓と保存した位置は後から渡す (`Rc<RefCell<..>>`)。`select` が失敗したら `errlog::write` に書いて続ける。`winit_hook`、`fit_frame_to_menu`、二重起動の受け口は今のまま動くようにする
  - 終了時の状態を取る関数をサービスに足し、テストで差し替える。返すのは「ふつう (位置があれば付ける)」か「最大化、最小化、全画面」。位置は winit の `outer_position()` が成功したときだけ付ける。全画面は、winit の `fullscreen()` に加えて、窓の中身がどれかのディスプレイと同じ大きさかでも判断する
  - `build_session`: ふつうなら大きさと位置を入れる。最大化、最小化、全画面なら、大きさも位置も前の値を残す
  - 戻したか、捨てた理由 (構成が違う、画面の外、保存なし、Wayland) を、`RMEMO_DEBUG=1` のときに `error.log` に書く
  - テスト: 終了で位置と構成が保存される、位置が取れないとき (Wayland と同じ) は前の値が残る、最大化、最小化、全画面では大きさも位置も前の値が残る
- 完了条件: `cargo test --workspace` と clippy が通る。一時フォルダの `RMEMO_DIR` と `RMEMO_SINGLE_INSTANCE=0` で起動し、動かして閉じ、もう一度起動すると同じ位置に出る

### S4. ドキュメント  [x] 完了
- 担当: メイン
- 依存: S3
- 対象: `README.md`、`CLAUDE.md`、`PRIVACY.md`
- 作業:
  - `README.md`: 「データの場所とセッション」の `session.json` の記述に、位置とディスプレイの構成を足す。構成が変わったら戻さないこと、Wayland では戻せないこと、最大化のまま終了したときの動きを書く。「元の memo との違い」に足す
  - `CLAUDE.md`: 2 つの `placement.rs` を表に足し、`storage` と `session.rs` の説明、「動きの OS 差は作らない」の例外、`unstable-winit-030` に頼る箇所を書く
  - `PRIVACY.md`: `session.json` の行に、ウィンドウの位置とディスプレイの大きさと並びを足す (日本語と英語、更新日)
- 完了条件: 記載が実装と一致する。`cargo test -p memo-core readme_key_tables_match_keymap` が通る

### S5. テスト全件とレビュー、Windows の実機  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S4
- 作業:
  - fmt、clippy、`cargo test --workspace`、`cargo build --release` を通す
  - `/code-review` を `high main...feature/issue16-window-position` で実行し、指摘を直すか、採らない理由を書く
  - リリース ビルドで次を確かめる。`RMEMO_DIR` は一時フォルダ、`RMEMO_SINGLE_INSTANCE=0`。スクリプトはリポジトリの外に置き、止めるのは自分が起動したプロセスだけにする

    | 確認 | 期待 |
    |---|---|
    | 動かして終了し、起動し直す | 同じ位置と大きさ。最初に見えた時点で、すでにその位置 |
    | 動かさずに 5 回、起動と終了を繰り返す | 位置も大きさもずれていかない (メニューバーの分の高さを含む) |
    | 保存した構成の数、解像度、並べ方をそれぞれ書き換える | 戻さず、画面の中に出る |
    | 保存した位置を画面の外に書き換える | 戻さず、画面の中に出る |
    | 最大化、最小化のまま終了する | 前の位置と大きさが残る |
    | `SLINT_BACKEND=winit-software` と、使えない名前 | どちらも起動する |
    | 二重起動の防止を有効にして、2 つ目を起動する | 1 つ目の窓が前面に出て、位置は変わらない |

- 完了条件: 全件 PASS、未対応の指摘が無い。表のすべてが期待どおり

### S6. PR の作成と CI、Ubuntu の実機  [x] 完了
- 担当: メイン
- 依存: S5
- 作業:
  - push して PR を作成し、両方の OS の CI を確かめる
  - 利用者に、Ubuntu の Wayland で、動かして終了して起動し直す確認をお願いする。大きさが戻り、エラーが出ず、`window_position` が保存されなければよい。手順 (一時フォルダの `RMEMO_DIR` を使うコマンド) を書いて渡す
  - 同じときに、`env -u WAYLAND_DISPLAY` を付けて XWayland でも試してもらう。位置が戻るか、2 回続けて起動し直してもずれないかを見る。XWayland が無くて起動しなければ省く。戻らないかずれるときは、結果を示して、X11 で位置を戻すかを利用者に決めてもらう
  - X11 のセッションでは確かめていないことを、PR の本文に書く
  - 結果と完了の記録を、マージの前に同じブランチに push する
- ⏸ 利用者確認: コミットの一覧と PR の本文案を示し、push (CI を通すための修正と完了の記録を含む) と PR 作成の承認を得る
- ⏸ 利用者確認: Ubuntu の実機の確認 (Wayland と、できれば XWayland)
- 完了条件: CI が通り、Ubuntu の結果と PR の URL を記録した

### S7. 後始末  [x] 完了
- 担当: メイン
- 依存: S6 のマージ
- 作業: `main` の CI を確かめる。作業中に見つけた別件と、最大化の状態の復元を起票するかを確認する。作業ブランチを消してよいか確かめる
- ⏸ 利用者確認: 起票する項目
- 完了条件: 結果を利用者に伝えた

## リスクと未決事項

未決事項: なし。「方式」の決めたこと 1〜4 と保存の形は、rviewer #19 と同じにすると決めた。

リスク:

- **拡大率の違う複数のディスプレイ (Windows)**: 窓は主ディスプレイで作られてから移るので、大きさがずれる可能性がある。開発機では試せない。メニューバーの分の高さの調整 (`fit_frame_to_menu`) との順序も関わる。
- **X11**: 位置に従うかはウィンドウ マネージャーによる。枠の大きさの分だけ、起動のたびにずれる可能性がある。S6 の XWayland で、2 回続けて起動し直して確かめる。X11 のセッションと、GNOME 以外のウィンドウ マネージャーでは確かめられない。
- **タスク バー**: 範囲が取れないので、タスク バーに隠れる位置でも戻すことがある。窓を動かした時点で同じ場所にあったものなので、許す。
- **`unstable-winit-030`**: Slint の不安定な API をもう 1 つ使う。Slint を上げるときに確かめるものが増える。
- **`BackendSelector` と既存の winit の処理**: `winit_hook` (CapsLock を Ctrl にする処理と IME) と、Windows の前面に出す処理が、登録の後も今と同じに動くことを S5 の実機で確かめる。

## 進捗ログ

- 2026-12-22 S1: 最新の `main` (`b9fa4e6`) から `feature/issue16-window-position` を作った。
- 2026-12-22 S2: 完了。`placement` 14 件、`storage::` 30 件、全件 (memo-core 625、rmemo 327) が PASS。`restore(saved, now, width, min_scale)` は幅を論理 px で受け、物理 px への換算も memo-core で行う。破棄の理由は `Discard` の `NoDisplays` (一覧が空。rviewer は `DisplaysChanged` に含めていた)、`DisplaysChanged`、`OffScreen`。一覧が空の位置は読めないので、S3 では一覧が空なら位置を保存しない。`build_session` は仮に `window_position: None` (S3 で直す)。
- 2026-12-22 S3: 完了。fmt、clippy、全件 (memo-core 625、rmemo 332。結合テスト 4 件と単体テスト 1 件を追加) が PASS。debug ビルドで、(300, 150) に動かして閉じた窓が、次の起動で同じ位置と大きさ (800x600) に出た (`RMEMO_DEBUG=1` の記録は 1 回目「保存なし」、2 回目「復元した (300, 150)」)。終了時の状態は `Services.end_state` (テストで差し替え) で取り、`build_session` のたびに、ふつうの窓なら `last_size` と `last_position` を更新し、最大化、最小化、全画面なら前の値を書く。rmemo は終了の前にも session.json を書くので、最後にふつうだったときの値が残る。ハンドラに渡す幅は `startup` の後の `last_size.0` (窓ができる前の `window_size()`。この環境では session の値と一致)。Linux 向けのコード (`is_wayland`) は CI で確かめる。`Cargo.toml` は変えていない (`unstable-winit-030` は有効だった)。
- 2026-12-22 S4: 完了。README (「データの場所とセッション」と「元の memo との違い」。元の memo は大きさだけを保存していた: cbtks/memo の `memo/tkui/window.py:114`)、CLAUDE.md (OS 差の例外、`unstable-winit-030`、2 つの `placement` の表)、PRIVACY.md (位置とディスプレイの構成。日本語と英語、更新日 2026-12-22) を直した。
- 2026-12-22 S5: 完了。`/code-review` high の指摘 2 件: (1) 全画面の判定 `fills_display` が大きさだけを見ており、別のディスプレイの解像度とたまたま同じ大きさのふつうの窓を全画面とみなす → 中身の左上がそのディスプレイの左上と同じかも見るよう直した (取れなければ大きさだけ)。(2) 最後に session.json を保存した後で動かしてから最大化して終了すると、動かす前の位置に戻る → 計画の決定 4 (前に保存した値を残す。rviewer と同じ) のとおりなので実装は変えず、README の不正確な記述 (「その前のふつうの窓のときの値」) を実装に合わせて直した。動かしたときにすぐ記録する改善は S7 で起票を確かめる。修正の後に fmt、clippy、全件 (memo-core 625、rmemo 332) が PASS。リリース ビルドの実機 (RMEMO_DIR は一時フォルダ): 動かして終了すると、次は最初に見えた時点で同じ位置 (300, 150)。動かさずに 5 回繰り返しても 300,150 816x659 のまま。構成の数、解像度、並べ方、画面の外への書き換えは、どれも捨てて画面の中に出た (記録の理由も一致)。最大化と最小化のまま終了すると、前の値 (800x600、300,150) が残り、次も同じ位置。`SLINT_BACKEND=winit-software` は位置が戻り、使えない名前は位置を戻さずに起動した (記録あり。窓の高さは 1.5 秒後に main の版と同じ 659 px。出た直後はメニューバーの分を足す前の 639 px)。二重起動の防止を有効にして 2 つ目を起動すると、2 つ目は終了コード 0 で終わり、1 つ目の位置は変わらなかった。
- 2026-12-22 S6: 完了。PR: https://github.com/cbtks/rmemo/pull/17 。CI は push と pull_request の両方で 3 つのジョブがすべて成功 (Linux 向けの `is_wayland` もコンパイルと clippy が通った)。利用者の Ubuntu の実機 (debug ビルド、一時フォルダの `RMEMO_DIR`): Wayland では 2 回とも「復元しない (Wayland)」で、大きさが戻り、エラーは無し。XWayland (`env -u WAYLAND_DISPLAY`) では 1 回目「保存なし」、2 回目と 3 回目「復元した (999, 583)」で、続けて起動し直してもずれない。X11 のセッション、GNOME 以外のウィンドウ マネージャー、複数のディスプレイは確かめていない。
- 2026-12-22 S7: 完了。PR #17 をマージ (`6dd614b`)、#16 は閉じた。利用者の判断: 窓を動かしたときに位置と大きさをすぐ覚える改善 (S5 の `/code-review` の指摘 2) は #18 に起票した。最大化の状態の復元は起票せず、非スコープの記録にとどめる。作業ブランチ `feature/issue16-window-position` は手元と GitHub から消した。

## 改訂履歴

- 2026-12-22 初版。利用者が承認 (rviewer #19 の PLANS.md と同じ構成と決定。対象は Windows と X11)
