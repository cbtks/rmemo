# Microsoft Store の掲載文と提出の控え

Partner Center での提出に使う文と手順の控え。機能を変えたら、ここと `PRIVACY.md` も見直す。構成と手順は rviewer (cbtks/rviewer) の `packaging/msix/STORE.md` に倣った。

文字数などの制限は、rviewer で 2026-12-15 に Microsoft の文書 ([掲載情報](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/add-and-edit-store-listing-info)、[画像](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/msix/screenshots-and-images)) を見たもの。変わりうるので、提出時に確認する。

## 基本の情報

| 項目 | 値 |
|---|---|
| 製品名 | xmemo (`rmemo` は予約できなかった) |
| 製品 ID | `Package/Identity/Name` は `cbtks.xmemo`、`Publisher` は `CN=CE95FEA2-A640-47C9-94B3-E9834CF9B6B8`、`PublisherDisplayName` は `cbtks` (マニフェストと一致させる) |
| Store の URL | <https://apps.microsoft.com/detail/9PL4672CV83G> (Store ID `9PL4672CV83G`。2026-12 に公開) |
| カテゴリ | 開発者ツール (Developer tools。rviewer と同じ)。下位のカテゴリは提出時に選ぶ |
| 価格 | 無料 |
| 公開する国 | 日本だけ |
| 掲載の言語 | 日本語だけ (画面が日本語だけのため)。英語の掲載は、英語の画面に対応するときに検討する。足すときは、パッケージに無い言語なら、Partner Center の「追加の掲載言語」を使う |
| プライバシー ポリシーの URL | `https://github.com/cbtks/rmemo/blob/main/PRIVACY.md` (`main` に入ってから有効) |
| Web サイト | `https://github.com/cbtks/rmemo` |
| サポートの連絡先 | `https://github.com/cbtks/rmemo/issues` |
| アーキテクチャ | x64 |
| 最も古い Windows | Windows 11 (`10.0.22000.0`) |

## 日本語の掲載

### 短い説明 (270 文字まで推奨)

```
Remote-SSH とMarkdown プレビューに対応したメモ帳に似たマルチタブのテキストエディタです。AI agentとの対話中の一時メモ作成や Markdown のプレビューを効率的に行うことが可能です。
```

### 説明 (10,000 文字まで)

```
xmemo は、マルチタブのテキストエディタです。AI との対話で使う一時的な文章の作成や、AI が出力した大量の Markdown を素早く確かめることを想定しています。

タブを切り替えて、複数のテキストと Markdown を同時に開いて編集できます。名前を付けずにメモを書くこともでき、名前を付けていないタブの内容は自動で保存され、次に起動したときにタブとして戻ります。

Markdown は、Mermaid の図を含めて、既定のブラウザでプレビューできます。プレビューにも、元の文書の行番号が付きます。HTML、メール、CSV など、そのほかのファイルは、関連付けられたアプリで開けます。

キー操作は Emacs 風 (既定) と Windows 風を、メニューで切り替えられます。メニューの各項目には、対応するキーを併記しています。

■ 主な機能
・タブで複数の文書を開いて編集
・名前を付けていないメモの自動保存と復元
・行番号、インクリメンタルサーチ、置換、右端での折り返し、拡大と縮小、フォントの選択
・Markdown (Mermaid の図を含む) のブラウザでのプレビュー
・HTML、メール、CSV などのファイルを、関連付けられたアプリで表示
・マウスで選んだ文字をクリップボードにコピー、右クリックで貼り付け
・文字コードは UTF-8 と Shift_JIS (CP932)。改行は CRLF と LF
・SSH のサーバーのファイルを SFTP で開いて保存 (鍵、ssh-agent、パスワード、ProxyJump に対応)。コマンドラインからも開けます
・ライトとダークの外観 (Windows の設定に追従)

■ ご注意
・画面の言語は日本語だけです。
・アンインストールすると、名前を付けていないタブの内容 (無名メモ) と設定も消えます。残したいメモは、先に「名前を付けて保存」で、ドキュメントなどのフォルダーに保存してください。
・Mermaid の図や外部の画像を含む Markdown をプレビューすると、ブラウザが外部から読み込むことがあります。
・スクリプトなど、開くとプログラムが動くおそれのある種類のファイルは、関連付けられたアプリで開けません。
・AppData フォルダーの直下などにファイルを保存すると、Windows がそのファイルをこのアプリ専用の場所に振り替えることがあります。そのときはステータスバーでお知らせします。

オープンソース (MIT License) です。利用状況の送信や広告はありません。
```

