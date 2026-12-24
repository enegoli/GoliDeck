# GoliDeck

## 未リリース / Unreleased

## v0.1.10

- ウィンドウ一覧をドックと同じリキッドグラスにしました。後ろが透けて見え、縁の反射がマウスに追従します。Windows の「透明効果」がオンなら後ろがぼけます（軽量モードを除く）。
- 設定の「起動中」で、一覧の色と不透明度を変えられます。文字の色と縁取りは、選んだ色と不透明度に合わせて読みやすく変わります。
- サムネイルやアイコンとタイトルが重ならず、長いタイトルでも「最小化」などの状態が見えます。使用中、選択中、ホバー中を見分けられます。
- ページ番号は2ページ以上あるときだけ表示します。開いているウィンドウがないときはその旨を表示します。

The window list now uses the dock's liquid glass: what is behind it shows through, and a reflection follows the pointer. With Windows transparency effects on, the background is blurred, except in Lightweight Mode. Its color and opacity can be changed on the Running tab, and the text color and outline adjust to stay readable. Titles no longer overlap thumbnails or icons, states such as Minimized stay visible next to long titles, and the active, selected and hovered windows are easy to tell apart. Page numbers appear only when there is more than one page, and an empty list says so.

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
