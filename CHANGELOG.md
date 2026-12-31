# GoliDeck

## 未リリース / Unreleased

- [#33](https://github.com/enegoli/GoliDeck/issues/33) ドックに「ごみ箱」があると、表示中に約 2 秒ごとに動きが止まることがある問題を直しました。ごみ箱が空かどうかの確認は、削除したファイルが多いほど時間がかかります。この確認を裏で行うようにしたので、その間も拡大やスクロールが続きます。デッキの切り替えも同じ理由で遅れなくなりました。
- ごみ箱の確認に時間がかかる PC では、確認の間隔を自動で広げます。そのため、空にした後などのアイコンの切り替わりが数秒遅れることがあります。

A dock with the Recycle Bin on it could stop moving about every two seconds while it was shown. Windows needs longer to tell whether the bin is empty the more deleted files it holds, and the dock waited for that. It now asks in the background, so zooming and scrolling go on, and changing decks no longer waits either. Where the answer takes long, the dock asks less often, so the icon can change a few seconds after the bin was filled or emptied.

## v0.2.2

- **表示言語**: 簡体字中国語・韓国語・トルコ語を追加しました。ドック、操作パネル、ウィジェット、設定画面、インストーラーが対象です。Windows の表示言語に合わせて自動で選び、設定の「全般」→「言語」でも変えられます。対応していない言語の Windows（繁体字中国語を含む）では英語で表示します。
- 設定の検索とアイコンライブラリの検索は、表示中の言語の言葉でも探せます。
- 「言語」で追加した 3 言語のどれかを選ぶと、v0.2.1 以前はその設定ファイルを読めません。前の版に戻すときは、先に「Windows に合わせる」・English・日本語のどれかに戻してください。

GoliDeck is now also available in **Simplified Chinese, Korean and Turkish**: the dock, its panels, the widgets, the settings and the installer. It follows the display language of Windows, or the choice under General → Language. On a Windows in any other language, including Traditional Chinese, it stays in English. The search of the settings and of the icon library also understands words of the language in use.

v0.2.1 and earlier cannot read a settings file in which one of the three new languages was chosen under Language. Before going back to an older version, choose Match Windows, English or Japanese there.

## v0.2.1

- [#28](https://github.com/enegoli/GoliDeck/issues/28) スタックのグリッド表示とリスト表示で、背景の途中に帯が見える問題を直しました。背景は上から下まで 1 色になります。

The background of a stack in the grid and list views is now a single color. Before, its gloss ended at a hard line, which looked like a bar across the entries.

## v0.2.0

- **デッキ**: アイテムを用途ごとのデッキに分け、1 本のドックで切り替えられます。右クリック →「デッキ」、ドックの上で Shift+ホイール、ショートカットキー（初期状態は未割り当て）、ウィジェットで切り替えます。設定の「デッキ」で作成・複製・名前の変更・並べ替え・削除ができ、削除は元に戻せます。
- **共通のアイテム**: 右クリック →「表示するデッキ」で、アイテムを全デッキの先頭か末尾に置けます。登録は 1 つなので、編集はすべてのデッキに反映されます。別のデッキへの移動とコピーもできます。
- **切り替えモーション**: デッキのアイテムだけが動く「中央のみ」と、背景ごと動く「ドック全体」から選べます。それぞれ「なし」を含む 7 種類（計 12 種類の動き）で、時間も変えられます。設定画面で動きを試せます。軽量モードと、Windows の「アニメーション効果」がオフのときは、すぐに切り替わります。
- **ウィジェット**: 時刻・天気・音量・再生中の曲・CPU の使用率などを、ドックの上に表示します。時計とカレンダー、PC の状態、バッテリー、Wi-Fi、Bluetooth、タイマー、やることリスト、メモ、クリップボードの履歴、直前に使っていたウィンドウの操作など、58 種類から選べます。
- **操作パネル**: 音量・マイク・明るさ・再生中の曲などを、Windows の設定を開かずにドックの横のパネルで直接操作できます。音のパネルでは、アプリごとの音量と再生デバイスも変えられます。音量・マイク・明るさは、タイルの上でホイールを回すだけでも変わります。
- **ウィジェットの見た目**: 初期状態はリキッドグラスです。ガラスの色（自動・ホワイト・ブラック・好きな色）、不透明度、角の丸み、文字とアイコンの色を全体でまとめて変えられ、ウィジェットごとに個別の見た目にもできます。自分でアイコンを選んだウィジェットは、そのアイコンで表示します。
- **設定の「ウィジェット」タブ**: 見本・分類・検索から選んで追加できます。全体の見た目と、選択中のウィジェットの設定・見た目もここで変えられます。
- 天気は、ウィジェットを置いている間だけ Open-Meteo から取得します。送るのは選んだ都市のおおよその座標だけです。
- 更新前の設定は 1 つのデッキとして引き継ぎ、並び順も見た目も変わりません。デッキを増やすまで、ドックに新しい表示は加わりません。
- v0.1.11 以前は、ウィジェットを含む設定を読めません。また、設定を保存するとデッキの情報が消え、すべてのデッキのアイテムが 1 列に並びます。前の版に戻すときは、更新前に「全般」→「保存済みの設定を退避」で退避した設定を使ってください。

**Decks** split the items of one dock into sets for different purposes. Switch with right-click → Decks, Shift+wheel over the dock, hotkeys (not assigned by default) or widgets. The new Decks tab creates, duplicates, renames, reorders and deletes them, and deleting can be undone. Under Shown On in the right-click menu, an item can be shared at the start or end of all decks, or moved or copied to another one. A shared item is a single entry, so an edit applies everywhere.

**Transitions** move either only the items of the deck or the entire dock, with seven choices each including None (twelve motions in total) and an adjustable duration. The settings window has a preview. Decks change at once in Lightweight Mode and when animation effects are off in Windows.

**Widgets** show the time, weather, volume, playing track, CPU load and more on the dock. There are 58, among them clocks and calendars, PC status, battery, Wi-Fi, Bluetooth, timers, a to-do list, a memo, clipboard history, and actions for the window you used last.

**Panels** open beside the dock to change the volume, microphone, brightness or playback without opening Windows Settings. The sound panel also has the volume of each app and the playback device. Over a Volume, Microphone or Brightness tile, the mouse wheel changes the value directly.

**Widget look**: tiles are liquid glass by default. The glass color (automatic, white, black or any other), opacity, corners and the color of text and signs can be set for all widgets together, or a widget can have a look of its own. A widget with an icon of your own shows that icon. The new Widgets tab in the settings has a gallery with previews, categories and search, and all of these options.

The weather comes from Open-Meteo, only while that widget is on the dock, and only the rounded coordinates of the chosen city are sent.

Existing settings become a single deck with the same order and look, and nothing new appears on the dock until you add a second deck. v0.1.11 and earlier cannot read settings that contain a widget. They also drop the deck information when they save, which puts the items of all decks in one row. Before updating, keep a copy with General → Back up saved settings if you may want to go back.

## v0.1.11

- ショートカットキーをアイコンとして登録できます。クリックすると、`Win+Shift+C` のように登録したキーを同時に押します。修飾キーを含めて 8 キーまで同時に押せます。PowerToys や Windows のよく使うキーは一覧から選べます。グループにも入れられます。v0.1.10 以前はこのアイテムを含む設定を読めないので、前の版に戻すときは先に削除してください。
- [#23](https://github.com/enegoli/GoliDeck/issues/23) 48 px 以下のアイコンしか持たないアプリが、薄い枠の中央に小さく表示される問題を直しました。ほかのアイコンと同じ大きさで表示します。
- 待機中のメモリ使用量を減らしました。動きのないドックは描画用の画像を手放し、次に動くときに作り直します。見た目と反応は変わりません。

Keyboard shortcuts can be added as icons. Clicking one presses its keys together, such as `Win+Shift+C`, with up to eight keys including modifiers. Common PowerToys and Windows shortcuts can be picked from a list, and groups can contain them too. v0.1.10 and earlier cannot read settings that contain such an item: remove it before going back to an older version.

Programs whose largest icon is 48 px or smaller no longer appear as a tiny icon inside a faint square frame. The icon now fills its slot like the others.

The dock uses less memory while idle. When nothing moves it frees the picture it draws into and creates it again for the next frame; it looks and responds as before.

## v0.1.10

- フォルダのスタックに「リスト」表示を追加しました。更新日時とサイズも表示できます。長い名前は末尾と拡張子を残して省略し、マウスを乗せると全文を表示します。
- スタックごとに、並べ替え（名前・更新日時・種類・サイズ、昇順・降順、フォルダを先に表示）と、表示する対象・拡張子を設定できます。以前からのスタックの表示は変わりません。
- 開いているスタックで Ctrl+F か検索ボタンを押すと、表示中のフォルダを名前で絞り込めます。
- サブフォルダをスタック内でたどれます。「サブフォルダのクリック」を「スタック内で移動」にすると、戻る・パンくず・「フォルダを開く」が使えます。初期設定は従来どおりエクスプローラーで開きます。
- 名前順で 150 件目より後ろのファイルも、並べ替えと検索の対象になりました。続きは「さらに表示」で表示します。
- フォルダの読み取りとアイコンの取得を裏で行うので、項目の多いフォルダや遅い共有でもドックの操作が止まりません。空のフォルダ・一致なし・読み込み中・アクセス不可を区別して表示します。
- 狭い画面や拡大率の高い画面で、グリッドの端の項目とボタンが切れる問題を直しました。画面に収まる列数で表示します。
- ウィンドウ一覧をドックと同じリキッドグラスにしました。後ろが透けて見え、縁の反射がマウスに追従します。Windows の「透明効果」がオンなら後ろがぼけます（軽量モードを除く）。
- 設定の「起動中」で、一覧の色と不透明度を変えられます。文字の色と縁取りは、選んだ色と不透明度に合わせて読みやすく変わります。
- サムネイルやアイコンとタイトルが重ならず、長いタイトルでも「最小化」などの状態が見えます。使用中、選択中、ホバー中を見分けられます。
- ページ番号は2ページ以上あるときだけ表示します。開いているウィンドウがないときはその旨を表示します。
- 描画を見直し、ドックを動かしている間の CPU 使用を減らしました。見た目は変わりません。「起動中」の機能を使うドックにショートカットが多くても、設定を変えたときに表示が止まりません。
- 細工された Web ページがアイコンの取得を長時間続けさせられないように、調べるアイコンの数とアドレスの長さに上限を設けました。
- 起動後に Windows が読み込む DLL も、exe と同じフォルダからは読み込まなくなりました。`PATH` でしか見つからない DLL を必要とするシェル拡張は、GoliDeck 内では動きません。
- `conhost`・`rundll32`・`regsvr32`・`wscript`・`cscript` を登録した項目には、ドロップしたファイルを渡さなくなりました。`cmd` や PowerShell と同じ扱いです。
- ショートカットが別のコンピューター上のアイコンを指定していても、読みに行かないようにしました。

Folder stacks have a new List view with optional date and size columns. Each stack has its own sort order, folders-first switch, file/folder filter and extension filter. Press Ctrl+F in an open stack to search the folder on screen by name. Subfolders can open inside the stack with Back, breadcrumbs and Open Folder; the default is still to open them in Explorer. Sorting and searching now cover the whole folder instead of the first 150 names, and Show More continues the list. Folders and icons are read in the background, so large or slow folders no longer hold up the dock. On narrow or strongly scaled screens the grid now uses only as many columns as fit; before, entries and buttons at its edge were cut off. Existing stacks look and behave as before.

The window list now uses the dock's liquid glass: what is behind it shows through, and a reflection follows the pointer. With Windows transparency effects on, the background is blurred, except in Lightweight Mode. Its color and opacity can be changed on the Running tab, and the text color and outline adjust to stay readable. Titles no longer overlap thumbnails or icons, states such as Minimized stay visible next to long titles, and the active, selected and hovered windows are easy to tell apart. Page numbers appear only when there is more than one page, and an empty list says so.

Drawing uses less CPU while the dock moves and looks the same, and changing settings no longer holds up a dock that uses the Running features with many shortcuts. A crafted web page can no longer keep the icon download busy: the number of icons and the length of their addresses are limited. DLLs that Windows loads after startup no longer come from the folder of the exe either; shell extensions that need a DLL found only through `PATH` do not work inside GoliDeck. Files dropped on items for `conhost`, `rundll32`, `regsvr32`, `wscript` or `cscript` are no longer passed on, as with `cmd` and PowerShell. Icons that a shortcut places on another computer are not requested.

## v0.1.9

- フルスクリーンのとき、ドックを隠す代わりに別のモニターへ一時的に表示できます。「ドック」→「フルスクリーン」か右クリックメニューで選びます。空いているモニターがなければ隠します。初期設定は従来どおり「隠す」です。
- フォルダのスタックを開いたときに「フォルダを開く」ボタンを表示します。押すとそのフォルダをエクスプローラーで開きます。
- [#20](https://github.com/enegoli/GoliDeck/issues/20) 重なり順が「常に奥」のとき、Win+D などでデスクトップを表示している間もドックを表示できます。「ドック」→「表示・非表示」の「デスクトップの表示中も表示」でオンにします。初期設定はオフです。

While a fullscreen window covers its monitor, the dock can move to another monitor instead of hiding. Choose it under Dock → Fullscreen or in the right-click menu. With no free monitor it hides. The default is still to hide. Folder stacks have an Open Folder button that opens the folder in Explorer. In "Always on bottom" layering, the new Stay visible on Show desktop option keeps the dock in front while Windows shows the desktop. It is off by default.

## v0.1.8

- [#16](https://github.com/enegoli/GoliDeck/issues/16) 設定の「起動中」で、実行中アプリの印とウィンドウの手前表示・最小化・一覧を個別にオンにできます。初期状態はオフです。
- 登録は実行ファイルのパスまたはストアアプリ ID で照合します。引数付き項目や Web ページは対象にしません。最小化グループは設定に保存しません。
- 通常の `.lnk` と Web の `.url` はリンク先と起動条件を直接登録します。特殊なリンクは管理コピーまたは元参照を使います。「全般」で方式の選択と、プレビュー・バックアップ付きの一括変換ができます。既存の登録は自動変更しません。

The Running tab can show indicators and activate, minimize, or list windows. Both stay off until enabled. Matching uses the executable path or Store app ID, not arguments or web pages. Minimized groups are not saved in the configuration. Regular `.lnk` destinations and launch options are saved at registration, and web `.url` files become page items. Existing items are unchanged on upgrade.

## v0.1.7

- 「アイテム」→「見た目」でアイコン画像と背景を別々に設定できるようになりました。画像の色だけ変えて背景を共通にしたり、背景だけを変えたりできます。
- 従来の個別設定は両方オンで引き継ぎます。オフにした側は「アイコン」タブの共通設定に合わせて更新されます。
- ドックとアイコンのガラスの縁での屈折と、設定画面のガラス越しに見える背景の位置合わせを改善しました。

Under Items → Appearance, customize the icon image and background independently. Keep a shared background and recolor individual icons, or override just the background. Existing overrides keep both switches on. This release also refines glass refraction along dock and icon edges and improves backdrop alignment in Settings.

## [v0.1.6](https://github.com/enegoli/GoliDeck/releases/tag/v0.1.6)

- [#11](https://github.com/enegoli/GoliDeck/issues/11) RocketDock スキンの区切り線がホバー時に横に引き伸ばされる不具合を修正しました。
- [#12](https://github.com/enegoli/GoliDeck/issues/12) 設定画面のリンク先・作業フォルダ・アイコンのパスと記入例で、バックスラッシュが円記号に見える問題を修正しました。保存済みのパスは変わりません。
- [#13](https://github.com/enegoli/GoliDeck/issues/13) ホイール操作の初動と端での自動スクロールを滑らかにし、マウスを止めるとクリック演出が途中で止まる不具合を修正しました。

Skin separators keep their width during magnification. Settings displays backslashes correctly in item paths and examples without changing saved values. Wheel scrolling starts more smoothly, including during edge scrolling and dragging, and click animations finish even when the pointer stays still.

## [v0.1.5](https://github.com/enegoli/GoliDeck/releases/tag/v0.1.5)

- ドックとアイコンのガラスを、透け感のある中央、細い縁、マウスに追従する反射で統一しました。
- 「ドック → 背景」と「アイコン → 共通の見た目」にリアルタイム屈折を追加しました。どちらも既定はオフで、ドック上のアイコンには個別設定も使えます。Windows 10 バージョン 2004 以降に対応し、軽量モードでは停止します。
- 屈折中は対象範囲をメモリ上で処理し、保存・送信はしません。CPU 負荷が増え、対応するスクリーンショットや画面共有にはドックが写りません。

GoliDeck 0.1.5 unifies the dock and icon glass effects. Live refraction is optional, off by default and configurable separately for the dock and individual dock icons. It processes the dock area in memory without saving or transmitting it. While active, it uses more CPU and omits the dock from supported screenshots and screen sharing.

## [v0.1.4](https://github.com/enegoli/GoliDeck/releases/tag/v0.1.4)

[v0.1.3](https://github.com/enegoli/GoliDeck/releases/tag/v0.1.3) からの主な変更です。

- [PR #8](https://github.com/enegoli/GoliDeck/pull/8) の自動履歴・手動退避・登録取り消しを拡張。全般タブで直前・保留・日次履歴を比較して復元可能に。復元、競合上書き、取り込みで確認中の変更を検出。退避を一時ファイルで同期し、完了後に番号付きで確定。
- ドックの登録操作を最大16件、推定約1 MiBまで取り消し・やり直し可能に。メニューと再描画前の古い項目位置を無効化。実ファイルは対象外。
- ドック内のアイテムをグループへ移動できなかった場合に、空き枠が縮むアニメーションを表示しないよう修正。
- アイテムをドック外へドラッグして削除したとき、端にアイコンやラベルの一部が残る不具合を修正。
- 限定的な App Paths 参考表示と、共有前に確認できる診断情報を設定画面に追加。自動修復・送信なし。
- 開発用 PowerShell に[新規フォルダへの設定・素材の移行、長時間 CSV 集計、検証手順](docs/operations.ja.md)を追加。
- 強制終了と復旧、読み取り専用、世代の競合を回帰試験へ追加。配布用インストーラーのステージ分離と照合を追加。終了要求後も設定画面やドックが残る場合は更新・アンインストールを続行しない。

GoliDeck 0.1.4 adds selectable recovery, staged backups, conflict rechecks, bounded multi-step registration undo/redo, optional link hints and diagnostic preview. Dragging an item off the dock no longer leaves fragments of icons or labels at the edge. The source tree includes offline profile transfer, soak summaries, interrupted-writer tests and an isolated installer build check. See the [English README](README.md).

## [v0.1.3](https://github.com/enegoli/GoliDeck/releases/tag/v0.1.3)

設定修復後の保護、区分別の保存競合対策、Web タイトル再取得、ドロップ拒否時の警告。