### このバージョンの最新情報 (1500 文字まで)

1.3.0 の文。Store で公開した前の版 (1.2.0) からの変更を書いてある。版を出すたびに、英語の "What's new in this version" と一緒に書き直す。

```
"M-p" で Markdown だけでなく、htmlやeml等も関連付いたアプリで開くことができるようになりました。
```

### 機能 (1 つ 200 文字、20 個まで)

- タブで複数のテキストと Markdown を同時に編集
- 名前を付けずに書いたメモを自動で保存し、次の起動で復元
- Markdown をブラウザでプレビュー (行番号、Mermaid の図に対応)
- HTML、メール、CSV などのファイルを、関連付けられたアプリで表示
- Emacs 風と Windows 風のキー操作を切り替え
- 行番号、インクリメンタルサーチ、置換
- UTF-8 と Shift_JIS (CP932) に対応
- SSH (SFTP) のサーバーのファイルを開いて保存 (鍵、ssh-agent、パスワード、ProxyJump)。コマンドラインからも開ける
- 未知の SSH ホスト鍵は、指紋を表示して確認
- マウスで選んでコピー、右クリックで貼り付け
- ライトとダークの外観 (Windows の設定に追従)

### キーワード (7 つまで)

Store のポリシー (10.1.3): キーワードは 7 つまでで、製品に関係があり、自分が出していない製品の名前 (Emacs、メモ帳 (Notepad) など) を使わない。1 回目の提出は「Emacs」で落ちた。

- テキストエディタ
- メモ
- Markdown
- SSH
- SFTP
- マルチタブ
- プレビュー

### スクリーンショットの説明 (1 つ 200 文字まで)

1. タブで複数の文書を開いたところ (Markdown)
2. ダークの外観
3. 長い文の折り返し (日本語の禁則処理)
4. たくさんのタブと文字の拡大 (ダークの外観)

## 英語の掲載

今は出していない (「基本の情報」の「掲載の言語」)。出すときのための控えで、日本語の掲載と一緒に直しておく。

画面は日本語だけなので、説明の先頭でそのことを書く。

### Short description

```
A Notepad-like multi-tab text editor with Remote-SSH and Markdown preview. It lets you write temporary notes while talking with an AI agent and preview Markdown efficiently. The user interface is in Japanese only.
```

### Description

```
Note: The user interface of xmemo is in Japanese only.

xmemo is a multi-tab text editor. It is designed for writing short-lived text, such as messages for AI chats, and for quickly reviewing large amounts of Markdown produced by AI.

Switch between tabs to open and edit several text and Markdown documents at once. You can also write memos without giving them a file name. The contents of unnamed tabs are saved automatically and come back as tabs the next time you start xmemo.

Markdown documents, including Mermaid diagrams, can be previewed in your default browser. The preview shows the line numbers of the original document. Other files, such as HTML, email, and CSV files, can be opened in their associated apps.

Key bindings can be switched between Emacs-style (the default) and Windows-style from the menu. Each menu item shows its key.

Main features
- Open and edit several documents in tabs
- Automatic saving and restoring of unnamed memos
- Line numbers, incremental search, replace, word wrap, zoom, and font selection
- Markdown preview in your browser, including Mermaid diagrams
- Open HTML, email, CSV, and other files in their associated apps
- Copy by selecting with the mouse, and paste with a right click
- UTF-8 and Shift_JIS (CP932) encodings, CRLF and LF line endings
- Open and save files on SSH servers over SFTP (keys, ssh-agent, passwords, and ProxyJump). You can also open them from the command line
- Light and dark appearance that follows the Windows setting

Please note
- The user interface is in Japanese only.
- Uninstalling xmemo also removes the contents of unnamed tabs (unnamed memos) and the settings. Save any memos you want to keep with a name, in a folder such as Documents, before uninstalling.
- When you preview Markdown that contains Mermaid diagrams or external images, your browser may load them from external servers.
- Scripts and other types of files that could run a program when opened cannot be opened in their associated apps.
- If you save a file directly in the AppData folder, Windows may redirect the file to a location private to this app. xmemo tells you in the status bar when this happens.

xmemo is open source (MIT License). It has no usage reporting and no advertising.
```

