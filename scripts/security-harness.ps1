<#
.SYNOPSIS
    GoliDeck regression, lint and release verification. Run from Windows x64.
.PARAMETER Quick
    Run locked workspace tests, required regression checks and strict Clippy only.
.PARAMETER RenderSmoke
    Also run the audited executable's offscreen rendering checks in a portable fixture.
.PARAMETER Deep
    Include rendering, selected offline Windows integration tests and a fresh portable ZIP.
#>
[CmdletBinding(DefaultParameterSetName = 'Full')]
param(
    [Parameter(ParameterSetName = 'Quick')][switch]$Quick,
    [Parameter(ParameterSetName = 'Full')][switch]$RenderSmoke,
    [Parameter(ParameterSetName = 'Full')][switch]$Deep
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot

$results = @()

function Invoke-CheckedTests {
    param([string[]]$CargoArgs, [string[]]$Required)
    # A zero exit status alone also covers deleted, filtered and ignored tests.
    $lines = cargo test --locked @CargoArgs --format pretty --color never
    $code = $LASTEXITCODE
    $lines | Out-Host
    if ($code -ne 0) { throw "cargo test exited with code $code" }
    foreach ($test in $Required) {
        if ($lines -cnotcontains "test $test ... ok") {
            throw "Required test did not pass: $test"
        }
    }
    Write-Host "Confirmed $($Required.Count) required test(s)."
}

function Invoke-Step {
    param(
        [string]$Name,
        [scriptblock]$Action
    )
    Write-Host ""
    Write-Host "=== [$Name] ===" -ForegroundColor Cyan
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    try {
        & $Action
        if ($LASTEXITCODE -ne 0) {
            throw "Command exited with code $LASTEXITCODE"
        }
        $sw.Stop()
        Write-Host "PASS: $Name ($([Math]::Round($sw.Elapsed.TotalSeconds, 2))s)" -ForegroundColor Green
        $script:results += [PSCustomObject]@{ Step = $Name; Status = "PASS"; Seconds = [Math]::Round($sw.Elapsed.TotalSeconds, 2) }
    } catch {
        $sw.Stop()
        Write-Host "FAIL: $Name - $_" -ForegroundColor Red
        $script:results += [PSCustomObject]@{ Step = $Name; Status = "FAIL"; Seconds = [Math]::Round($sw.Elapsed.TotalSeconds, 2) }
        throw
    }
}

try {
    $iatTest = 'release_binary_iat_matches_allowlist'
    Invoke-Step "Workspace tests + required regressions" {
        # The workspace includes core. Never audit a leftover release exe before building.
        Invoke-CheckedTests -CargoArgs @('--workspace', '--', '--skip', $iatTest) -Required @(
            'core_crate_forbids_unsafe_and_win32_deps'
            'default_tests_forbid_live_os_probing'
            'workspace_forbids_high_av_risk_and_dangerous_apis'
            'core_test_binary_iat_has_no_high_risk_win32_apis'
            'huge_finite_coordinates_do_not_panic'
            'hostile_pages_cannot_multiply_icon_addresses'
            'log_lines_cannot_be_split_or_reordered_by_unicode'
            'fs_util::tests::interrupted_publish_keeps_external_edit_and_cleans_up'
            'fs_util::tests::staged_backup_handles_full_disk_and_concurrent_creation'
            'config::tests::confirmed_overwrite_rejects_later_edits_or_deletion'
            'config::tests::readonly_save_and_restore_leave_original_and_retryable_history'
            'config::tests::no_op_keeps_original_bytes_and_real_edits_preserve_history'
            'config::tests::history_failure_prevents_overwrite'
            'config::tests::writer_timeout_keeps_history_and_allows_retry'
            'config::tests::failed_second_save_keeps_previous_history'
            'config::tests::another_writers_deletion_does_not_create_an_undo'
            'config::history::tests::interrupted_rotation_recovers_pending_and_keeps_manual_backup'
            'config::history::tests::daily_rotation_skips_duplicates_and_recovers_after_restart'
            'config::history::tests::restore_rechecks_both_files_and_preserves_invalid_bytes'
            'config::history::tests::selected_daily_restores_exact_bytes_and_protects_current_settings'
            'config::history::tests::daily_restore_supersedes_an_unrelated_pending_generation'
            'config::history::tests::disabling_history_skips_rotation_but_allows_explicit_backups'
            'settings::diagnostics::tests::private_fields_do_not_change_diagnostic_output'
            'config::history::tests::damaged_daily_is_repaired_without_rotating_good_daily_twice'
            'config::history::tests::restore_rejects_changed_snapshot_header_even_with_identical_payload'
            'settings::history::tests::history_dates_use_utc_including_leap_days'
            'settings::items::editor::tests::relocated_exe_is_only_a_hint_in_the_same_install_root'
            'settings::items::editor::tests::path_editor_keeps_backslashes_and_uses_monospace'
            'settings::pages::search::tests::search_labels_are_bilingual_and_recovery_is_discoverable'
            'config::style::tests::live_refraction_is_opt_in_and_survives_restart'
            'config::style::tests::icon_refraction_is_opt_in_and_respects_overrides'
            'config::tests::icon_overrides_follow_the_other_shared_part_after_restart'
            'config::tests::legacy_icon_style_can_return_to_shared_one_part_at_a_time'
            'dock::shapes::tests::live_icon_lens_tracks_the_desktop_and_masks_each_shape'
            'dock::glass::refraction::tests::shared_capture_keeps_the_dock_crop_and_limits_icon_reads'
            'dock::glass::refraction::tests::only_visible_glass_with_explicit_opt_in_is_sampled'
            'dock::glass::refraction::tests::sampling_stays_inside_one_monitor_and_within_budget'
            'dock::glass::refraction::tests::changing_background_bends_at_all_four_edges_and_keeps_the_center'
            'dock::undo::tests::undo_and_redo_preserve_order_groups_and_duplicate_items'
            'dock::undo::tests::replay_every_single_item_move_in_both_directions'
            'dock::undo::tests::multistep_replays_groups_duplicates_and_last_removal'
            'dock::undo::tests::failed_and_noop_edits_keep_both_directions_until_a_saved_branch'
            'dock::undo::tests::external_list_changes_invalidate_both_directions'
            'dock::undo::tests::history_evicts_oldest_by_depth_and_shared_heap_budget'
            'dock::undo::tests::oversized_group_heap_is_rejected_in_both_directions'
            'dock::undo::tests::matching_another_writers_save_does_not_advance_history'
            'dock::undo::tests::stack_filters_count_toward_the_budget'
            'dock::menu::tests::stale_menu_rejects_undo_and_redo_even_with_ctrl'
            'dock::menu::tests::item_lock_covers_removal_and_history_but_not_settings'
            'dock::frame_layout::tests::frame_layout_hit_separates_fixed_buttons_and_clipped_scroll'
            'dock::gfx::golden::drawing_stays_bit_identical'
            'dock::recycle::tests::a_slow_recycle_bin_never_holds_up_the_dock'
            'dock::recycle::tests::a_long_answer_is_followed_by_a_longer_rest'
            'dock::render::separator_tests::skin_separator_keeps_rest_width_under_bubble_zoom'
            'dock::stack::tests::bounded_folder_selection_preserves_order_and_avoids_placeholder_reads'
            'dock::stack::tests::only_visible_local_entries_reach_the_file_loader'
            'dock::stack::browse::tests::the_newest_file_beyond_the_first_page_comes_first_and_is_found'
            'dock::stack::browse::tests::pages_lose_and_repeat_nothing'
            'dock::stack::browse::tests::going_back_restores_selection_scroll_pages_and_search'
            'dock::stack::browse::tests::only_the_awaited_result_counts'
            'dock::stack::browse::tests::every_reason_for_an_empty_view_has_its_own_message'
            'dock::stack::browse::tests::files_links_and_ordinary_stacks_never_navigate'
            'dock::stack::browse::tests::groups_keep_their_manual_order'
            'dock::stack::folder::tests::listing_reports_what_it_could_not_read'
            'dock::stack::folder::tests::preview_follows_the_saved_order_and_filter_beyond_the_first_names'
            'dock::stack::jobs::tests::only_wanted_results_arrive_and_threads_stay_bounded'
            'dock::stack::keys::tests::confirming_a_conversion_never_opens_or_closes_anything'
            'settings::pages::search::tests::folder_stack_settings_are_discoverable_in_both_languages'
            'config::tests::folder_options_are_per_stack_and_old_files_stay_as_they_are'
            'stack::tests::default_order_is_the_old_one'
            'stack::tests::nothing_leads_above_the_registered_folder'
            'settings::items::editor::tests::path_check_does_not_resolve_programs_or_virtual_targets'
            'config::tests::failed_atomic_replace_preserves_bytes_and_allows_retry'
            'config::tests::disjoint_edits_commute_and_repeated_saves_are_idempotent'
            'config::tests::pending_defaults_cannot_replace_a_repair_until_explicitly_resolved'
            'config::tests::simultaneous_dock_and_settings_saves_keep_both_edits'
            'config::tests::draft_autosave_cannot_adopt_reordered_groups'
            'config::tests::item_registration_rechecks_policy_and_lock_at_commit'
            'config::tests::same_section_conflict_preserves_disk_and_requires_backup_for_replacement'
            'config::tests::dock_does_not_commit_a_preview_and_settings_keep_a_fetched_title'
            'config::tests::late_web_title_cannot_overwrite_a_manual_rename_from_settings'
            'config::tests::import_preserves_existing_bytes_and_aborts_if_unreadable'
            'config::tests::import_restores_the_immediate_predecessor_after_restart'
            'config::tests::import_keeps_history_on_failure_and_excludes_invalid_originals'
            'config::tests::old_shortcuts_are_not_converted_on_load'
            'config::tests::moving_on_fullscreen_is_opt_in_and_survives_restart'
            'config::tests::staying_visible_on_show_desktop_is_opt_in_and_survives_restart'
            'dock::fullscreen::tests::refuge_prefers_the_chosen_then_the_current_then_the_primary_monitor'
            'dock::fullscreen::tests::refuge_needs_a_monitor_the_fullscreen_window_does_not_span'
            'shortcuts::tests::direct_launch_preserves_style_arguments_and_drop_guards'
            'shortcuts::tests::selected_percent_names_are_literal_across_registration_and_restart'
            'shortcuts::tests::apps_folder_with_arguments_cannot_fall_back_to_argumentless_explorer'
            'shortcuts::storage::tests::relative_only_links_cannot_be_rebased_by_a_managed_copy'
            'settings::items::target::tests::picker_and_manual_entry_distinguish_the_same_percent_path'
            'dock::launch::tests::only_argumentless_apps_can_fall_back_after_activation_failure'
            'config::running::tests::running_is_opt_in_and_survives_restart'
            'config::tests::running_edits_merge_with_other_sections_and_survive_restart'
            'dock::running::tests::arguments_and_urls_are_never_treated_as_running_apps'
            'dock::running::tests::click_plan_keeps_launch_as_the_default_and_shift_override'
            'dock::running::tests::reused_hwnd_with_a_new_generation_is_not_the_same_live_window'
            'dock::running::tests::rescan_keeps_generation_for_the_same_live_window'
            'dock::running::tests::unfinished_scan_is_not_treated_as_a_closed_app'
            'dock::running::tests::moved_and_renamed_items_keep_their_windows_until_the_next_scan'
            'dock::running::tests::groups_and_stacks_cannot_open_a_new_window'
            'dock::running::tests::appexeclink_reads_the_package_id_and_image_path'
            'dock::running::tests::packaged_stub_lookup_ignores_an_unrelated_folder'
            'dock::render::indicator::tests::every_shape_stays_inside_the_slot_on_each_edge'
            'dock::window_list::layout::tests::pages_fit_negative_monitor_on_every_edge_and_scale'
            'dock::window_list::layout::tests::second_page_clicks_keep_the_original_row_index'
            'dock::window_list::layout::tests::titles_buttons_and_images_never_overlap'
            'dock::window_list::render::tests::text_stays_readable_over_white_and_black_windows'
            'dock::window_list::colors::tests::ink_follows_the_glass_color_not_only_the_theme'
            'shortcuts::tests::nested_links_and_conflicting_arguments_are_never_flattened'
            'shortcuts::tests::remote_link_sources_are_not_opened_but_unc_destinations_are_preserved'
            'shortcuts::tests::web_links_survive_restart_and_preview_does_not_touch_originals'
            'shortcuts::internet::tests::only_known_internet_launch_semantics_are_converted'
            'shortcuts::lnk::tests::rejects_installer_special_and_unknown_link_data'
            'shortcuts::storage::tests::matching_shortcut_bytes_do_not_discard_zone_or_other_streams'
            'shortcuts::storage::tests::shortcut_copies_survive_source_changes_and_never_replace_collisions'
            'settings::shortcut_jobs::tests::conversion_backs_up_before_saving_and_preserves_other_sections'
            'settings::shortcut_jobs::tests::stale_conversion_and_backup_failure_leave_items_untouched'
            'rdimport::tests::preserves_rocketdock_quoted_arguments'
            'rdimport::tests::relative_rocketdock_links_use_the_same_registration_policy'
            'shortcuts::lnk::tests::counted_arguments_are_never_trimmed_expanded_or_truncated'
            'shortcuts::lnk::tests::app_user_model_id_must_be_a_complete_string'
            'web::resource_tests::favicon_success_after_timeout_retries_only_the_title_after_a_day'
            'web::resource_tests::legacy_icon_cache_does_not_block_titles_or_share_title_failures'
            'web::resource_tests::slow_metadata_leaves_time_for_icons_within_the_original_deadline'
            'net::tests::connection_failures_try_distinct_pinned_addresses_in_order'
            'images::location_tests::recognizes_icons_on_other_computers'
            'ipc::tests::nested_preview_restores_the_outer_confirmation'
            'dock::dragdrop::tests::effects_follow_the_source'
            'dock::launch::tests::arguments_only_reach_checked_executables'
            'security::cmd::tests::command_hosts_cannot_receive_dropped_arguments'
            'dock::input::tests::drag_over_does_not_probe_links_or_stacks'
            'dock::input::tests::only_committed_registrations_acknowledge_the_drop_and_animate'
            'dock::launch::tests::missing_stack_folder_is_not_a_drop_target'
            'dock::launch::tests::rejected_drops_warn_but_ordinary_clicks_do_not'
            'dock::launch::tests::extracts_apps_folder_aumid_for_activation'
            'config::style::tests::label_mode_preserves_old_settings_and_round_trips'
            'hotkey::tests::chords_press_modifiers_first_and_hold_up_to_eight_keys'
            'hotkey::tests::chords_reject_what_is_not_a_key'
            'dock::send_keys::tests::every_pressed_key_is_released_again'
            'dock::send_keys::tests::signs_follow_the_keyboard_layout'
            'config::tests::key_items_survive_restart_and_stay_in_groups'
            'config::deck::tests::older_files_are_one_deck_and_stay_as_they_are'
            'config::deck::tests::items_move_within_their_part_only'
            'config::deck::tests::sharing_an_item_and_taking_it_back_keeps_one_of_it'
            'config::deck::tests::copies_are_independent_and_shared_items_are_not_copied'
            'config::deck::tests::a_removed_deck_takes_its_items_but_not_the_widgets_that_go_there'
            'config::deck::tests::after_the_shown_deck_is_gone_comes_the_next_or_else_the_previous_one'
            'config::deck::tests::broken_references_lose_no_item'
            'config::deck::tests::unknown_motions_fall_back_for_their_own_scope'
            'config::deck::tests::both_scopes_remember_their_motion_after_restart'
            'config::widget::tests::every_action_has_its_own_name_and_survives_restart'
            'config::widget::tests::unknown_or_broken_widgets_do_nothing_and_cost_nothing_else'
            'config::widget::tests::power_is_not_on_the_list'
            'config::widget::tests::wide_widgets_have_a_square_form_and_options_have_limits'
            'config::widget::tests::the_common_look_is_kept_and_an_unknown_one_costs_nothing'
            'config::widget::tests::every_panel_is_opened_by_a_widget'
            'notes::tests::notes_survive_restart'
            'notes::tests::a_broken_file_is_an_error_and_not_an_empty_list'
            'notes::tests::lists_have_limits'
            'weather::tests::broken_answers_are_no_weather'
            'weather::tests::only_the_position_of_the_city_is_sent'
            'timers::tests::a_countdown_pauses_goes_on_and_ends_once'
            'timers::tests::work_and_rest_alternate_with_a_long_rest_after_four_rounds'
            'config::tests::decks_of_two_windows_stay_complete'
            'dock::decks::tests::a_taken_combination_keeps_its_first_meaning'
            'dock::decks::tests::small_wheel_movements_add_up_and_turning_back_starts_over'
            'dock::decks::tests::the_last_deck_comes_back_and_a_lost_one_is_replaced'
            'dock::menu::tests::deck_commands_do_not_overlap_others'
            'dock::motion::tests::every_motion_starts_and_ends_exactly_at_rest'
            'dock::motion::tests::the_dock_is_never_empty_and_stays_on_the_screen'
            'dock::motion::tests::the_middle_stays_in_its_place'
            'dock::motion::tests::a_new_destination_takes_over_the_movement'
            'dock::widgets::tests::every_widget_has_one_fixed_operation'
            'dock::widgets::tests::no_window_means_no_operation'
            'dock::panel::tests::a_panel_fits_beside_the_dock_on_any_screen'
            'dock::tiles::tests::only_own_pictures_replace_the_tile_and_upright_docks_have_square_ones'
            'dock::tiles::tests::a_widget_has_its_own_ground_or_the_common_one'
            'face::tests::every_face_fits_its_tile_with_and_without_values'
            'face::tests::only_the_player_has_buttons_and_only_those_that_work'
            'live::tests::a_dragged_slider_leaves_only_its_last_value'
            'live::tests::a_failed_request_does_not_take_a_fresh_forecast_away'
            'live::tests::nothing_starts_without_a_window_and_news_arrive_in_order'
            'live::tests::topics_are_watched_only_for_widgets_that_need_them'
            'live::desk::tests::a_broken_file_is_never_replaced'
            'live::desk::tests::timers_ring_once_and_work_goes_on'
            'live::display::tests::one_or_all_screens_are_turned_and_a_refusal_is_noticed'
            'live::radio::tests::a_missing_radio_cannot_be_turned_on'
            'live::theme::tests::a_second_click_brings_back_what_was_there'
            'scene::tests::a_slider_follows_the_pointer_and_stops_at_its_ends'
            'scene::theme::tests::everything_can_be_read_on_its_ground'
            'scene::theme::tests::clear_tiles_can_be_read_over_black_and_white_windows'
            'settings::items::style_editor::tests::ground_and_text_of_a_widget_are_set_apart'
            'settings::pages::widgets::tests::the_search_opens_the_part_with_the_setting'
            'settings::pages::widgets::tests::every_widget_is_in_one_category'
            'widget_os::tests::the_volume_stays_between_0_and_100'
            'widget_os::tests::a_device_that_is_unplugged_is_replaced_or_reported'
            'widget_os::tests::the_real_state_is_shown'
            'settings::decks::tests::a_removed_deck_comes_back_as_it_was'
            'settings::decks::tests::a_removed_deck_comes_back_after_other_edits_too'
            'settings::motion_preview::tests::every_motion_goes_from_one_deck_to_the_other'
            'settings::motion_preview::tests::both_directions_end_at_the_other_deck'
            'settings::pages::dock::tests::boundaries_stay_between_the_own_items_of_their_deck'
            'settings::pages::search::tests::decks_motions_and_widgets_are_discoverable_in_both_languages'
            'settings::shortcut_jobs::tests::files_are_dropped_into_the_edited_deck'
        )
    }

    Invoke-Step "Clippy (deny warnings)" {
        cargo clippy --locked --workspace --all-targets -- -D warnings
    }

    if ($Quick) {
        Write-Host "Quick checks only: release build, PE audit, render smoke and cargo audit not run."
        $results | Format-Table -AutoSize
        exit 0
    }

    if ($Deep) {
        Invoke-Step "Soak sampling continuity (synthetic clock)" {
            & "$PSScriptRoot/dock-soak.ps1" -TestTiming
            & "$PSScriptRoot/summarize-soak.ps1" -TestSummary
        }
        Invoke-Step "Profile transfer (isolated fixtures)" {
            & "$PSScriptRoot/test-transfer-profile.ps1"
        }
        Invoke-Step "Selected offline Windows integration tests" {
            # Exact names only: no live desktop enumeration, shell launch or network traffic.
            $windowsTests = @(
                'config::interruption::forced_exit_keeps_complete_files'
                'dock::launch::apartment_tests::failed_apartment_switch_does_not_release_the_callers_com'
                'dock::recycle::dock_tests::the_icon_follows_the_answer'
                'images::tests::checks_source_dimensions_before_downscaling'
                'images::tests::an_icon_on_a_share_is_never_requested'
                'images::tests::a_program_with_only_small_icons_fills_its_slot'
                'ipc::tests::preview_requires_the_pending_bytes_and_another_process'
                'net::winhttp_tests::accepts_pinned_endpoint_before_send'
                'shortcuts::lnk::live::reads_offline_link_without_modifying_it'
                'resolve::tests::checks_link_destination_before_building_a_drop_command'
                'watch::tests::folder_retry_restores_notifications_without_duplicates'
                'web::tests::charsets_win32_decode'
            )
            $testArgs = @('-p', 'golideck', '--bin', 'GoliDeck', '--features', 'live-os-tests',
                '--', '--ignored', '--exact') + $windowsTests
            Invoke-CheckedTests -CargoArgs $testArgs -Required $windowsTests
        }
    }

    Invoke-Step "Release build (GoliDeck.exe)" {
        $artifacts = @(cargo build --locked --release --bin GoliDeck --message-format=json-render-diagnostics |
            ConvertFrom-Json | Where-Object { $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'GoliDeck' -and $_.executable })
        if ($LASTEXITCODE -ne 0 -or $artifacts.Count -ne 1) {
            throw "Expected one executable from a successful release build."
        }
        $script:releaseExe = (Get-Item -LiteralPath $artifacts[0].executable).FullName
        Write-Host "Release EXE SHA-256: $((Get-FileHash -LiteralPath $releaseExe -Algorithm SHA256).Hash)"
    }

    Invoke-Step "PE IAT allowlist audit" {
        Write-Host "Auditing PE IAT of: $releaseExe"
        $prevAudit = $env:GOLIDECK_AUDIT_EXE
        try {
            $env:GOLIDECK_AUDIT_EXE = $releaseExe
            Invoke-CheckedTests -CargoArgs @(
                '-p', 'golideck-core', '--test', 'security_guard', '--', '--exact', $iatTest, '--show-output'
            ) -Required @($iatTest)
        } finally {
            if ($null -eq $prevAudit) {
                Remove-Item Env:GOLIDECK_AUDIT_EXE -ErrorAction SilentlyContinue
            } else {
                $env:GOLIDECK_AUDIT_EXE = $prevAudit
            }
        }
    }

    if ($RenderSmoke -or $Deep) {
        Invoke-Step "Offscreen drag-off, animation redraw and stack popup" {
            $tests = @(
                'dock::stack::offscreen_tests::folder_button_is_reachable_in_every_view_and_on_every_edge'
                'dock::stack::offscreen_tests::a_panel_has_one_color_from_top_to_bottom'
                'dock::stack::offscreen_tests::subfolders_open_in_place_and_the_registered_folder_stays_the_drop_target'
                'dock::stack::offscreen_tests::popups_stay_inside_a_narrow_screen'
                'dock::stack::offscreen_tests::a_click_never_reaches_an_entry_that_moved_under_the_pointer'
                'dock::stack::offscreen_tests::only_visible_entries_hold_icons_and_long_names_keep_their_end'
                'dock::window_list::render::offscreen_tests::the_shadow_does_not_count_as_entering_or_leaving_the_list'
                'dock::render::tests::drag_off_clears_gliding_icons_and_labels'
                'dock::render::tests::an_idle_dock_frees_its_picture_and_draws_the_same_again'
                'dock::animation::tests::stationary_click_redraws_through_the_final_rest_frame'
                'dock::animation::tests::wheel_burst_does_not_animate_time_before_input'
                'dock::animation::tests::edge_motion_preserves_wheel_interpolation_during_hover_and_drag'
                'dock::decks::offscreen_tests::decks_take_turns_without_touching_the_configuration'
                'dock::decks::offscreen_tests::a_change_lets_go_of_the_pressed_button_and_open_stack'
                'dock::decks::offscreen_tests::dragging_stays_within_the_part_of_the_item'
                'dock::decks::offscreen_tests::each_deck_remembers_where_it_was_scrolled_to'
                'dock::decks::offscreen_tests::the_dock_follows_edits_of_the_decks'
                'dock::transition::tests::every_motion_joins_both_resting_docks_without_a_trace'
                'dock::transition::tests::motions_join_decks_of_different_lengths'
                'dock::transition::tests::motions_join_docks_that_scroll'
                'dock::transition::tests::motions_join_magnified_icons_labels_and_bare_docks'
                'dock::transition::tests::moving_items_take_no_input'
                'dock::transition::tests::nothing_moves_where_it_is_not_wanted_or_seen'
                'dock::transition::tests::quick_changes_go_to_the_latest_deck'
                'dock::transition::tests::the_name_never_covers_a_turning_dock'
                'dock::widgets::offscreen_tests::a_click_runs_a_widget_once_and_nothing_else_does'
                'dock::widgets::offscreen_tests::a_deck_change_never_hands_a_click_on'
                'dock::widgets::offscreen_tests::a_widget_that_cannot_work_says_why'
                'dock::widgets::offscreen_tests::late_results_find_their_item_or_nobody'
                'dock::panel::offscreen_tests::every_panel_is_drawn_in_both_modes'
                'dock::panel::offscreen_tests::docks_with_widgets_are_drawn_in_every_look'
                'dock::panel::offscreen_tests::a_background_of_its_own_changes_neither_size_nor_content_of_a_widget'
                'dock::panel::offscreen_tests::a_change_of_the_look_reaches_the_dock_and_the_open_panel'
                'dock::panel::offscreen_tests::the_volume_is_changed_on_the_dock_and_nothing_else_opens'
                'dock::panel::offscreen_tests::a_click_opens_a_panel_and_another_one_closes_it'
                'dock::panel::offscreen_tests::the_wheel_and_the_keyboard_change_values'
                'dock::panel::offscreen_tests::timers_are_run_from_the_panel_and_seen_on_the_dock'
            )
            $testArgs = @('-p', 'golideck', '--bin', 'GoliDeck', '--features', 'live-os-tests',
                '--', '--ignored', '--exact') + $tests
            Invoke-CheckedTests -CargoArgs $testArgs -Required $tests
        }
        Invoke-Step "Offscreen portable render smoke" {
            & "$PSScriptRoot/render-smoke.ps1" -Exe $releaseExe
        }
    } else {
        $results += [PSCustomObject]@{ Step = "Render smoke (-RenderSmoke)"; Status = "SKIP"; Seconds = 0 }
    }

    if ($Deep) {
        Invoke-Step "Portable ZIP contents and SHA-256" {
            & "$PSScriptRoot/test-portable.ps1" -Exe $releaseExe
        }
    }

    $hasAudit = $false
    try {
        $null = & cargo audit --version 2>$null
        if ($LASTEXITCODE -eq 0) { $hasAudit = $true }
    } catch {
        $hasAudit = $false
    }
    if ($hasAudit) {
        Invoke-Step "cargo audit" {
            cargo audit
        }
    } else {
        Write-Host "SKIP: cargo-audit is not installed (install with 'cargo install cargo-audit' to enable)." -ForegroundColor Yellow
        $results += [PSCustomObject]@{ Step = "cargo audit"; Status = "SKIP"; Seconds = 0 }
    }

    Write-Host ""
    Write-Host "=== Security Harness Summary ===" -ForegroundColor Green
    $results | Format-Table -AutoSize
    exit 0
} catch {
    Write-Host ""
    Write-Host "=== Security Harness Summary (FAILED) ===" -ForegroundColor Red
    $results | Format-Table -AutoSize
    exit 1
} finally {
    Pop-Location
}
