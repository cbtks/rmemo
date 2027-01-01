# xmemo のプライバシー ポリシー

[English](#privacy-policy-of-xmemo)

最終更新: 2027-01-02

xmemo は、マルチタブのテキストエディタです (リポジトリの名前は rmemo)。このポリシーは、Windows 版 (Microsoft Store 版を含む) と Ubuntu 版に当てはまります。

## 要約

- 作者は、xmemo を通じて利用者の情報を集めません。利用状況の送信、広告、アカウントの登録はありません。作者のサーバーもありません。
- xmemo の通信は、利用者が指定した SSH の接続先 (リモートのファイルを開く、保存する) だけです。このほか、ファイルをプレビューしたときに、開いたブラウザやアプリが外部と通信することがあります (下の「Markdown のプレビューとブラウザ」と「外部のアプリに渡すもの」)。
- 名前を付けていないタブの内容 (無名メモ) と、開いていたタブなどの状態は、利用者のコンピューターの中にだけ保存します。
- SSH のパスワードと鍵のパスフレーズは、保存しません。

## 扱う情報と使い道

xmemo は、次の情報を、文書の編集と保存のためだけに使います。

- 開いたファイルと、編集している文章。
- SSH の設定と鍵: リモートのファイルを使うときに、`~/.ssh/config`、`~/.ssh/known_hosts`、鍵ファイルを読み、ssh-agent があれば使います。秘密鍵は認証の署名に使うだけで、外へ送りません。`known_hosts` には、利用者が「接続して記録」を選んだときだけ、そのホストの行を追記します。
- SSH のパスワードと鍵のパスフレーズ: 必要なときに、入力を隠すダイアログで尋ね、その接続の認証 (または鍵の復号) にだけ使います。踏み台 (ProxyJump) を通るときは、それぞれの接続先ごとに尋ねます。保存せず、次に接続するときは改めて尋ねます。入力欄は読み取った直後に空にし、受け取った値は使い終えたらメモリから消します。ただし、SSH のライブラリ (russh) がパスワードを内部で複製するため、その複製は xmemo からは消せません。

## 通信

- SSH: 利用者がファイルのダイアログかコマンドラインの引数 (`/ssh:...`) で指定した接続先と、`~/.ssh/config` で指定した踏み台に、暗号化した SSH (SFTP) で接続します。リモートのタブは、表示したときに接続して読み込みます。そのため、起動して初めに表示するタブがリモートのファイルのとき (引数で指定したときや、前回表示していたタブを復元したとき) は、起動してすぐに接続します。表示していないタブのためには接続しません。接続している間は、30 秒ごとに keepalive を送ります。
- 接続先のサーバーには、IP アドレス、ユーザー名、開いたり保存したりしたファイルのパスと中身など、その操作に必要な情報が伝わります。接続先での扱いは、それぞれの運営者の方針によります。
- これ以外に、xmemo 自身が通信することはありません (更新の確認もしません。Microsoft Store 版の更新は Microsoft Store が行います)。

## Markdown のプレビューとブラウザ

Markdown のプレビューは、手元で HTML に変換して、既定のブラウザで開きます。文書の中身を変換のために外へ送ることはありません。ただし、開いたブラウザは次の通信をすることがあります。

- 外部の画像: 文書が外部の画像 (`https://...`) を参照していれば、ブラウザが読み込みます。
- Mermaid の図: 文書に Mermaid の図があり、手元に `mermaid.min.js` を置いていなければ、CDN (jsDelivr、`cdn.jsdelivr.net`) から mermaid.js を読み込みます。図の元の文は送りません。`mermaid.min.js` を先に置くと、この通信は起きません (場所は [README](README.md#markdown-のプレビュー))。
- 「全てのタグをHTML表示(危険)」を選んだとき: 文書に書かれたスクリプトなども働くので、文書の内容によっては、ほかの通信も起こります。既定では選ばれていません。
- 文書の中のリンクを開いたとき。

このとき、相手のサーバーには、IP アドレスやブラウザの種類などが伝わります。

## 外部のアプリに渡すもの

- Markdown のプレビューでは、作った HTML のファイルの場所を既定のブラウザに渡します。
- Markdown 以外のファイルのプレビューでは、関連付けられたアプリに、元のファイルか、いまの本文を書いた一時ファイルの場所を渡します。一時ファイルを使うのは、リモートのファイルのときと、保存していない変更があって「一時ファイルを表示」を選んだときです。
- 開いたアプリは xmemo の管理の外で動き、ファイルの内容によっては外部と通信することがあります (HTML の中のスクリプトや外部の画像など)。そのアプリでの扱いは、アプリの提供元の方針によります。
- マウスで選んだ文字、切り取りやコピーをした文字は、OS のクリップボードに入れます。

## 手元に残るもの

次のものを、利用者のコンピューターの中にだけ保存します。暗号化はしません。場所は [README の「データの場所とセッション」](README.md#データの場所とセッション)にあります。

| もの | 内容 |
|---|---|
| 無名メモ (`memo-*.txt`) | 名前を付けていないタブの本文。内容を変えたときと終了時に、自動で保存します |
| `session.json` | 開いているタブ (ファイルのパス。リモートのファイルは接続先のユーザー名とホスト名を含む場所)、カーソルの位置、ウィンドウの大きさと位置、ディスプレイの構成 (それぞれの左上の座標と解像度。保存した位置を戻してよいかの判定に使う)、表示とキーの設定、ファイルのダイアログで最後に使ったフォルダーと接続先 |
| `error.log` | 起動の失敗、プログラムの異常 (パニック)、リモートの操作の記録 (接続先のホスト名、接続や認証の失敗、読み込みと保存のバイト数など)。ファイルのパス (ユーザー名を含むことがあります) が入ることがあります。パスワードとパスフレーズを書く処理はありません。ファイルの中身と入力した文字も書きませんが、環境変数 `RMEMO_DEBUG=1` のときだけは、押したキーと入力した文字を書きます (パスワードとパスフレーズの入力中は、文字の代わりに `<secret>` と書きます)。200 KB を超えると縮めます |
| プレビューの一時ファイル (Markdown から作った HTML と、関連付けられたアプリに渡す一時ファイル) | 文書の内容を含みます。リモートのファイルの内容も含みます。一時的な場所に作り、xmemo の終了時に消します。ただし、アプリが開いたままだと、消せずに残ることがあります |
| `~/.ssh/known_hosts` | 利用者が確認して記録した SSH の接続先の、ホスト名とホスト鍵 |

`error.log` は自動では送信されません。不具合の報告に添えるときは、知られたくない内容が無いかを先に確かめてください。

## 確認と削除

- 上のものは、どれも、xmemo を終了してから、利用者が見たり消したりできます。無名メモは、タブを閉じるときに「削除して閉じる」を選んでも消せます。
- Microsoft Store 版は、アンインストールすると、無名メモ、`session.json`、`error.log` がすべて消えます (環境変数 `RMEMO_DIR` で場所を変えたもの、名前を付けて保存したファイル、`known_hosts` は残ります)。残したい無名メモは、先に名前を付けて保存してください。自分でビルドした版では残るので、データの場所を削除してください。

## Microsoft Store

Microsoft Store からの入手と更新、Windows の診断データは、[Microsoft のプライバシー ステートメント](https://privacy.microsoft.com/privacystatement)に従って Microsoft が扱います。利用者の Windows の設定によっては、Microsoft がインストール数や異常終了などの統計を作者に提供することがあります。これは xmemo が送るものではありません。

## 変更と問い合わせ

このポリシーを変えるときは、このファイルを更新します。変更の履歴は GitHub で見られます。

問い合わせは [GitHub の issue](https://github.com/cbtks/rmemo/issues) へお願いします。issue は公開されるので、個人の情報やパスワードを書かないでください。

---

# Privacy Policy of xmemo

[日本語](#xmemo-のプライバシー-ポリシー)

Last updated: 2027-01-02

xmemo is a multi-tab text editor (its repository is named rmemo). This policy applies to the Windows version (including the Microsoft Store version) and the Ubuntu version.

## Summary

- The author does not collect any information about you through xmemo. There is no usage reporting, no advertising, and no account. The author does not run any server for xmemo.
- xmemo uses the network only to connect to the SSH hosts that you specify (to open and save remote files). In addition, when you preview a file, the browser or app that opens it may contact external servers (see "Markdown preview and the browser" and "What is passed to other apps").
- The contents of unnamed tabs (unnamed memos) and the state of your tabs are stored only on your computer.
- SSH passwords and key passphrases are not saved.

## Information xmemo uses, and why

xmemo uses the following only to edit and save your documents.

- The files you open and the text you edit.
- SSH settings and keys: when you use remote files, xmemo reads `~/.ssh/config`, `~/.ssh/known_hosts` and your key files, and uses ssh-agent if it is available. Private keys are used only to sign authentication requests and are never sent. xmemo adds a line for a host to `known_hosts` only when you choose "接続して記録" (connect and record).
- SSH passwords and key passphrases: xmemo asks for them when needed, in a dialog that hides your input, and uses them only to authenticate that connection (or to decrypt the key). When the connection goes through jump hosts (ProxyJump), it asks for each host separately. They are not saved, and you are asked again the next time xmemo connects. The input field is cleared right after it is read, and the value is erased from memory after use. However, the SSH library (russh) makes its own copy of the password internally, and xmemo cannot erase that copy.

## Network connections

- SSH: xmemo connects over encrypted SSH (SFTP) to the hosts you specify in the file dialog or in command-line arguments (`/ssh:...`), and to the jump hosts specified in `~/.ssh/config`. Remote tabs are loaded when they are displayed, and xmemo connects at that time. This means that it connects right after startup if the first tab displayed is a remote file (one specified as an argument, or the tab restored from the previous session). It does not connect for tabs that are not displayed. While connected, it sends a keepalive every 30 seconds.
- The servers you connect to receive what the operation requires, such as your IP address, your user name, and the paths and contents of the files you open or save. How they handle it is up to their operators.
- xmemo itself makes no other connections (it does not check for updates; the Microsoft Store version is updated by the Microsoft Store).

## Markdown preview and the browser

xmemo converts Markdown documents to HTML on your computer and opens the result in your default browser. The document is not sent anywhere for conversion. However, the browser may make the following connections.

- External images: if the document refers to external images (`https://...`), the browser loads them.
- Mermaid diagrams: if the document contains Mermaid diagrams and you have not placed `mermaid.min.js` on your computer, the browser loads mermaid.js from a CDN (jsDelivr, `cdn.jsdelivr.net`). The source text of the diagrams is not sent. If you place `mermaid.min.js` beforehand, this connection is not made (see the [README](README.md#markdown-のプレビュー), in Japanese, for the location).
- If you choose "全てのタグをHTML表示(危険)" (show all HTML tags, unsafe): scripts in the document also run, so other connections may occur depending on the document. This is not the default.
- When you open a link in the document.

In these cases, the server receives information such as your IP address and the type of your browser.

## What is passed to other apps

- For a Markdown preview, xmemo passes the location of the generated HTML file to your default browser.
- For a preview of any other file, xmemo passes to the associated app the location of either the original file or a temporary file that contains the current text. A temporary file is used for remote files, and when there are unsaved changes and you choose "一時ファイルを表示" (show a temporary file).
- The app that opens the file runs outside the control of xmemo, and it may contact external servers depending on the contents of the file (for example, scripts or external images in HTML). How the app handles the file is up to its provider.
- Text that you select with the mouse, cut, or copy is put on the system clipboard.

## What is stored on your computer

The following are stored only on your computer. They are not encrypted. The locations are listed in the [README](README.md#データの場所とセッション) (in Japanese).

| Item | Contents |
|---|---|
| Unnamed memos (`memo-*.txt`) | The text of unnamed tabs. They are saved automatically when you change them and when you quit |
| `session.json` | Open tabs (file paths; for remote files, locations that include the user name and host name), cursor positions, the window size and position, the display layout (the top-left coordinates and resolution of each display, used to decide whether to restore the saved position), display and key settings, and the last folder and host used in the file dialog |
| `error.log` | Records of startup failures, program faults (panics), and remote operations (host names, connection and authentication failures, the number of bytes read and saved, and so on). It may contain file paths (which may include your user name). xmemo has no code that writes passwords or passphrases. File contents and the text you type are not written either, except that when the environment variable `RMEMO_DEBUG=1` is set, the keys you press and the text you type are written (while you are entering a password or passphrase, `<secret>` is written instead of the text). The file is shortened when it exceeds 200 KB |
| Temporary preview files (HTML generated from Markdown, and temporary files passed to associated apps) | Contain the contents of the document, including the contents of remote files. They are created in a temporary location and deleted when you quit xmemo. However, a file may remain if an app still has it open |
| `~/.ssh/known_hosts` | Host names and host keys of the SSH hosts that you confirmed and recorded |

`error.log` is never sent automatically. Before you attach it to a bug report, check that it contains nothing you want to keep private.

## Viewing and deleting your data

- You can view or delete any of the above after you quit xmemo. You can also delete an unnamed memo by choosing "削除して閉じる" (delete and close) when you close its tab.
- Uninstalling the Microsoft Store version removes all unnamed memos, `session.json`, and `error.log` (files in a location you set with the environment variable `RMEMO_DIR`, files you saved with a name, and `known_hosts` remain). Save any unnamed memos you want to keep with a name before uninstalling. If you built xmemo yourself, these files remain, so delete the data folder.

## Microsoft Store

Microsoft handles downloads and updates from the Microsoft Store, and Windows diagnostic data, under the [Microsoft Privacy Statement](https://privacy.microsoft.com/privacystatement). Depending on your Windows settings, Microsoft may provide the author with statistics such as the number of installs and crashes. xmemo itself does not send them.

## Changes and contact

When this policy changes, this file is updated. The history is available on GitHub.

For questions, please open an [issue on GitHub](https://github.com/cbtks/rmemo/issues). Issues are public, so do not include personal information or passwords.
