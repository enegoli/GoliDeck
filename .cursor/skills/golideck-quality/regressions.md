# GoliDeck 回帰シナリオ

各項目で「自動」は既定テストの代表例。「実機」は必要なときに別途確認する操作。自動テストの成功から実機の結果を推定しない。

実機では新しい一時フォルダに検証対象の EXE、空の `portable`、合成した `config.toml` を用意する。通常の常駐ドックと干渉しうる操作には専用の Windows ユーザーか VM を使う。利用中のプロセスを終了しない。ファイル操作はダミーファイルに限定し、検証前後の内容を比較する。

## 設定の破損と復旧

- 自動：`pending_defaults_cannot_replace_a_repair_until_explicitly_resolved`、`import_preserves_existing_bytes_and_aborts_if_unreadable`、`failed_atomic_replace_preserves_bytes_and_allows_retry`。読み取りを許可して置換だけを禁止し、書き込み失敗後の元データ、一時ファイルの後始末、解除後の再保存を確認する。
- 実機：空または読めない設定で起動し、未保存の変更がある状態で別の正常な設定に修復する。再試行しても修復後のバイト列が変化しないこと。読み込みを選ぶと修復内容を反映し、明示的な上書きでは直前の内容を退避する。既存の `.bad`・`.bak` を置換しない。
- 関連：[修復後の上書き](https://github.com/enegoli/GoliDeck/issues/2)。

## ドックと設定画面の同時保存

- 自動：`simultaneous_dock_and_settings_saves_keep_both_edits`、`same_section_conflict_preserves_disk_and_requires_backup_for_replacement`、`late_web_title_cannot_overwrite_a_manual_rename_from_settings`。
- `disjoint_edits_commute_and_repeated_saves_are_idempotent` は全区分の分担パターンで順序と再適用を検証する。設定区分を増やす場合は編集リストも更新する。異なる値で同一区分を書き換えた場合の競合は別テストで扱う。
- 実機：アイコンサイズをプレビュー中にドックの並び順を変更する。保存・再起動後も両方残ること。同じ区分の競合では無断上書きせず、変更を取り消すか利用者に選択を求めること。
- 関連：[保存競合](https://github.com/enegoli/GoliDeck/issues/3)。

## Web ページ情報

- 自動：`favicon_success_after_timeout_retries_only_the_title_after_a_day`、`legacy_icon_cache_does_not_block_titles_or_share_title_failures`。時計の代わりに一時キャッシュの時刻を変え、通信はテスト用の応答で置き換える。
- ページ失敗・アイコン成功後、同じ URL はすぐに繰り返さず、24 時間後は不足するタイトルだけを取り直す。同一ホストの別ページ、手動取得、手入力済みの名前を区別する。
- 実機：常駐中の再取得と設定画面を閉じて開き直した後の表示が対象。自動テストだけではタイマーや画面反映を確認できない。
- 関連：[タイトル再取得](https://github.com/enegoli/GoliDeck/issues/4)。

## 起動とドロップ

- 自動：`rejected_drops_warn_but_ordinary_clicks_do_not`、`missing_stack_folder_is_not_a_drop_target`、`drag_over_does_not_probe_links_or_stacks`、`extracts_apps_folder_aumid_for_activation`。
- 実機：非対応のショートカットと消えたフォルダのスタックにダミーファイルをドロップする。拒否理由が見え、成功演出が出ず、ファイルの場所と内容が変わらないこと。通常クリックとは別に判定する。ストアアプリはアイコン表示と起動の両方を確認する。
- 関連：[ドロップ時の通知](https://github.com/enegoli/GoliDeck/issues/5)。

## ラベルとアイコン

- 自動：`label_mode_preserves_old_settings_and_round_trips` と `-RenderSmoke`。上下左右で静止時の「ホバー時のみ」と「常に非表示」が同じ、「常に表示」は異なること。ホバー中の「ホバー時のみ」と「常に非表示」は異なること。
- 実機：長い日本語・英語名、複数アイコン、拡大とスクロールで重なりや見切れを確認する。ライブラリ変更時は検索、選択、保存、再起動後の再表示、取得失敗時の既存アイコン維持を確認する。

## Windows 連携と反復動作

- `-Deep` は WIC の画像サイズ判定、メッセージ専用ウィンドウのプレビュー確認、WinHTTP の送信前設定、日本語デコードの4件だけを `live-os-tests` から実行する。実際の DNS・プロキシ・回線障害は再現しない。
- `scripts/settings-soak.ps1` は一時ポータブル版の設定画面を同じプロセスで繰り返しリサイズする。毎周、スクロール位置が50ポイント以上下がり、先頭に戻ることを画面の内部状態で検証する。2周の準備後と終了前のプライベートメモリ・ハンドル数、画像の幅、設定ファイルの不変性、正常終了を確認する。長時間試験には `-Cycles 1800` を指定する。短時間の成功から、常駐ドックの長期安定性やリークの有無を断定しない。
