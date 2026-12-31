# GoliDeck 回帰シナリオ

各項目で「自動」は既定テストの代表例。「実機」は必要なときに別途確認する操作。自動テストの成功から実機の結果を推定しない。

実機では新しい一時フォルダに検証対象の EXE、空の `portable`、合成した `config.toml` を用意する。通常の常駐ドックと干渉しうる操作には専用の Windows ユーザーか VM を使う。利用中のプロセスを終了しない。ファイル操作はダミーファイルに限定し、検証前後の内容を比較する。

## 設定の破損と復旧

- 自動：`import_restores_the_immediate_predecessor_after_restart`、`import_keeps_history_on_failure_and_excludes_invalid_originals`。設定 A → 通常保存 B → 取り込み C → 同じ C の再取り込みの後、再起動して B の原文に復元できること。置換失敗や不正 TOML は正常な直前履歴を上書きしないこと。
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

- `only_committed_registrations_acknowledge_the_drop_and_animate` は登録結果と通知・演出の対応を確認する。実機では隔離した設定の `config.toml.previous` に履歴ではないダミーファイルを置き、登録の保存を失敗させる。ドックの隙間とグループへドロップして、警告が出て成功演出や登録が残らず、元データが変わらないこと。ダミーを退避して再試行し、成功時だけ登録されること。
- 自動：`rejected_drops_warn_but_ordinary_clicks_do_not`、`missing_stack_folder_is_not_a_drop_target`、`drag_over_does_not_probe_links_or_stacks`、`extracts_apps_folder_aumid_for_activation`。
- 実機：非対応のショートカットと消えたフォルダのスタックにダミーファイルをドロップする。拒否理由が見え、成功演出が出ず、ファイルの場所と内容が変わらないこと。通常クリックとは別に判定する。ストアアプリはアイコン表示と起動の両方を確認する。
- 関連：[ドロップ時の通知](https://github.com/enegoli/GoliDeck/issues/5)。

## ショートカットキーのアイテム

- 自動：`chords_press_modifiers_first_and_hold_up_to_eight_keys`、`chords_reject_what_is_not_a_key`、`every_pressed_key_is_released_again`、`signs_follow_the_keyboard_layout`、`navigation_keys_are_not_those_of_the_keypad`。途中で Windows に拒否されても、押したキーは必ず離すこと。
- 明示指定（デスクトップにキーを送るので `-Deep` には含めない）：`another_program_gets_six_keys_at_once_and_none_stays_down`。
- 実機：メモ帳などを手前にして、ドックとグループの両方から登録したキーを押す。どちらも元のウィンドウに届くこと。Shift や Ctrl を押したままクリックしたときは、離すまで待ってから送ること。PowerToys の Color Picker（`Win+Shift+C`）が開き、スタートメニューが開かないこと。

## デッキ

- 自動：`older_files_are_one_deck_and_stay_as_they_are`、`sharing_an_item_and_taking_it_back_keeps_one_of_it`、`copies_are_independent_and_shared_items_are_not_copied`、`a_removed_deck_takes_its_items_but_not_the_widgets_that_go_there`、`after_the_shown_deck_is_gone_comes_the_next_or_else_the_previous_one`、`broken_references_lose_no_item`。旧設定は1つのデッキとして同じ並びで表示し、開いただけで書き換えないこと。参照先のないデッキ ID のアイテムを失わないこと。
- 自動：`decks_of_two_windows_stay_complete`、`a_removed_deck_comes_back_as_it_was`、`a_removed_deck_comes_back_after_other_edits_too`、`files_are_dropped_into_the_edited_deck`。ドックと設定画面が別のデッキを同時に編集しても両方残り、消えたデッキへアイテムを入れる保存は競合にすること。削除の取り消しで、行き先を失ったウィジェットも元の行き先に戻ること。
- 自動（`-RenderSmoke`）：`decks_take_turns_without_touching_the_configuration`、`dragging_stays_within_the_part_of_the_item`、`each_deck_remembers_where_it_was_scrolled_to`、`a_change_lets_go_of_the_pressed_button_and_open_stack`。切り替えで設定と編集履歴を変えず、表示していないデッキのアイコンを保持しないこと。
- 自動（`-RenderSmoke`）：`every_motion_joins_both_resting_docks_without_a_trace`、`motions_join_docks_that_scroll`、`motions_join_decks_of_different_lengths`、`motions_join_magnified_icons_labels_and_bare_docks`、`quick_changes_go_to_the_latest_deck`、`nothing_moves_where_it_is_not_wanted_or_seen`、`moving_items_take_no_input`。4辺と全モーションで、最初と最後のコマが静止時の絵と一致し、画素が残らないこと。1024×768 の画面でも通ること。
- 実機：隔離した設定で2デッキを作り、Shift+ホイール、右クリック、ショートカットキー、ウィジェットで切り替える。連打すると最後の行き先で止まること。自動で隠す設定、別のモニター、背景なし、スキン、軽量モード、Windows の「アニメーション効果」のオン・オフでも確認する。割り当て済みのキーを設定すると、設定画面に理由が出て、元の機能が動き続けること。
- 実機：100回以上切り替え、ハンドル・GDI・USER オブジェクト数が増え続けず、止まった後の CPU 使用が 0% に戻ること。

## ウィジェット

- 自動：`power_is_not_on_the_list`（電源・ロック・サインアウトの操作を持たないこと）、`every_action_has_its_own_name_and_survives_restart`、`unknown_or_broken_widgets_do_nothing_and_cost_nothing_else`、`every_widget_has_one_fixed_operation`、`no_window_means_no_operation`、`the_volume_stays_between_0_and_100`、`a_device_that_is_unplugged_is_replaced_or_reported`。
- 自動（`-RenderSmoke`）：`a_click_runs_a_widget_once_and_nothing_else_does`、`a_deck_change_never_hands_a_click_on`、`a_widget_that_cannot_work_says_why`、`late_results_find_their_item_or_nobody`。OS の操作は差し替え、実際の音量やウィンドウは変えないこと。
- 自動（操作パネルと値）：`a_dragged_slider_leaves_only_its_last_value`（つまみを速く動かしても命令がたまらないこと）、`topics_are_watched_only_for_widgets_that_need_them`（置いていないウィジェットの監視と通信を始めないこと）、`only_the_position_of_the_city_is_sent`、`a_failed_request_does_not_take_a_fresh_forecast_away`、`a_broken_file_is_never_replaced`（読めない `notes.toml` を上書きしないこと）、`a_second_click_brings_back_what_was_there`、`everything_can_be_read_on_its_ground`（背後をぼかせないときも文字を読めること）。
- 自動（見た目）：`only_own_pictures_replace_the_tile_and_upright_docks_have_square_ones`（個別の背景ではアイコンに戻らず、独自のアイコン画像だけが置き換えること）、`the_common_tile_is_clear_glass_that_can_be_adjusted`、`clear_tiles_can_be_read_over_black_and_white_windows`、`ground_and_text_of_a_widget_are_set_apart`、`the_search_opens_the_part_with_the_setting`。
- 自動（`-RenderSmoke`）：`a_background_of_its_own_changes_neither_size_nor_content_of_a_widget`、`a_change_of_the_look_reaches_the_dock_and_the_open_panel`。
- 実機（見た目）：「ウィジェット」タブだけで全体と個別の見た目を変えられること。最上段の見本がドックの表示と一致し、幅 720〜1500 px でどの画面にも片側だけの長い余白がないこと。「背後をぼかして屈折」は初期状態でオフのままで、画面写真に写らないため目視で確認する。
- 自動（`-RenderSmoke`）：`dock::panel::offscreen_tests` の8件。`the_volume_is_changed_on_the_dock_and_nothing_else_opens` は、音量の操作で Windows の画面を開かないこと。
- 明示指定（読み取りだけ。`-Deep` には含めない）：`the_default_devices_answer`、`the_media_manager_answers`、`src/live` の `live_tests`（音・画面・無線・性能カウンター・再生中の曲）。`the_weather_service_answers` は Open-Meteo へ1回だけ問い合わせる。Open-Meteo の deflate 応答は WinHTTP で読めず E_ABORT になるため、`net.rs` では gzip だけを要求する。
- 実機（パネル）：値の変更は元に戻してから終える。つまみのドラッグ、ホイール、ミュート、再生デバイスの一覧、Esc・再クリック・外側クリックで閉じること、メモの入力と再起動後の復元を確認する。ダークモードは2回押して元の組み合わせに戻り、パネルが開いたままであること。Windows の「透明効果」のオンとオフの両方で文字を読めること。Claude などのストア版アプリから起動した検証用ドックでは HKCU への書き込みがそのアプリの中だけに残ることがあるため、設定の確認は通常のターミナルから行う。
- 実機：メモ帳などを手前にして、最小化・最大化・固定・左右スナップを押す。ドックではなくそのウィンドウが動き、別のモニターではそのモニターの中で動くこと。音量は変更前の値に戻してから終える。

## ラベルとアイコン

- 自動：`label_mode_preserves_old_settings_and_round_trips` と `-RenderSmoke`。上下左右で静止時の「ホバー時のみ」と「常に非表示」が同じ、「常に表示」は異なること。ホバー中の「ホバー時のみ」と「常に非表示」は異なること。
- 実機：長い日本語・英語名、複数アイコン、拡大とスクロールで重なりや見切れを確認する。ライブラリ変更時は検索、選択、保存、再起動後の再表示、取得失敗時の既存アイコン維持を確認する。
- 自動（`-Deep`）：`a_program_with_only_small_icons_fills_its_slot`。48 px のアイコンしかない `dxdiag.exe` が枠なしでスロットいっぱいに表示され、アイコンのない `where.exe` には汎用のアイコンが出ること。
- 関連：[小さいアイコンの枠](https://github.com/enegoli/GoliDeck/issues/23)。

## Windows 連携と反復動作

- 画面外削除・グループ移動のドラッグ中に DPI や画面構成を変更する。再配置前の 300 ms 以内と再配置後の両方でマウスを離し、元の登録と順序が残り、次の操作ができること。表示位置を変えない配色のみの設定プレビューではドラッグを維持すること。
- `-Deep` は x86・ARM64 の合成ヘッダーを拒否し、検証用 ZIP 作成後に作業フォルダが残っていないことを確認する。`dock-soak.ps1 -TestTiming` で採取枠の欠落と終端の遅延を合成し、`settings-soak.ps1 -Cycles 30 -CheckSampler` で実際の 3 秒・4 行の出力も確認できる。実機の連続稼働とは区別する。
- 隔離した設定にグループと登録を追加し、ドックでロックする。通常の右クリックではドック・グループからの削除、グループからドックへの移動、Undo/Redo は無効、設定は有効。Ctrl を押して右クリックし開いた後に離すと登録変更できる。ロックなしでメニューを開き、別の設定画面でロックが反映されてから削除を選んでも登録が残ること。実ファイルの操作は行わない。
- `-Deep` は COM の多重初期化・失敗時の解放、合成フォルダの監視再登録、WIC の画像サイズ判定、メッセージ専用ウィンドウのプレビュー確認、WinHTTP の送信前設定、日本語デコードの6件だけを `live-os-tests` から実行する。実際の DNS・プロキシ・回線障害は再現しない。
- 実機ではドライブを切断・再接続し、スタックを開き直す。以降の追加・削除が反映され、繰り返しても監視ハンドルが増え続けないこと。Windows のアプリ配色を変更した際は、自動テーマだけが背景・グループの縮小画像・ポップアップまで切り替わり、固定の明暗設定は維持されること。
- 自動：`a_slow_recycle_bin_never_holds_up_the_dock`、`a_long_answer_is_followed_by_a_longer_rest`、`-Deep` の `the_icon_follows_the_answer`。ごみ箱の照会が終わらなくてもドックは待たず、照会は同時に1つだけで、遅い照会の後は間隔が広がること。答えが変わったときだけ、ごみ箱のアイコンだけを作り直すこと。
- 実機：照会に 500 ms かかるように一時的に変えた検証用ビルドで、ごみ箱を置いたドックを表示し、`WM_NULL` への応答時間を 20 秒測る。2 秒ごとの停止がないこと。利用者のごみ箱の中身は変えない。関連：[表示中の引っかかり](https://github.com/enegoli/GoliDeck/issues/33)。
- 自動（`-RenderSmoke`）：`an_idle_dock_frees_its_picture_and_draws_the_same_again`。3 秒以上変化のないドックが描画用の画像を解放し、次の描画では4辺とも解放前と同じ絵になり、古い画素が残らないこと。
- 実機：ドックに触れずに 6 秒ほど待っても表示が変わらず、マウスを乗せるとすぐ拡大し、離すと元の絵に戻ること。自動で隠す設定でも、隠れて 6 秒後に再表示して同じ絵になること。
- `scripts/settings-soak.ps1` は一時ポータブル版の設定画面を同じプロセスで繰り返しリサイズする。毎周、スクロール位置が50ポイント以上下がり、先頭に戻ることを画面の内部状態で検証する。2周の準備後と終了前のプライベートメモリ・ハンドル数、画像の幅、設定ファイルの不変性、正常終了を確認する。長時間試験には `-Cycles 1800` を指定する。短時間の成功から、常駐ドックの長期安定性やリークの有無を断定しない。

## フルスクリーン

- 自動：`moving_on_fullscreen_is_opt_in_and_survives_restart`、`refuge_prefers_the_chosen_then_the_current_then_the_primary_monitor`、`refuge_needs_a_monitor_the_fullscreen_window_does_not_span`。旧設定の「隠す」「何もしない」を保ち、移動先は選択、現在地、主画面の順で空いている画面に限ること。
- 実機（モニター2台以上）：「別のモニターに表示」で、ドックの画面にボーダレスの全画面ウィンドウを出すと別の画面へ移り、閉じると戻ること。両方を覆うと隠れ、片方を閉じると空いた画面に出ること。その間 `config.toml` が変わらず、「隠す」「そのまま表示」の動作も維持されること。

## 「デスクトップの表示」

- 自動：`staying_visible_on_show_desktop_is_opt_in_and_survives_restart`。
- 実機：重なり順「常に奥」でオプションをオンにし、通常のウィンドウを開いて Win+D を押す。ドックが手前に出て、もう一度押すか新しいウィンドウを開くと、そのウィンドウより奥に戻ること。壁紙をクリックしただけでは手前に出ないこと。オフのときは従来どおり隠れること。デスクトップが前面のとき COM の `ToggleDesktop` は効かないことがあるので、キー入力で確かめる。
- 関連：[デスクトップの表示](https://github.com/enegoli/GoliDeck/issues/20)。

## スタックの「フォルダを開く」

- 自動（`-RenderSmoke`）：`folder_button_is_reachable_in_every_view_and_on_every_edge`。画面の4辺、自動・ファン・グリッド、空・少数・多数・存在しないフォルダの組み合わせで、ボタンがウィンドウ内にあり、項目やメッセージと重ならないこと。グループには表示しないこと。
- 実機：ボタンを押すと、そのフォルダがエクスプローラーで1つだけ開き、ポップアップが閉じること。

## フォルダスタックの並べ替え・検索・階層移動

- 自動：`the_newest_file_beyond_the_first_page_comes_first_and_is_found`、`pages_lose_and_repeat_nothing`（0・1・9・10・11・149・150・151 件）、`going_back_restores_selection_scroll_pages_and_search`、`only_the_awaited_result_counts`、`only_wanted_results_arrive_and_threads_stay_bounded`、`confirming_a_conversion_never_opens_or_closes_anything`、`folder_options_are_per_stack_and_old_files_stay_as_they_are`、`groups_keep_their_manual_order`。
- 自動（`-RenderSmoke`）：`subfolders_open_in_place_and_the_registered_folder_stays_the_drop_target`、`popups_stay_inside_a_narrow_screen`（幅 500 の画面、拡大率 100% と 200%）、`a_click_never_reaches_an_entry_that_moved_under_the_pointer`、`only_visible_entries_hold_icons_and_long_names_keep_their_end`。4辺と4種類の表示で、ボタン・検索欄・項目が重ならず、押した項目だけが対象になり、全件に到達できること。
- 実機：日本語 IME で変換中の Enter と Esc がファイルを起動せず、検索も閉じないこと。確定後の Enter で開き、Esc は検索解除、もう一度で閉じること。
- 実機：遅い共有や切断したドライブのスタックを開き、読み込み中にドックの操作と Esc が効くこと。再接続後の再試行で表示が戻り、古い一覧が混ざらないこと。OneDrive のオンライン専用ファイルは、表示と検索だけでは属性が変わらないこと。
- 実機：自動で隠す設定で検索や階層移動をしている間、ドックが隠れてもポップアップが閉じないこと。ポップアップ上のホイールでドックがスクロールしないこと。

## ウィンドウ一覧

- 自動：`titles_buttons_and_images_never_overlap`、`text_stays_readable_over_white_and_black_windows`。5種類の表示でタイトル・ボタン・画像が重ならず、どの色と不透明度でも、白と黒のウィンドウの上で文字と縁取りのコントラスト比が 4.5 以上あること。不透明度 0% でもクリックが後ろへ抜けないこと。
- 自動（`-RenderSmoke`）：`the_shadow_does_not_count_as_entering_or_leaving_the_list`。影の上のマウスを一覧の中とみなさないこと。みなすと、ホバーで開いた一覧がすぐ閉じる。
- 実機：Windows の「透明効果」のオンとオフ、軽量モードで一覧を開く。オンでは後ろがぼけ、オフと軽量モードではぼけずに透けること。どの条件でもサムネイルが枠内に出て、閉じたときにぼかしだけが残らないこと。

## 長期運用の受け入れ確認（実機・隔離環境）

- 保存順は「排他 → 最新 TOML と区分別統合 → 同値なら終了 → 必要な退避・日次履歴・`.pending` → 本体一時ファイルの同期 → ディスク内容再照合 → 置換 → `.previous` へ確定」。復元の確認中は排他せず、確定時に元ファイルと履歴を再照合する。外部エディターはロックに参加しないので、最後の照合と置換の間まで完全排他とはみなさない。
- 別々の合成設定 A、B、C を順に保存し、C の保存中に検証用 VM でのみプロセスを強制終了する。本体が完全な B または C で、`.pending` または `.previous` から直前の有効な内容を回収できること。容量不足・書込禁止のポータブル先でも既存の本体と復旧元を残す。構文不正、空、非 UTF-8、欠損、未知キー、旧形式、壊れた直近履歴を個別に試す。復元確認中に本体または候補を入れ替えたら中止し、新しい内容を上書きしないこと。
- 登録の削除、グループごとの削除、子の削除・移動、複数追加、並べ替えで元に戻す・やり直すを試す。順序と子の設定が再起動後も一致し、実ファイルは変化しないこと。最後の 1 件の削除後も操作できるか確認する。ドラッグ中に Esc、メニュー中に別プロセスで一覧を変更した場合は古い位置の項目を操作しないこと。
- EXE、LNK、URL、Store アプリ、PWA、Unicode のファイル・フォルダを用意。パス確認で何も起動せず、取り外したドライブの登録が保持されること。再接続後は従来の引数・作業フォルダで起動すること。数千件のフォルダ、低速共有、アクセス拒否、OneDrive のオンライン専用ファイルで、プレビューと開閉だけでオフライン属性が変わらないことを確認する。
- Windows 10/11 の検証ユーザーで通常版とポータブル版を別々に確認。混在 DPI、4K・縦置き・ウルトラワイド、高リフレッシュレート、主画面切り替え・抜き差し・回転、ロック、スリープ・休止、RDP、Explorer 再起動、タスクバー変更、全画面切り替えの前後で、作業領域・表示位置・描画・ヒット判定・自動非表示が戻り、登録が変化しないこと。
- `scripts/dock-soak.ps1 -ProcessId <検証用ドックPID> -Hours 24 -OutputPath .\run24.csv` を 72、168 時間でも新規ファイル名で繰り返す。設定画面やスタックの反復開閉、フォルダ更新、表示切替、ホバー・スクロールの時刻と回数を別途記録。各負荷の前後で同じ静止時間を取り、CSV の欠測、終了コード、最終行 `final=1`、資源の単調増加、CPU 時間の傾き、動作応答を確認。スリープ試験とは分離する。比較は同じ OS、DPI、画面、合成設定、ビルド条件で行い、タスクマネージャーと WPR で Private Working Set、GPU、ディスク I/O、起動から初回表示までの時間、ウェイクアップ、フレーム間隔も記録する。
- インストーラーは VM スナップショット上で通常・サイレントの新規導入、更新、旧版への切り戻し、削除、両配布形式間の手動移行を試す。削除の明示同意なしに設定・履歴・独自画像が消えないこと、同梱 exe が検証済み SHA-256 と一致すること。署名・来歴は別判定。