### What's new in this version

1.3.0 の文 (1.2.0 からの変更)。日本語の「このバージョンの最新情報」と同じ内容にし、版を出すたびに一緒に書き直す。

```
"M-p" now opens not only Markdown but also other files, such as .html and .eml, in their associated apps.
```

### Features

- Edit several text and Markdown documents at once in tabs
- Saves memos written without a file name automatically and restores them at the next start
- Preview Markdown in your browser, with line numbers and Mermaid diagrams
- Open HTML, email, CSV, and other files in their associated apps
- Switch between Emacs-style and Windows-style key bindings
- Line numbers, incremental search, and replace
- UTF-8 and Shift_JIS (CP932) encodings
- Open and save files on SSH (SFTP) servers (keys, ssh-agent, passwords, ProxyJump). You can also open them from the command line
- Shows the fingerprint of unknown SSH host keys for confirmation
- Copy by selecting with the mouse, and paste with a right click
- Light and dark appearance that follows the Windows setting
- User interface in Japanese only

### Keywords

- text editor
- memo
- Markdown
- SSH
- SFTP
- multi-tab
- preview

### Screenshot captions

1. Several documents open in tabs, editing Markdown (Japanese user interface)
2. Dark appearance
3. Wrapping long lines (with Japanese line-breaking rules)
4. Many tabs and a larger font (dark appearance)

## 制限付きの capability (`runFullTrust`) の理由

マニフェストの capability は `internetClient` (SSH の通信) と `runFullTrust` の 2 つ。制限付きは `runFullTrust` だけ。

日本語 (控え):

```
xmemo は、Win32 のデスクトップ アプリ (Rust 製) を MSIX にしたテキストエディタです。次のために runFullTrust を使います。
1. 利用者がアプリのファイルのダイアログで選んだ、任意の場所のファイルを読み書きする。名前を付けていないメモを、アプリのデータの場所に自動で保存する。
2. Markdown のプレビューとして、手元で作った HTML ファイルを既定のブラウザで開く。そのほかのファイルは、利用者が操作したときに、関連付けられたアプリで開く (スクリプトなど、プログラムが動くおそれのある種類は開かない)。
3. 利用者の ~/.ssh の設定、鍵、known_hosts を読み、OpenSSH の ssh-agent (名前付きパイプ) を使って、利用者が指定したサーバーに SSH (SFTP) で接続する。利用者が承認したときだけ known_hosts に追記する。
4. 二重起動を防ぐために、名前付きパイプで、動いている xmemo に開くファイルを渡し、その窓を前面に出す。
管理者権限は要求しません。サービスやドライバーは入れません。
```

英語 (提出に使う):

```
xmemo is a Win32 desktop text editor (written in Rust) packaged as MSIX. It needs runFullTrust to:
1. Read and write files in any location that the user chooses in the app's file dialog, and automatically save unnamed memos in the app's data folder.
2. Open a locally generated HTML file in the default browser to preview Markdown, and open other files in their associated apps when the user asks for it (scripts and other types that could run a program are not opened).
3. Read the user's SSH settings, keys, and known_hosts in ~/.ssh, use the OpenSSH agent (named pipe), and connect over SSH (SFTP) to servers that the user specifies. It appends to known_hosts only when the user approves.
4. Prevent multiple instances: pass the files to open to the running xmemo over a named pipe, and bring its window to the front.
The app does not request administrator rights and does not install any services or drivers.
```

## 審査担当者向けの注記 (Notes for certification)

