# issue #12: Windows 向けの配布物 (exe のアイコン、MSIX) を作り、Microsoft Store で公開できるようにする

- 状態: 完了 (2026-12-22)
- issue: https://github.com/cbtks/rmemo/issues/12
- ブランチ: `feature/issue12-windows-dist`
- 作成: 2026-12-16

## 背景と目的

Windows の利用者は、今は自分でビルドするしかない (`README.md` の「Windows」)。`rmemo.exe` にはアイコンも版の情報も無い。この issue では exe とウィンドウに自作のアイコンを付け、MSIX を作り、Microsoft Store に申請できる状態にする。

同じ作者の rviewer (Rust と Slint。rmemo のコードを写して作った) は、同じ作業を終えて Store で公開済みである (rviewer の issue #6、PR #7、`docs/issue/6/PLANS.md`)。**この計画は rviewer の方式と成果物を土台にし、rmemo に固有の点だけを足す** (利用者の指示、2026-12-16)。

完了の条件 (issue のとおり):

1. exe、ウィンドウ、タスクバーに rmemo のアイコンが出る。
2. 手元と CI で MSIX を作れる。Windows 11 の実機で、導入、起動、アンインストールができる。
3. issue の「確かめること」の結果を記録し、問題があれば対応か制限事項への記載を済ませている。
4. Windows App Certification Kit (WACK) の検査に通り、Store に申請できるパッケージと掲載の素材がそろっている。

## 現状の調査結果

### rmemo

- `crates/rmemo/build.rs` は Slint のコンパイルだけ。`MainWindow` (`ui/main.slint:13`)、`HelpWindow` と `AboutWindow` (`ui/subwindows.slint:5`, `:84`) に `icon` は無い。`data/io.github.cbtks.Rmemo.desktop` は汎用の `accessories-text-editor` を使う。
- 版は `0.1.0` (`Cargo.toml`)。`.cargo/config.toml` は無い。
- 場所の決定は `memo-core::osdep` にまとまっている。`data_dir` は `%APPDATA%\rmemo` (`osdep.rs:81`)、`local_data_dir` は `%LOCALAPPDATA%\rmemo` (`osdep.rs:99`)。使う側 (`storage`、`instance`、`preview::mermaid_src`、`errlog`、`remote`) はどれも `Env::from_process()` を通るので、`Env` にパッケージの情報を足せば全体に届く。
- プレビューの HTML は、Windows では `std::env::temp_dir()` (`%LOCALAPPDATA%\Temp`) に書く (`preview_ui.rs:27-43`)。`osdep` を通らない。
- 二重起動の防止のパイプ名は、データの場所のハッシュを含む (`instance.rs:120`)。データの場所が別なら、別の rmemo として同時に動く。
- 保存は「同じフォルダーに一時ファイルを作り、rename で置き換える」(`textio.rs:335` の `atomic_write_bytes`)。
- コマンドラインの引数はすべてファイルとして開く (`main.rs`)。関連付けからの起動で、コードの変更は要らない。
- About に `AboutSlint` を出している (`ui/subwindows.slint`)。Slint の Royalty-free 2.0 の表示の条件 (2 (a)) を満たす。条件にストアでの配布を禁じる記述は無い。
- CI は windows-latest で test と release build が通っている。成果物は残さない。

### rviewer から分かっていること (実機と Store で確認済み)

| issue の「確かめること」など | rviewer の結果 |
|---|---|
| uxtheme の序数 133 / 135 / 136 | 同じものを使って Store の認定を通った |
| `~/.ssh` と ssh-agent、SSH の接続 | パッケージ版で問題なし |
| `runFullTrust` | 理由を書いて認定を通った |
| AppData の振り替え先 | `%LOCALAPPDATA%\Packages\<ファミリ名>\LocalCache\{Roaming,Local}\...`。この実在のパスを直接使うと、外部のアプリからも読める |
| アンインストール | パッケージの設定とデータは消える。元の `%APPDATA%` は変わらない |
| 版の最初の数字 | 0 では出せないので 1.0.0 に上げた |
| VC++ のランタイム | 既定の exe は `VCRUNTIME140.dll` を要る。`crt-static` で解決 |
| WACK | 実行していない |
| CI での MSIX の作成 | していない (rviewer の #9) |

流用するもの: `packaging/msix/` の `package.ps1`、`Package.appxmanifest`、`about.toml`、`about.hbs`、`STORE.md`、`PRIVACY.md`、`.cargo/config.toml`、`build.rs` のリソースの埋め込み、`src/icon_file.rs`、`osdep.rs` のファミリ名の処理、`Makefile` のアイコンの導入。

### Microsoft の文書で確かめたこと

- AppData に**新しく作った**ファイルはパッケージ専用の場所に振り替えられ、ほかのアプリから見えず、アンインストールで消える。**既にあるファイルの変更**は元のファイルに対して行われる。rename と `Temp` の扱いは書かれていない ([Flexible virtualization](https://learn.microsoft.com/en-us/windows/msix/desktop/flexible-virtualization)、[Behind the scenes](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes))。
- 振り替えを止めるには、制限付きの capability `unvirtualizedResources` が要る。[要素の説明](https://learn.microsoft.com/en-us/uwp/schemas/appxpackage/uapmanifestschema/element-desktop6-filesystemwritevirtualization)には、Microsoft とパートナーが出す一部の PC ゲーム向けとある。認められなければ認定に落ちる。
- 版は 4 つの数字で、最初は 0 にできず、最後は 0 にする。署名は Store が付け直す ([Package requirements](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/app-package-requirements))。
- GitHub Actions には [`microsoft/setup-WinAppCli`](https://github.com/microsoft/setup-WinAppCli) があり、`version` で CLI の版を固定できる。

### rmemo に固有の問題 (rviewer には無い)

1. **任意のファイルの保存**: rviewer は見るだけだが、rmemo は書く。パッケージ版で `%APPDATA%` の下のファイル (ほかのアプリの設定など) を保存すると、一時ファイルが「新しいファイル」になるので、置き換えた結果が元の場所に届かないおそれがある。保存できたように見えて、ほかのアプリには見えず、アンインストールで消える。文書に答えが無いので S2 で測る。
2. **無名メモ**: データの場所に利用者の文章が入っている。アンインストールで消える影響が、設定だけの rviewer より大きい。
3. **プレビュー**: HTML が `Temp` にあり、振り替えられるとブラウザから開けない。
4. **関連付け**: 「プログラムから開く」への登録は rviewer には無い。

### Partner Center の製品 ID (2026-12-16 に利用者から受け取った。パッケージに入る公開の値)

- `Package/Identity/Name`: `cbtks.xmemo`
- `Package/Identity/Publisher`: `CN=CE95FEA2-A640-47C9-94B3-E9834CF9B6B8` (rviewer と同じ)
- `Package/Properties/PublisherDisplayName`: `cbtks`

`rmemo` は予約できず、予約した名前は `xmemo`。

### 開発機 (Windows 11)

winapp CLI 0.8.0、cargo-about 0.9.3、Windows SDK 10.0.26100、WACK (`appcert.exe`)、開発者モードがそろっている。`make` と mingw の `windres` は無い。**実際のデータ `%APPDATA%\rmemo` がある**ので、触れないようにする。

## プロジェクトの流儀

出典は `CLAUDE.md`、`Makefile`、CI、#10 の PR。

- ビルド: `cargo build --workspace`。全件テスト: `cargo test --workspace`。部分実行: `cargo test -p memo-core <名前の一部>`、`cargo test -p rmemo <名前の一部>`。
- 静的確認 (コミットの前): `cargo fmt --all --check` と `cargo clippy --workspace --all-targets -- -D warnings`。この開発機には `make` が無いので、cargo を直接使う。
- 実際のデータ (`%APPDATA%\rmemo`、`~/.rmemo`、`~/.memo`、`~/.ssh`) に触れない。自分でビルドした exe を手で動かすときは、`RMEMO_DIR` を一時ディレクトリにし、`RMEMO_SINGLE_INSTANCE=0` を付ける。
- sudo や管理者権限を使わない。要る操作は利用者に頼む。
- OS ごとの値は `memo-core::osdep` に集め、`Os` と `Env` を引数に取って、Linux 上でもテストする。
- コミットメッセージは日本語。1 行目は要約で末尾に `(#12)`、2 行目は空行、3 行目以降に必要なら詳細。
- PR 本文: `## 概要` / `## 変更内容` / `## テスト` / `## 手動確認` / `Closes #<番号>`。
- 元の memo との違いは、この PLANS.md の進捗ログと `README.md` に残す。

## 方式

### A. パッケージの道具

rviewer と同じく winapp CLI と `package.ps1` で、署名なしの MSIX を作る。手元の試験は、自己署名ではなく `package.ps1 -Run` (開発者モードでの登録) で行う。証明書と管理者権限が要らない。

状態: 利用者の指示 (rviewer を参照) による。

### B. データの場所

| 案 | 利点 | 欠点 |
|---|---|---|
| B1. 振り替え先の実在の場所 (`...\LocalCache\...`) を使う。rviewer と同じ **(推奨)** | 制限付きの capability が要らない。rviewer で実績がある。自分でビルドした版のデータと混ざらない | アンインストールで無名メモも消える。既存のデータは自動では引き継がない |
| B2. データだけ `%USERPROFILE%\.rmemo` に置く | AppData の外なので振り替えが無く、アンインストールしても残る | ホームに隠しでないフォルダーが増え、消したいときは手で消す。Windows の慣習から外れる |
| B3. `unvirtualizedResources` で振り替えを止める | データの場所が今と同じ。rmemo に固有の問題 1〜3 がすべて解ける | 文書では特定のゲーム向けで、認定に落ちるおそれが大きい |

B1 では、README と Store の説明に「アンインストールで無名メモも消える」と書く。引き継ぎは、README に自分でビルドした版 (`%APPDATA%\xmemo`) から手で写す手順を書く (rviewer と同じ)。

決定: B1 (2026-12-16、利用者)。アンインストールで無名メモが消えることは、README と Store の説明に書く。

### C. AppData の下のファイルの保存

S2 の測定で決める。候補は次のとおり。

- C0. 置き換えた結果が元の場所に届くなら、何もしない。
- C1. 届かないなら、パッケージ版で、AppData の下の**既にあるファイル**を保存するときだけ、rename ではなく元のファイルに直接書く。途中で失敗すると壊れうるので、先に元の中身を自分のデータの場所に控える。
- C2. 新しいファイルを AppData の下に作る保存は、直接書いても振り替えられる。ステータスバーで知らせ、README の制限事項に書く。

決定: S2 で届くと分かれば C0、届かなければ C1 と C2 の両方 (2026-12-16、利用者)。S2 の結果がこのどちらにも当てはまらなければ、利用者に相談する。

**改めた決定: C3 (2026-12-17、利用者)。** S2 の結果は C0 と C1 + C2 のどちらにもそのまま当てはまらなかった。保存の方法は変えず (C0)、保存した後に `canonicalize` で実際の場所を調べ、自分のパッケージの `LocalCache` に入っていたら、その旨と、別の場所に保存するよう勧める文をステータスバーに出す。README の制限事項にも書く。元のファイルに直接書く方法 (C1) は採らない。

S2 で測った結果 (Windows 11 10.0.26300、開発者モードでの登録):

| 保存する場所 | 結果 |
|---|---|
| AppData の下の、既にあるフォルダーの中 (既存のファイルの置き換え、新しいファイル、新しいサブフォルダー) | 元の場所に届く |
| `%LOCALAPPDATA%\Temp` に直接 | 元の場所に届く |
| `%USERPROFILE%` の下 (AppData の外) | 元の場所に届く |
| 例外 1: `%APPDATA%` と `%LOCALAPPDATA%` の直下のファイルの置き換えと、直下の新しいファイルやフォルダー | `LocalCache` に入る。ほかのアプリから見えず、登録を外すと消える |
| 例外 2: 同じ名前のフォルダーが `LocalCache` と元の両方にあるとき | 同上 |

### D. そのほかの決定 (2026-12-16、利用者)

| 項目 | 決定 | 理由 |
|---|---|---|
| Store とスタートメニューの表示名 | `xmemo` | `rmemo` を予約できなかった。マニフェストの `DisplayName` は予約した名前にする |
| アプリの中の名前 | 両方の OS で `xmemo` (方式 E) | 利用者の決定 |
| 版 | `1.0.0` に上げる | Store では最初の数字を 0 にできない |
| アーキテクチャ | x64 だけ | ARM64 は実機が無い |
| 最も古い Windows | Windows 11 (`10.0.22000.0`) | 確かめているのは Windows 11 だけ。rviewer は `10.0.17763.0` だが、未確認の版への約束になる |
| Store の外での配布 | しない | 署名の費用と手順が要る |
| Ubuntu のアイコン | 同じ絵にする | rviewer と同じ作りで済む |
| 関連付ける拡張子 | `.txt` `.md` `.markdown` `.log` | 候補に出るだけで、既定のアプリは変えない |
| PR の issue の扱い | `Refs #12` とし、Store で公開した後に閉じる | README に Store の URL を書く作業が残る。rviewer と同じ |

### E. 名前の変更 (2026-12-17、利用者の決定)

両方の OS で、利用者に見える名前を `xmemo` にする。**既存のデータの移行はしない** (古い場所は読まず、消しもしない)。

| 対象 | 変更後 |
|---|---|
| 実行ファイル | `xmemo` / `xmemo.exe` (`crates/rmemo/Cargo.toml` の `[[bin]]` の名前) |
| ウィンドウの見出し、About、ヘルプメニューの項目 | `xmemo`、`xmemo — <名前>`、`xmemo について` |
| Ubuntu のデータ | `~/.xmemo` |
| 自分でビルドした Windows 版のデータ | `%APPDATA%\xmemo` (Ubuntu に合わせた解釈。違えば直す) |
| `mermaid.min.js` の場所 | `${XDG_DATA_HOME:-~/.local/share}/xmemo`、`%LOCALAPPDATA%\xmemo` (同上) |
| `.desktop` の `Name` と `Exec` | `xmemo` (`Name[ja]` の「メモ」は残す) |

変えないもの:

- リポジトリ名と、環境変数 `RMEMO_*` (利用者の指定)。
- crate の名前 `rmemo` と `memo-core`。`cargo run -p rmemo` などの手順はそのまま使える。
- アプリ ID `io.github.cbtks.Rmemo` (`.desktop` のファイル名、`StartupWMClass`)。画面に出ず、変えると、古いランチャーが残って 2 つ並ぶ。
- 内部だけの名前 (パイプとソケット、スレッド、一時ディレクトリの接頭辞、ログの `[rmemo]`)。データの場所が変わるので、古い rmemo とは宛先も別になる。

## スコープ

### 対象

- 名前の変更 (方式 E)

- アイコン (SVG、PNG、ICO) と、exe、ウィンドウ、Ubuntu への組み込み
- パッケージ版のデータ、プレビュー、保存の対応
- `packaging/msix/`、CI での MSIX の作成
- 実機での確認、WACK、Store の掲載の素材、ドキュメント

### 非スコープ

- Store への自動の提出: Azure AD の登録が要る。rviewer の #9 と合わせて考える。
- ARM64、Store の外での配布: 方式 D のとおり。
- コマンドラインの別名 (Store 版を `rmemo` と打って起動する): rviewer でも見送った。要望が出たら足す。
- 既存のデータの移行: 利用者が不要とした。
- リポジトリ名、環境変数、crate の名前の変更: 方式 E のとおり。
- 非公開の API を外すこと: #5 で扱う。

## ステップ

### S1. 準備  [x] 完了
- 担当: メイン
- 依存: なし
- 作業: `main` を最新にし、`feature/issue12-windows-dist` を作る。この PLANS.md をコミットする (`issue #12 の計画を追加 (#12)`)。
- 完了条件: `git status` がクリーンで、作業ブランチ上にいる。

### S2. AppData の振り替えの測定  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: リポジトリの外の一時ディレクトリ (コミットしない)
- 作業:
  - 小さな Rust の exe を作り、試験用の ID (`cbtks.rmemo.probe`) で `winapp run` に渡して登録する。`$env:WINAPP_CLI_TELEMETRY_OPTOUT=1` を設定する。rmemo の ID とデータは使わない。
  - 先にパッケージの外から `%APPDATA%\rmemo-probe\` に既存のファイルを作り、パッケージの中から次を行う。結果はパッケージの外から読む。
    1. 既存のファイルへの直接の上書き
    2. 同じフォルダーの一時ファイルから、既存のファイルへの rename
    3. 新しいファイルの作成
    4. 一時ファイルを `%USERPROFILE%` の直下の試験用フォルダーに作り、AppData の既存のファイルと新しい名前へ rename
    5. `std::env::temp_dir()` での作成
    6. `%USERPROFILE%` の試験用フォルダーでの作成 (振り替えられないことの確認)
  - それぞれ、元の場所に届いたか、`LocalCache` に入ったか、登録を外した後に残るかを記録する。
  - 終わったら登録を外し、作った試験用のフォルダーだけを消す。
- 完了条件: 6 項目の結果が進捗ログにあり、`Get-AppxPackage cbtks.rmemo.probe` が何も返さない。

### S3. 測定の結果の反映と Partner Center  [x] 完了
- 担当: メイン
- 依存: S2
- 作業:
  - 方式 B、C、D は決定済み。S2 の結果を示し、方式 C の決定に従って C0 か、C1 と C2 かを書く。
  - 名前の予約と製品 ID の受け取りは済んだ (「現状の調査結果」)。
  - 結果をこの計画に書いてコミットする。方式 C が候補に無い方法になったら、S6 を書き直してから進む。
- ⏸ 利用者確認: S2 の結果が方式 C の決定に当てはまらないときは、その扱い
- 完了条件: 方式 C のどれを採るかが書かれている。

### S3b. 名前の変更  [x] 完了
- 担当: general-purpose
- 依存: S1
- 対象: `crates/rmemo/Cargo.toml`、`crates/memo-core/src/osdep.rs`、`src/storage.rs` と `src/preview.rs` のテスト、`crates/rmemo/ui/main.slint`、`ui/subwindows.slint`、`src/view.rs`、`src/menu.rs`、`src/tests*.rs`、`data/io.github.cbtks.Rmemo.desktop`、`Makefile`、`.github/workflows/ci.yml`、`CLAUDE.md`、`README.md`
- 作業:
  - 方式 E の表のとおりに変える。「変えないもの」には触れない。
  - `osdep` の `data_dir` と `local_data_dir` を `.xmemo` / `xmemo` にする。`RMEMO_DIR` が最優先なのは変えない。場所を書いたコメントも直す。
  - `Makefile` の `install` は `bin/xmemo` を置く。`uninstall` は `bin/xmemo` と、古い `bin/rmemo` を消す。CI の確認も `bin/xmemo` に直す。
  - 既存のテストの期待値を新しい名前にする。
  - `CLAUDE.md` の「実際のデータに触れない」に、新しい場所 (`~/.xmemo`、`%APPDATA%\xmemo`) を足す。古い場所も残す。
  - `README.md` の実行ファイル名、データの場所、画面の名前を直す。リポジトリの名前は rmemo、アプリの名前は xmemo であることと、古い場所のデータは読まないことを書く。
- 完了条件:
  - fmt、clippy、`cargo test --workspace` が通り、`cargo build --release` で `target\release\xmemo.exe` ができる。
  - `rg -n '\.rmemo|bin/rmemo|rmemo\.exe'` に残るのが、古い場所と古いファイルの説明だけである。
  - コミットする (`アプリの名前を xmemo に変える (#12)`)。

### S4. アイコンの絵と ICO  [x] 完了
- 担当: general-purpose (絵の確認はメイン)
- 依存: S3、S3b
- 対象: `crates/rmemo/assets/icons/` (新規: `xmemo.svg`、`xmemo-{16,32,48,64,128,256}.png`、`xmemo.ico`)、`crates/rmemo/src/icon_file.rs` (新規、`#[cfg(test)]`)、`src/main.rs`、`crates/rmemo/Cargo.toml`
- 作業:
  - 256×256 の SVG を 2〜3 案自作する。rviewer の `rviewer.svg` (角丸の四角に単純な図形) と並べて、そろって見えて区別が付く絵にする。16px で潰れないように、細い線と文字を使わない。
  - 画像を作る処理は `icon_file.rs` のテストに置く。`RMEMO_UPDATE_ICONS=1` を付けて `cargo test -p rmemo ico_matches` を実行したときだけ、SVG から `resvg` (dev-dependency。`Cargo.lock` にある 0.49 系) で PNG を作り、その PNG から ICO を作る。ICO の部分は rviewer の `icon_file.rs` を写す。
  - テスト: `ico_matches_pngs` (PNG から作った ICO と `xmemo.ico` が一致)、`ico_header` (6 項目、大きさが昇順、範囲が重ならない)。PNG と SVG のバイト単位の比較はしない (描画の端数が環境で変わりうる)。
- ⏸ 利用者確認: 絵柄 (16、32、256px の PNG を、明るい背景と暗い背景で見せる)
- 完了条件: 環境変数なしで `cargo test -p rmemo ico_` が PASS。コミットする (`xmemo のアイコンを追加 (#12)`)。

### S5. アイコンの組み込みと版  [x] 完了
- 担当: general-purpose
- 依存: S4
- 対象: `crates/rmemo/build.rs`、`crates/rmemo/Cargo.toml`、`.cargo/config.toml` (新規)、`Cargo.toml`、`Cargo.lock`、`ui/main.slint`、`ui/subwindows.slint`、`src/tests.rs`、`data/io.github.cbtks.Rmemo.desktop`、`Makefile`、`.github/workflows/ci.yml`
- 作業:
  - rviewer の `build.rs` の `embed_windows_resource` と `resource_script` を写し、名前を xmemo にする (`embed-resource = "3.0"`。FileDescription、ProductName、FileVersion など)。`.rc` は ASCII だけにし、ICO を `OUT_DIR` に写して名前で参照する。
  - `.cargo/config.toml` に `crt-static` を書く (rviewer と同じ)。
  - ワークスペースの版を `1.0.0` に上げる。
  - `MainWindow` に `out property <image> app-icon` を足して `icon` に結ぶ。`HelpWindow` と `AboutWindow` にも `icon` を付ける。画像は `xmemo-256.png`。
  - テスト: `app-icon` の大きさが 256×256。
  - `.desktop` を `Icon=io.github.cbtks.Rmemo` にする。`make install` / `uninstall` で、PNG と SVG を `share/icons/hicolor/` にその名前で置き、消す (rviewer の `Makefile` と同じ作り)。CI の導入と削除の確認に、256px の PNG と SVG の有無を足す。
- 完了条件:
  - fmt、clippy、`cargo test -p rmemo` が通る。
  - `(Get-Item target\release\xmemo.exe).VersionInfo` の版が `1.0.0`、製品名が `xmemo`。
  - `RMEMO_DIR` を隔離して起動し、エクスプローラー、見出し、タスクバーにアイコンが出る (メインが見る)。
  - コミットする (`exe とウィンドウにアイコンを付け、版を 1.0.0 にする (#12)`)。

### S6. パッケージ版への対応 (memo-core と rmemo)  [x] 完了
- 担当: general-purpose
- 依存: S3、S3b
- 対象: `crates/memo-core/src/osdep.rs`、`crates/memo-core/Cargo.toml` (windows-sys の feature `Win32_Storage_Packaging_Appx`)、`crates/rmemo/src/preview_ui.rs`、`crates/rmemo/src/fileops.rs` (保存の後の知らせ)
- 作業 (B1 の場合):
  - rviewer の `osdep.rs` から、`with_package_family`、`package_family`、`is_own_family`、`current_package_family`、`query_package_family` を写す。接頭辞は `cbtks.xmemo_`。**自分のパッケージのときだけ使う** (別のパッケージのアプリから起動されると、その ID を引き継ぐため)。
  - `data_dir` は `LocalCache\Roaming\xmemo`、`local_data_dir` は `LocalCache\Local\xmemo` を返す。優先順は `RMEMO_DIR`、パッケージ、今までの場所。Linux ではファミリ名を無視する。
  - プレビューの HTML を置く親を返す関数を `osdep` に足す。パッケージ版は `LocalCache\Local\xmemo\preview` (無ければ作る)、それ以外は今と同じ。`ensure_preview_dir` から使う。終了時に消す動きは変えない。
  - 方式 C3: 「頼んだ保存先」と「`canonicalize` した実際の場所」と `Env` を受け取り、振り替えられたか (頼んだ先は自分の `LocalCache` の下でないのに、実際の場所がその下にある) を返す純粋な関数を `osdep` に置く。`\\?\` の接頭辞と大文字小文字の違いを無視する。ローカルのファイルを利用者の操作で保存した直後に、パッケージ版のときだけ呼び、当たればステータスバーの成功の表示の代わりに知らせる。保存の方法は変えない。
  - テスト (Linux でも動く形): ファミリ名あり / なし × `RMEMO_DIR` あり / なし × Windows / Linux での 3 つの場所、別のパッケージのファミリ名を無視、二重起動の宛先がパッケージ版と自分でビルドした版で違うこと。振り替えの判定の表 (大文字小文字の違い、`\\?\`、普通の場所、自分の `LocalCache` への意図した保存、別のパッケージの `LocalCache`、パッケージ版でないとき)。
- 完了条件: `cargo test -p memo-core osdep`、`cargo test -p memo-core instance`、`cargo test -p memo-core textio`、`cargo test -p rmemo preview`、fmt、clippy が通る。コミットする (`パッケージ (MSIX) として動くときの場所に対応 (#12)`)。

### S7. マニフェスト、画像、作成のスクリプト  [x] 完了
- 担当: general-purpose
- 依存: S5、S6
- 対象: `packaging/msix/` (新規: `Package.appxmanifest`、`Assets/`、`package.ps1`、`about.toml`、`about.hbs`)
- 作業:
  - rviewer の 4 つのファイルを写し、製品 ID、版 `1.0.0.0`、説明、`MinVersion` を「製品 ID」と方式 D の値にする。`DisplayName` は `Properties` と `uap:VisualElements` の両方を `xmemo` にする。`Application` の `Id` は公開の後に変えられないので、`Name` と同じ `cbtks.xmemo` にする。`Executable` は `xmemo.exe`。言語は `ja-JP` だけ。
  - `Application` に `uap:Extension Category="windows.fileTypeAssociation"` を足し、S3 で決めた拡張子を書く。既定のアプリを変える指定は入れない。
  - 画像は `winapp manifest update-assets` に `xmemo.svg` を渡して作る。`--light-image` にも同じ SVG を渡す (省くと仮の画像が残る)。
  - `package.ps1` は BOM 付きの UTF-8 を保つ。`VCRUNTIME` を要る exe を包まない検査も残す。
  - `about.toml` の `accepted` に無いライセンスで失敗したら、条件を読み、配ってよいものだけを足して進捗ログに書く。GPL 系が出たら止めて利用者に相談する。`<copyright holders>` のままの項目は `about.hbs` に著作権者を書く。
- 完了条件:
  - `powershell -ExecutionPolicy Bypass -File packaging\msix\package.ps1` が終了コード 0 で、`target\dist\xmemo_1.0.0.0_x64.msix` ができる。
  - 中に `xmemo.exe`、`LICENSE`、`THIRD-PARTY-NOTICES.txt`、`COPYRIGHT-library.html` がある。
  - コミットする (`MSIX のマニフェストと作成のスクリプトを追加 (#12)`)。

### S8. CI で MSIX を作る  [x] 完了
- 担当: general-purpose
- 依存: S7
- 対象: `.github/workflows/ci.yml`
- 作業:
  - windows-latest のジョブ `msix` を足す。取得の手順は既存の SHA-256 用のものを使う (`actions/checkout` は使えない)。
  - `microsoft/setup-WinAppCli` で CLI を 0.8.0 に、`cargo install cargo-about --version 0.9.3 --locked --features cli` で cargo-about を固定する。アクションはコミットの SHA で固定する。
  - `package.ps1` を実行し、できた `.msix` を `actions/upload-artifact` で残す (14 日)。権限は `contents: read` のまま。秘密の値は使わない。
- 完了条件: YAML が正しく、手元の手順と同じスクリプトを呼ぶ。実際の成功は S13 の push の後に確かめる。コミットする (`CI で MSIX を作る (#12)`)。

### S9. パッケージ版の実機の確認  [x] 完了
- 担当: メイン (利用者と一緒に)
- 依存: S7
- 作業: 始める前に `%APPDATA%\rmemo` と `%APPDATA%\xmemo` (あれば) のファイルの一覧と更新時刻だけを控える (中身は読まない)。利用者がふだんの rmemo を使っていれば、終了してもらう。`package.ps1 -Run` で登録し、次を確かめて進捗ログに書く。
  1. スタートメニューのアイコンと起動、タスクバーのピン留め、見出しのアイコン
  2. 無名メモが再起動で戻る。データは `LocalCache` に入り、控えた 2 つの場所は変わらない
  3. エクスプローラーの「プログラムから開く」に出て、`.txt` と `.md` を開ける。複数のファイル、空白と日本語を含むパスも開ける。既定のアプリは変わらない
  4. 起動中にもう 1 つ開くと、同じ窓のタブで開き、前面に出る
  5. 自分でビルドした版 (`RMEMO_DIR` は一時ディレクトリ) と同時に動き、混ざらない
  6. プレビューがブラウザで開く。Mermaid の図が CDN とローカルの `mermaid.min.js` の両方で出る
  7. ドキュメントなど任意の場所の読み書き。AppData の下の試験用のファイルの保存 (方式 C の確認)
  8. remote-ssh で開いて保存する
  9. 外観の切り替え、メニューの配色、日本語入力、フォントの選択
  10. 登録を外すとスタートメニューから消え、パッケージのデータも消える。控えた 2 つの場所は控えと同じ
- ⏸ 利用者確認: 見た目と操作、8 で使う接続先 (了承が無ければ行わない)
- 完了条件: すべて OK。NG は該当のステップに戻る。

### S10. 全件のテスト  [x] 完了
- 担当: メイン
- 依存: S8、S9
- 作業: `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace`
- 完了条件: すべて通る。失敗があれば該当のステップに戻る。

### S11. レビュー  [x] 完了
- 担当: メイン (`/code-review`)
- 依存: S10
- 作業: `main` との差分をレビューし、指摘を直すか、採らない理由を進捗ログに書く。
- 完了条件: 未対応の指摘が無い。直したら S10 をやり直し、パッケージの動きに関わるものは S9 の該当の項目もやり直す。

### S12. ドキュメントと Store の素材  [x] 完了
- 担当: general-purpose
- 依存: S11
- 対象: `README.md`、`CLAUDE.md`、`PRIVACY.md` (新規)、`packaging/msix/STORE.md` (新規)
- 作業:
  - README: Store からの導入を先に、自分でビルドする手順を後に書く (URL は S15 で足す)。パッケージ版のデータの場所、**アンインストールで無名メモも消えること**と残し方、既存のデータを写す手順、AppData の下への保存の制限 (方式 C の結果)、Ubuntu で導入するもの、依存ライブラリのライセンス。
  - CLAUDE.md: MSIX とアイコンの作り方、製品 ID と `Id` を変えないこと、版を上げて申請する手順、登録を外すとパッケージ版のデータが消えること、`crt-static` と `RUSTFLAGS`、mingw の `windres` が要ること、モジュールの表。
  - PRIVACY.md (日本語と英語): 利用データを集めない。通信は、利用者が指定した SSH の接続先と、Mermaid を含む文書をプレビューしたときのブラウザから jsDelivr への取得だけ。無名メモとセッションは PC の中に保存する。パスワードの扱いは `remote/auth` の実装を読んで書く。
  - STORE.md: rviewer の構成で、説明 (日本語と英語)、検索語、カテゴリ、`runFullTrust` の理由、審査担当者向けの手順、スクリーンショットの撮り方、提出の手順。
  - スクリーンショット: `RMEMO_DIR` を一時ディレクトリにし、公開してよい内容だけで 1366×768 以上を 4 枚撮る。置き場所は `target/` の下 (コミットしない)。
- ⏸ 利用者確認: Store の説明文、プライバシーポリシー、スクリーンショット
- 完了条件: 記載が実装と一致し、`cargo test -p memo-core readme_key_tables_match_keymap` が通る。コミットする。

### S13. WACK と PR の発行  [x] 完了
- 担当: メイン
- 依存: S12
- 作業:
  - 最後のコミットから `.msix` を作り直し、WACK の検査を利用者に頼む (管理者権限が要る)。コマンドを示し、結果の XML をメインが読む。署名が無いために検査できなければ、`winapp cert generate` の自己署名で検査用の写しを作る。証明書と秘密鍵は `target/` の下に置き、コミットせず、終わったら消す。
  - 不合格の項目は、直すか、Store の認定に関わらない理由を記録する。
  - push して PR を作る。CI の 3 つのジョブを確かめ、`msix` の成果物を取得して中身を手元のものと比べる。
  - Ubuntu での確認 (`make install` の後のアイコン、windows-gnu の clippy) を利用者に頼む。できなければ PR に未確認と書く。
- ⏸ 利用者確認: WACK の実行。push と PR 作成の前に、コミットの一覧と PR 本文の案
- 完了条件: WACK に通り、PR の URL を記録し、CI が成功した。

### S14. Store への提出 (マージの後)  [x] 完了
- 担当: 利用者 (メインが手伝う)
- 依存: S13、PR のマージ
- 作業: `main` から `.msix` を作り直し、`STORE.md` の手順で提出してもらう。最初は「プライベート ユーザー」で出し、Store から入れて S9 の 1〜4、6、10 を確かめてから一般に公開する (先に一般に公開すると、戻せない)。
- ⏸ 利用者確認: 提出と公開は利用者が行う
- 完了条件: 認定の結果を記録した。落ちたら理由を記録し、対応を相談する。

### S15. 後始末  [x] 完了
- 担当: メイン
- 依存: S14
- 作業: README に Store の URL を足す (小さな PR)。非スコープの項目と、見つけた別件を issue にするかを尋ね、承認されたものを起票する。
- ⏸ 利用者確認: push、起票する項目、#12 を閉じること
- 完了条件: 起票した番号を記録し、状態を完了にした。

## リスクと未決事項

### リスク

- **パッケージ版での保存**: 例外 1 と 2 への保存は元の場所に届かない。知らせ (方式 C3) と README で対応する。測ったのは Windows の 1 つの版だけなので、動きを決め打ちせず、保存のたびに実際の場所を調べる。
- **実際のデータ**: 開発機に `%APPDATA%\rmemo` がある。B1 なのでパッケージ版は触れない見込みで、S9 の 2 と 10 で確かめる。
- **今までの利用者のデータ**: 名前の変更の後は、古い場所の無名メモが開かない。消えはしない。README に書く。開発機と Ubuntu でふだん使っている場合は、切り替える前に必要なメモを保存しておく。
- **Store 版を入れた後の `-Run`**: 同じ ID なので、登録を外すと Store 版のデータも消える。CLAUDE.md に書く。
- **`crt-static`**: 今までの exe とリンクの仕方が変わる。S9 と S10 で確かめる。
- **winapp CLI**: まだプレビュー版で、動きが変わりうる。手元と CI で 0.8.0 に固定する。
- **`embed-resource`**: windows-gnu 向けの確認に `windres` が要るようになる。開発機では確かめられない。
- **認定**: rviewer が通ったことは、rmemo が通る保証にはならない。

### 未決事項

- 無し (アイコンの絵柄は、S4 で A 案「タブの付いたメモ」に決まった。2026-12-17、利用者)

データの場所、AppData の下の保存、方式 D は推奨案に決まり (2026-12-16、利用者)、名前は方式 E に決まった (2026-12-17、利用者)。

## 進捗ログ

- 2026-12-17 S1: 最新の `main` (407a759) から `feature/issue12-windows-dist` を作った。S2 (リポジトリの外) と S3b は互いに独立なので並行して進める。
- 2026-12-17 S2: 試験用のパッケージで測った (結果は方式 C の表)。文書の説明と違い、既にあるフォルダーの中の新しいファイルは元の場所に届く。振り替えは、保存した後の `canonicalize` で検出できる。登録を外し、作ったファイルを消した。
- 2026-12-17 S3: 結果を利用者に示し、方式 C を「検出して知らせる」(C3) に決めた。プレビューの HTML は `Temp` でも届く見込みだが、Windows の版で違いうるので、S6 の計画どおりパッケージの実在の場所に置く。
- 2026-12-17 S3b: 両方の OS で名前と場所を xmemo に変えた。元の memo との違い (実行ファイル名、データの場所) は README に書いた。`cargo test --workspace` は 919 件 PASS (memo-core 598、rmemo 321、ignore 5)。fmt と clippy も通る。Makefile、`.desktop`、CI の変更は、Ubuntu の CI で確かめる。
- 2026-12-17 S4 (途中): 3 案を明暗の背景で見せ、利用者が A 案 (緑の地に、タブが 2 つ付いた紙) を選んだ。
- 2026-12-17 S4: `xmemo.svg` と、それから作った PNG 6 つと ICO を足した。`cargo test -p rmemo ico_` の 2 件が PASS。
- 2026-12-17 S5: exe のアイコンと版の情報 (1.0.0、xmemo) を確かめた。見出しのアイコンも出る。exe は `VCRUNTIME140.dll` を要らなくなった。rmemo の 324 件が PASS。Makefile と CI の変更は Ubuntu の CI で確かめる。
- 2026-12-17 別件を発見: 開発機 (Intel UHD Graphics、ドライバー 32.0.101.7088) で、ウィンドウの中が白いまま描画されない。OpenGL (femtovg) の既定の描画で毎回起き、`SLINT_BACKEND=winit-software` では出ない。今回の変更の前のビルド (2026-12-16 23:40 の `rmemo.exe`) でも 3 回とも起きるので、この issue の変更が原因ではない。大きさを変えても直らない。エクスプローラーから起動しても同じ。`error.log` には何も出ない。rviewer の #4 に似る。扱いは利用者に確認する。
- 2026-12-17 S6: パッケージ版のデータ、`mermaid.min.js`、プレビューの場所と、振り替えられた保存の知らせを実装した。知らせは、ステータスバーで後ろが切れても要点が残るように「別の場所に保存してください。」から始める。`RMEMO_DIR` が効くのはデータの場所だけで、今までと同じ。限界: 閉じる、終了の途中の保存では知らせを読めない。`%LOCALAPPDATA%` が短い名前やリンクのときは検出できない。全件のテストと clippy が通った。実際の動きは S9 で確かめる。
- 2026-12-17 白い画面の件: 利用者が同じ `xmemo.exe` を 08:24 に起動し、正常に表示された。その直後に、前と同じ手順でも 3 回とも正常だった (変更前の `rmemo.exe` を含む)。exe、ドライバー、起動の方法は変わっていないので、夜中 (1 時過ぎ) の PC の一時的な状態によると見る。利用者が離席中で画面が消えていた可能性があるが、確かめていない。公開を止める理由とはせず、計画を続ける。rviewer の #4 (黒い、操作できない、1 度だけ) とは症状が違い、同じ原因かは分からない。起票するかは S15 で確認する。
- 2026-12-17 S7: `package.ps1` で `target/dist/xmemo_1.0.0.0_x64.msix` (約 11 MB) ができた。Identity、関連付け、MinVersion、同梱のファイルを確かめた。1 回目は 0BSD の依存 (`recvmsg`、`doctest-file`) で失敗したので、条件を読んで `about.toml` に足した。ライセンス文を読み取れない crate (libm、dpi、chrono) は配布元の全文を入れ、文が無い crate は著作権者を `about.hbs` に書いた。登録しての起動は S9 で確かめる。
- 2026-12-17 S8: CI に `msix` のジョブを足した。アクションはすべてコミットの SHA で固定し、手元と同じ `package.ps1` を呼ぶ。YAML として読めることを確かめた。実際の成功は S13 の push の後に確かめる。
- 2026-12-17 S9 (途中): 利用者がパッケージ版の 1〜6 と remote-ssh を確かめ、すべて OK と回答。`%LOCALAPPDATA%` 直下への保存は `LocalCache\Local` に入り、知らせが出た。既存のフォルダーの中 (`Temp` の下の `b.log`) は元の場所に保存された。実データの控えとの差は無し。自分でビルドした版と同時に動かしても混ざらない。remote-ssh は、`error.log` に接続と読み込みの記録はあるが、保存の記録が無い。残り: remote-ssh の保存、ローカルの `mermaid.min.js` の図、登録を外した後の確認。
- 2026-12-17 別件: 08:24 に起動した自分でビルドした版 (`RMEMO_SINGLE_INSTANCE=0`) が、窓が無いまま 1 時間ほど残った。最後のメモは保存されていたが、`session.json` は終了時の保存がされていなかった。閉じる操作を 16 回 (打鍵の有無、2 種類の描画) 試したが再現しない。異常終了の記録も無い。原因は不明。起票するかは S15 で確認する。
- 2026-12-17 S10: fmt、clippy、`cargo test --workspace` (934 件 PASS、5 ignored) が通った。S9 の残りでコードを直したらやり直す。
- 2026-12-17 S9: 利用者が remote-ssh の保存と、ローカルの `mermaid.min.js` での図の表示を確かめ、OK (`error.log` に保存の記録あり)。利用者の了承を得て登録を外した。スタートメニュー、関連付け、`LocalCache` を含むパッケージのデータが消えた。`%APPDATA%\rmemo` は控えと同じで、`%APPDATA%\xmemo` と `%LOCALAPPDATA%\xmemo` はできていない。10 項目すべて OK。
- 2026-12-17 S11: `/code-review` の指摘 1 件 (important): `%LOCALAPPDATA%` が短い名前、ジャンクション、リンクを通っていると、振り替えを検出できない (S6 で限界として書いた件)。直した: `is_redirected` は、LocalCache を `canonicalize` した形とも比べる。ジャンクションのテスト (Windows) とリンクのテスト (Linux) を足し、ジャンクションのテストは直す前の版で落ちることを確かめた。全件のテスト (memo-core 608、rmemo 327) と clippy が通った。比べる形を足しただけで、ふつうの場所での判定は変わらないので、S9 の 7 はやり直していない。ほかに指摘は無い。
- 2026-12-17 S12 (途中): README、CLAUDE.md、PRIVACY.md、STORE.md を書いた (担当のエージェント)。発行元の ID `z197jy3cq298p` は S9 の登録で実物と一致。STORE.md のスクリーンショットの説明と置き場所は、撮った 4 枚 (`target/store-screenshots/`、1582×931、ソフトウェア描画で撮影) に合わせて直した。README のキー表のテストが通る。利用者の確認待ち (説明文、検索語、カテゴリ、プライバシー ポリシー、スクリーンショット)。
- 2026-12-17 S12: 利用者が確認。カテゴリは開発者ツール。短い説明は利用者の文 (Remote-SSH と Markdown プレビュー、AI agent との対話中の一時メモ) に替え、英語も合わせた。掲載文の残り、プライバシー ポリシー、スクリーンショット 4 枚はそのまま承認。
- 2026-12-17 S13 (途中): 90431d5 から `.msix` を作り直し、検査用に 7 日で切れる自己署名の写しを作って、利用者が WACK 10.0.26100.9457 を実行した。全体の結果は PASS。不合格は任意の項目「ブロック済みの実行可能ファイル」(OPTIONAL) の 1 件だけ。指摘は CreateProcessW、ShellExecuteW、文字列の `cmd` `cmd.exe` `Reg` への参照。製品のコードは `cmd` を起動しない (`Command::new("cmd")` はテストだけ)。ShellExecuteW は `opener` (ブラウザで開く)、CreateProcessW と `cmd.exe` は Rust の `std::process` から来るもので、runFullTrust のアプリには認定の妨げにならないと見て、直さない。証明書の信頼は外し、証明書と写しは消した (`target/wack/wack-report.xml` だけ残す)。
- 2026-12-18 S13 (途中): push して PR #13 を作った。CI の `msix` は成功したが、`check` が 2 件失敗した (どちらも S11 の誤り)。Ubuntu の `is_redirected_unc`: Linux の `Path::join` は `\` で終わる `LOCALAPPDATA` にも `/` を足し、比べる形の区切りが二重になっていた → `windows_path_key` で続いた区切りを 1 つにまとめた (表のテストに 2 件追加)。Windows の `is_redirected_through_junction`: CI の一時ディレクトリが短い名前 (`RUNNER~1`) を含み、テストの頼んだ先が合わなかった → テストで頼んだ先を `canonicalize` した形にした。利用者が Ubuntu で `make install` のアイコンと `make lint` を確かめた。
- 2026-12-18 S13 (途中): 815a423 を push。pull_request の CI は 3 つのジョブがすべて成功した。push の CI は Ubuntu で、関係の無いリモートのテスト 2 件が一度失敗した (ポートの再利用。非スコープに記録)。失敗したジョブを再実行したが、`reconnect_gives_up_when_server_gone` がまた失敗した。利用者の判断で、この PR で直す: 繋がらないポートは listen しないソケットで持ち続ける。`testkit_env_isolated_and_stops` は、止めた後に繋がっても、そのサーバーの接続数が増えていないことを確かめる。全件 (memo-core 608、rmemo 327) が通る。
- 2026-12-18 S13: 09d022b の CI は、push と pull_request の両方で 3 つのジョブ (check の ubuntu と windows、msix) がすべて成功した。PR: https://github.com/cbtks/rmemo/pull/13 。CI の `.msix` は手元のものとファイルの一覧 (94 件) が一致し、違いは改行 (CI の Git の CRLF) と exe のビルドの場所の文字列だけ。
- 2026-12-22 S14 (途中): PR #13 をマージ (439f7ea)。main から `.msix` を作り直し (SHA-256 `33DEE6FB…D023D309`)、利用者がプライベート ユーザーで提出した。認定で不合格: 10.1.3 Search Terms (日本語の掲載のキーワード「Emacs」が、自分の出していない製品の名前)。利用者の判断で、同じ理由で落ちるおそれのある「メモ帳 / notepad」も外し、「マルチタブ」と「プレビュー」(英語は multi-tab、preview) を足した。7 つのまま。
- 2026-12-22 S14: 再提出で認定を通り、公開された (https://apps.microsoft.com/detail/9PL4672CV83G)。公開の範囲は、計画の「最初はプライベート ユーザー」から変え、利用者の判断で最初からパブリック ユーザーにした (rviewer と構成が同じで、プライベートを挟んで減らせるリスクが無いため)。利用者が Store から入れて、STORE.md の手順 5 の項目 (起動とピン留め、無名メモの復元、プログラムから開く、同じ窓のタブで開くこと、プレビュー、アンインストール) をすべて確かめた。
- 2026-12-22 S15: README と STORE.md に Store の URL を足した。白い画面の件は、rviewer の調査で分かったことを利用者が #14 に起票した。PID 14632 の件 (窓の無いプロセスが残った) は再現せず、起票しない (この記録にとどめる)。rviewer の #4 への追記はしない。

## 改訂履歴

- 2026-12-16 初版
- 2026-12-16 利用者の承認。S3 で決めるとしていた方式 B (B1)、C (S2 の結果に応じて C0、または C1 と C2)、D の 8 項目を、推奨案で決定として記録
- 2026-12-16 `rmemo` を予約できなかったので、Store の表示名を `xmemo` に変え、製品 ID を記録。アプリの中の名前を未決事項に追加
- 2026-12-17 利用者の決定: exe、見出し、About を両方の OS で `xmemo` にし、データの場所も変える (移行なし)。リポジトリ名と環境変数は変えない。方式 E と S3b を追加し、S4〜S9 の名前を合わせた
- 2026-12-17 S2 の結果を受けて、方式 C を C3 に改め、S6 の作業とテストを合わせた (利用者の決定)