```
The user interface is in Japanese only. No account or sign-in is required. Basic use needs no Internet connection.

The default key bindings are Emacs-style (for example, Ctrl+S is incremental search, not save). Please use the menu bar, or switch to Windows-style keys with menu "編集" (Edit) > "キーアサイン" (Key bindings) > "Windows".

A. Editing and unnamed memos
1. Start xmemo. An empty tab is shown. Type some text. The tab title becomes the first line of the text, and the text is saved automatically as an unnamed memo.
2. Quit with menu "ファイル" (File) > "終了" (Quit), then start xmemo again. The tab and its text are restored.
3. Menu "ファイル" (File) > "名前を付けて保存" (Save as) opens the app's own file dialog. Choose a folder such as Documents, enter a name in "ファイル名" (File name), for example test.md, and click "保存" (Save).

B. Markdown preview (the diagram needs an Internet connection)
1. In the tab saved as test.md, write the following and save it with menu "ファイル" (File) > "保存" (Save):
     # Hello
     ```mermaid
     graph TD; A-->B
     ```
2. Menu "表示" (View) > "ファイルのプレビュー" (Preview file). The document opens in the default browser. The Mermaid diagram script is loaded from cdn.jsdelivr.net. Without an Internet connection, the source text of the diagram is shown instead. This is expected.
3. For other files, such as .html or .csv, the same menu item opens the file in its associated app. If no app is associated, or the type could run a program (such as .bat), only a message is shown in the status bar.

C. Opening files from File Explorer
Right-click a .txt or .md file > "Open with" > xmemo. The file opens in a tab. If xmemo is already running, the file opens as a new tab in the running window. xmemo does not change the default app.
You can also start xmemo from PowerShell or the Run dialog with the command "xmemo" (app execution alias), optionally followed by file paths.

D. SSH (optional)
This needs your own SSH server with SFTP. Menu "ファイル" (File) > "開く" (Open), select the "リモート" (Remote) tab, enter user@host in "接続先" (Host), and click "接続" (Connect). The app asks for a password if one is needed, and does not save it.
You can also open a remote file from PowerShell with the command: xmemo /ssh:user@host:/path/to/file

Uninstalling removes the unnamed memos and settings. This is stated in the Store description.
To exit, use menu "ファイル" (File) > "終了" (Quit).
```

## スクリーンショットの撮り方

デスクトップ用は 1366x768 以上の PNG で、1 枚以上 (4 枚以上が推奨、10 枚まで)。画像は掲載の言語ごとにアップロードする。

1. 実際のデータに触れないよう、一時ディレクトリを使って起動する。パッケージ版は環境変数を付けて起動しにくいので、自分でビルドした exe を使う (画面は同じ)。ふだん使っている xmemo とは別に動くように、二重起動の防止も切る。

   ```
   cargo build --release
   $env:RMEMO_DIR = "$env:TEMP\xmemo-shots"; $env:RMEMO_SINGLE_INSTANCE = "0"
   .\target\release\xmemo.exe
   Remove-Item Env:RMEMO_DIR, Env:RMEMO_SINGLE_INSTANCE
   ```

2. 公開してよい内容だけを書く。例: 作り話の短いメモ、Mermaid の図を含むサンプルの Markdown。ファイルは、ユーザー名を含まない場所 (`C:\demo` など) に保存する。ファイルのダイアログ、タブのツールチップ、ステータスバーにパスが出るので、ユーザー名やほかのファイルの名前が映らないようにする。SSH の例は、実在の接続先に接続せず、ダイアログの接続先に `user@example.com` と入れた状態を撮る。
3. 窓を 1366x768 以上に広げ、Windows の「Snipping Tool」などで窓だけを撮る。4 枚は「スクリーンショットの説明」の順 (タブと Markdown、ダーク、折り返し、多くのタブと拡大)。外観、折り返し、拡大はメニューの「表示」で切り替える。
4. ブラウザの画面を撮るときは、アドレス欄に出るプレビューの HTML のパス (`%TEMP%` の下でユーザー名を含む)、ブックマーク、アカウントの画像が入らないように切り取る。切り取った後も 1366x768 以上にする。
5. 撮った画像は `target\store-screenshots\` など `target/` の下に置き、コミットしない。
6. 出す前に、ユーザー名、ホスト名、ほかの窓、通知が映っていないことを確かめる。
7. 終わったら、`RMEMO_DIR` に使ったフォルダ (`%TEMP%\xmemo-shots`) と、サンプルを置いたフォルダを削除する。

## 提出の手順

提出と公開は外部への公開なので、操作の直前に利用者が確認する。

1. `main` で、`Cargo.toml` の版と `Package.appxmanifest` の `Version` を確かめる。2 回目からは、前に出したものより上げる。Revision (4 つ目の数字) は 0。
2. `package.ps1` を実行し、`target\dist\xmemo_<版>.0_x64.msix` を作る。CI の `msix` のジョブの成果物 (`xmemo-msix`) を使ってもよい。
3. (任意) Windows App Certification Kit で検査する。管理者権限が要る。
4. Partner Center で xmemo の提出を作り、次を入れる。
   - 価格と使用可能状況: 無料。公開の範囲は、最初は「プライベート ユーザー」(Private audience)。入れてもらう人のグループ (既知のユーザー グループ) を作って選ぶ。グループには個人用の Microsoft アカウントのメール アドレスを登録する (職場や学校のアカウントは使えない)。**一度「パブリック ユーザー」で出すと、後の提出で「プライベート ユーザー」に戻せない。**
   - プロパティ: カテゴリ、プライバシー ポリシーの URL、Web サイト、サポートの連絡先。
   - 年齢区分: 質問票に、実際の機能のとおりに答える。
   - パッケージ: 手順 2 の `.msix`。
   - 掲載: 日本語。上の文とスクリーンショット。
   - 提出のオプション: `runFullTrust` の理由と、審査担当者向けの注記。
5. 認定を通ったら、プライベート ユーザー用のリンクから入れて確かめる: スタートメニューのアイコンと起動、ピン留め、無名メモの復元、「プログラムから開く」、PowerShell からの `xmemo <ファイル>`、起動中にもう 1 つ開いたときに同じ窓のタブで開くこと、プレビュー、アンインストール (スタートメニューから消え、パッケージのデータも消える)。手元で `package.ps1 -Run` の登録が残っていれば、先に外す (同じ ID なので、外すと Store 版のデータも消える)。
6. 問題が無ければ、公開の範囲を「パブリック ユーザー」に変えた提出を作る。もう一度認定を受けることがある。
7. Store のページを開き、説明が出ることを確かめる。掲載の言語が 2 つ以上なら、言語ごとに確かめる (rviewer では、英語のページでも短い説明が日本語のまま出た)。
8. Store の URL を、この控えの「基本の情報」と `README.md` に足す。

### 2 回目からの更新

上の手順は初回のもの。更新では、次のようにする。

1. 公開の前に、確認に使う PC に、Store から前の版を入れ、無名メモを書き、設定を変えておく (公開の後では、前の版を入れられない)。`package.ps1 -Run` の登録が残っていれば、先に外す。
2. 上の手順 1 と 2 のとおりに、版を上げた `.msix` を用意する。
3. 「このバージョンの最新情報」と "What's new in this version" を、前に公開した版からの変更に書き直す。
   PR の前に、下の「公開の前にサンドボックスで確かめる」も行う。
4. Partner Center で更新の提出を作り、次を変える。ほかは前の提出のまま使う。
   - 価格と使用可能状況: 公開の範囲と、公開する国は変えない。
   - パッケージ: 前の版の `.msix` を、手順 2 のものに差し替える。
   - 掲載: 手順 3 の最新情報を入れる。説明、機能、スクリーンショットは、変えたものだけ入れ直す。
   - 提出のオプション: 審査担当者向けの注記を変えたときは、入れ直す。
5. 公開されたら、手順 1 の PC で更新し、版が上がったことと、無名メモと設定が残ることを確かめる。
6. 入れた人の版は、元に戻せない。問題があれば、直して、さらに上の版を出す。

### 公開の前にサンドボックスで確かめる

Store 版を使っている PC では、データが消えるので `package.ps1 -Run` を使えない。代わりに Windows サンドボックス (Pro 以上。Windows の機能 `Containers-DisposableClientVM` を有効にして、再起動する) を使うと、PC のデータに触れずに、パッケージ版の動きを確かめられる。1.3.0 で確かめた方法:

1. `package.ps1` で作った `.msix` を ZIP として展開し、`[Content_Types].xml` と `AppxBlockMap.xml` を除く。置き場所は `target\` の下にし、コミットしない。
2. `.wsb` の設定で、展開したものと試験用のファイルを読み取り専用で渡す。`~/.ssh` や本物のデータは渡さない。
3. サンドボックスの中で、開発者モードにし (`HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock` の `AllowDevelopmentWithoutDevLicense` を 1)、展開したものを `C:\` の下に写して、`Add-AppxPackage -Register <場所>\AppxManifest.xml` で登録する。署名は要らない。
4. `%LOCALAPPDATA%\Microsoft\WindowsApps\xmemo.exe` で起動して確かめる。

サンドボックスは、閉じると中身が消える。初めから入っているアプリが少なく、`.txt` などは xmemo が既定になる。前の版からの更新と、ほかのアプリとの組み合わせは確かめられないので、公開の後に見る。
