//! Selected item editor: basic fields (shortcut/web/command/stack/group), group child editor,
//! icon picker card, and per-item style override card.

use std::path::{Component, Path, Prefix};

use eframe::egui;
use egui::{Color32, RichText, Sense, Vec2};

use golideck_core::hotkey::{self, VK_ALT, VK_CTRL, VK_SHIFT, VK_WIN};

use super::style_editor::{Behind, background_editor, image_editor};
use super::{Place, RowDrag, image, kind_hint};
use crate::config::{
    FolderOptions, IconShape, Item, ItemKind, RunMode, SharedPlace, StackPreview, StackShow, StackSort,
    StackView, is_web_url, parse_color,
};
use crate::i18n::tr;
use crate::settings::ui::{self, card, combo, glyph, hint, icon_button, row, segments, toggle, toggle_row};
use crate::settings::pages::WidgetView;
use crate::settings::{Page, PathCheck, SettingsApp, pick_icon_file};

fn path_edit(value: &mut String) -> egui::TextEdit<'_> {
    // The Japanese UI font can draw U+005C as ¥. Monospace uses Latin glyphs
    // first and falls back to the Japanese font for CJK names.
    egui::TextEdit::singleline(value).font(egui::TextStyle::Monospace)
}

/// Which entries a folder stack shows, their order, and what a subfolder does.
fn folder_options(ui: &mut egui::Ui, options: &mut FolderOptions, salt: &str) {
    row(ui, tr("Show in stack", "表示する対象"), "", |ui| {
        combo(ui, ("show", salt), &mut options.show, &StackShow::ALL, StackShow::label);
    });
    row(
        ui,
        tr("File extensions", "ファイルの拡張子"),
        tr(
            "Only files of these types. Empty = all files. Folders are not affected.",
            "指定した種類のファイルだけを表示します。空欄ならすべてです。フォルダには適用しません。",
        ),
        |ui| {
            ui.add_enabled(
                options.show != StackShow::Folders,
                egui::TextEdit::singleline(&mut options.extensions)
                    .hint_text("PDF, xlsx, .png")
                    .desired_width(ui::fit(ui, 240.0, 0.0)),
            );
        },
    );
    row(ui, tr("Sort by", "並べ替え"), "", |ui| {
        combo(ui, ("sort", salt), &mut options.sort, &StackSort::ALL, StackSort::label);
        ui.add_space(4.0);
        segments(ui, &mut options.descending, &[false, true], |down| {
            if down { tr("Descending", "降順") } else { tr("Ascending", "昇順") }
        });
        if options.sort == StackSort::Modified {
            hint(
                ui,
                tr(
                    "Descending shows the most recently changed files first.",
                    "降順にすると、最近更新したファイルが先頭に並びます。",
                ),
            );
        }
    });
    toggle_row(
        ui,
        tr("Folders first", "フォルダを先に表示"),
        "",
        &mut options.folders_first,
    );
    row(
        ui,
        tr("Click on a subfolder", "サブフォルダのクリック"),
        "",
        |ui| {
            segments(ui, &mut options.navigate, &[false, true], |inside| {
                if inside {
                    tr("Browse in the stack", "スタック内で移動")
                } else {
                    tr("Open as usual", "従来どおり開く")
                }
            });
        },
    );
    row(
        ui,
        tr("List columns", "リストに表示する情報"),
        tr(
            "Shown in the list view and while searching.",
            "リスト表示と検索結果に表示します。",
        ),
        |ui| {
            for (on, label) in [
                (&mut options.show_modified, tr("Date modified", "更新日時")),
                (&mut options.show_size, tr("Size", "サイズ")),
            ] {
                ui.checkbox(on, label);
            }
        },
    );
}

fn keys_fields(ui: &mut egui::Ui, item: &mut Item, salt: &str) {
    let keys = &mut item.target;
    row(
        ui,
        tr("Keys", "キー"),
        tr(
            "Keys to press together, joined with +. Up to 8. Example: Win+Shift+C",
            "同時に押すキーを + でつなぎます。8 キーまで。例: Win+Shift+C",
        ),
        |ui| {
            ui.horizontal(|ui| {
                ui.add(path_edit(keys).desired_width(ui::fit(ui, 320.0, 150.0)).hint_text("Win+Shift+C"));
                egui::ComboBox::from_id_salt(("key-presets", salt))
                    .selected_text(tr("Presets", "よく使うもの"))
                    .width(130.0_f32.min(ui.available_width()))
                    .show_ui(ui, |ui| {
                        for (en, ja, preset) in KEY_PRESETS {
                            let label = tr(en, ja);
                            let shown = crate::dock::send_keys::check(preset).unwrap_or_default();
                            if ui.selectable_label(keys == preset, format!("{label}  ({shown})")).clicked() {
                                let was_preset = KEY_PRESETS.iter().any(|(e, j, _)| *e == item.title || *j == item.title);
                                *keys = preset.to_string();
                                if item.title.trim().is_empty() || was_preset {
                                    item.title = label.to_string();
                                }
                            }
                        }
                    });
            });
            ui.horizontal_wrapped(|ui| {
                for (label, vk) in [("Win", VK_WIN), ("Ctrl", VK_CTRL), ("Alt", VK_ALT), ("Shift", VK_SHIFT)] {
                    let mut on = hotkey::chord_has(keys, vk);
                    if ui.checkbox(&mut on, label).changed() {
                        *keys = hotkey::with_modifier(keys, vk, on);
                    }
                }
                egui::ComboBox::from_id_salt(("special-keys", salt))
                    .selected_text(tr("Add a key", "キーを追加"))
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        for name in hotkey::special_key_names() {
                            if ui.selectable_label(false, &name).clicked() {
                                *keys = hotkey::with_key(keys, &name);
                            }
                        }
                    });
            });
            match crate::dock::send_keys::check(keys) {
                Ok(_) if crate::dock::send_keys::is_reserved(keys) => {
                    ui.colored_label(ui.visuals().warn_fg_color, tr(
                        "Windows accepts Ctrl+Alt+Delete only from the keyboard.",
                        "Ctrl+Alt+Delete は Windows の制限で送れません。",
                    ));
                }
                Ok(shown) => {
                    ui.label(RichText::new(format!("✔ {shown}")).color(Color32::from_rgb(80, 180, 90)));
                }
                Err(_) if keys.trim().is_empty() => {}
                Err(problem) => {
                    ui.colored_label(ui.visuals().warn_fg_color, problem);
                }
            }
        },
    );
    hint(ui, tr(
        "The keys go to the app you were using. They do not reach apps that run as administrator.",
        "キーは直前に使っていたアプリに届きます。管理者として実行中のアプリには届きません。",
    ));
}

/// Check only filesystem registrations. A bare program name, protocol or
/// Shell object is not a missing file. Do not probe UNC or device paths.
fn registered_path_exists(target: &str) -> Option<bool> {
    let path = Path::new(target);
    let drive = matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    if path.is_absolute() && drive {
        return Some(path.try_exists().unwrap_or(false));
    }
    if path.has_root() || target.contains(':') || !target.contains(['\\', '/']) {
        return None;
    }
    Some(crate::paths::data_dir().join(path).try_exists().unwrap_or(false))
}

/// An advisory for relocated desktop apps, not an executable identity check.
/// Never search PATH, follow a shortcut or change a registration here.
fn relocation_hint(
    target: &Path,
    program_files: &Path,
    lookup: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    let eligible = |p: &Path| {
        p.is_absolute()
            && matches!(p.components().next(), Some(Component::Prefix(v)) if matches!(v.kind(), Prefix::Disk(_)))
            && p.starts_with(program_files)
            && !p.components().any(|c| c == Component::ParentDir)
            && !p.to_string_lossy()[2..].contains([':', '%', '"'])
    };
    if !eligible(target) || target.try_exists().ok()? {
        return None;
    }
    let exe = target.file_name()?.to_str()?;
    if !exe.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    let hint = lookup(exe)?;
    let candidate = Path::new(&hint);
    (eligible(candidate)
        && candidate.file_name()?.to_str()?.eq_ignore_ascii_case(exe)
        && candidate.symlink_metadata().ok()?.is_file())
        .then_some(hint)
}

fn check_target(target: &str) -> PathCheck {
    let exists = registered_path_exists(target);
    let hint = if exists == Some(false) {
        std::env::var_os("ProgramFiles").and_then(|root| {
            relocation_hint(
                Path::new(target),
                Path::new(&root),
                crate::resolve::machine_app_path,
            )
        })
    } else {
        None
    };
    PathCheck { exists, hint }
}

/// Commands that are often wanted, for the "command" item: (en_label, ja_label, command).
const COMMAND_PRESETS: [(&str, &str, &str); 18] = [
    ("Command Prompt", "コマンドプロンプト", "cmd"),
    ("PowerShell", "PowerShell", "powershell"),
    ("Windows Terminal", "Windows ターミナル", "wt"),
    ("Registry Editor", "レジストリ エディター", "regedit"),
    ("Services", "サービス", "services.msc"),
    ("Computer Management", "コンピューターの管理", "compmgmt.msc"),
    ("Device Manager", "デバイス マネージャー", "devmgmt.msc"),
    ("Disk Management", "ディスクの管理", "diskmgmt.msc"),
    ("Event Viewer", "イベント ビューアー", "eventvwr.msc"),
    ("Network Connections", "ネットワーク接続", "ncpa.cpl"),
    ("Programs and Features", "プログラムと機能", "appwiz.cpl"),
    ("System Properties", "システムのプロパティ", "sysdm.cpl"),
    ("Power Options", "電源オプション", "powercfg.cpl"),
    ("Control Panel", "コントロール パネル", "control"),
    ("Task Manager", "タスク マネージャー", "taskmgr"),
    ("Windows Settings", "Windows の設定", "ms-settings:"),
    ("Startup Folder", "スタートアップ フォルダー", "shell:startup"),
    ("File Explorer", "エクスプローラー", "explorer"),
];

/// Key combinations that are often wanted: (en_label, ja_label, keys). Those of PowerToys
/// are its defaults. 0xC0 is the key left of the 1 on a US keyboard, and @ on a Japanese one.
const KEY_PRESETS: [(&str, &str, &str); 20] = [
    ("PowerToys: Command Palette", "PowerToys: Command Palette", "Win+Alt+Space"),
    ("PowerToys Run", "PowerToys Run", "Alt+Space"),
    ("PowerToys: Color Picker", "PowerToys: Color Picker", "Win+Shift+C"),
    ("PowerToys: Text Extractor", "PowerToys: Text Extractor", "Win+Shift+T"),
    ("PowerToys: Advanced Paste", "PowerToys: Advanced Paste", "Win+Shift+V"),
    ("PowerToys: Always On Top", "PowerToys: Always On Top", "Win+Ctrl+T"),
    ("PowerToys: FancyZones Editor", "PowerToys: FancyZones Editor", "Win+Shift+0xC0"),
    ("PowerToys: Screen Ruler", "PowerToys: Screen Ruler", "Win+Ctrl+Shift+M"),
    ("PowerToys: Crop And Lock", "PowerToys: Crop And Lock", "Win+Ctrl+Shift+T"),
    ("PowerToys: Workspaces", "PowerToys: Workspaces", "Win+Ctrl+0xC0"),
    ("Take a Screenshot", "画面の切り取り", "Win+Shift+S"),
    ("Clipboard History", "クリップボードの履歴", "Win+V"),
    ("Emoji Panel", "絵文字パネル", "Win+Period"),
    ("Show Desktop", "デスクトップの表示", "Win+D"),
    ("Task View", "タスク ビュー", "Win+Tab"),
    ("Quick Settings", "クイック設定", "Win+A"),
    ("Previous Virtual Desktop", "前の仮想デスクトップ", "Win+Ctrl+Left"),
    ("Next Virtual Desktop", "次の仮想デスクトップ", "Win+Ctrl+Right"),
    ("Play / Pause", "再生・一時停止", "MediaPlayPause"),
    ("Mute", "ミュート", "VolumeMute"),
];

impl SettingsApp {
    /// "Items" tab, lower part (scrolls): the editor of the selected item.
    pub(crate) fn item_editor_area(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.selected_editor(ui, &ctx);
    }

    /// Editor of the selected item.
    fn selected_editor(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let Some(i) = self.selected.filter(|&i| i < self.cfg.items.len()) else {
            card(ui, "", |ui| {
                ui.label(tr(
                    "Select an item from the strip above, or click \"+ Add\" to create one.",
                    "一覧からアイテムを選ぶか、「＋ 追加」で追加してください。",
                ));
            });
            return;
        };
        let mut item = self.cfg.items[i].clone();
        self.item_editor(
            ui,
            ctx,
            &mut item,
            Place::Dock(i),
            &ItemKind::ALL,
            self.wide,
        );
        if std::mem::take(&mut self.structure_changed) {
            // The list changed under the editor (an item moved into or out of a group).
        } else if item != self.cfg.items[i] {
            self.cfg.items[i] = item;
        }
    }

    /// Editor of an item: what it is and opens on the left, its icon and look on the right
    /// (`wide`), or all in one column.
    pub(super) fn item_editor(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        item: &mut Item,
        place: Place,
        kinds: &[ItemKind],
        wide: bool,
    ) {
        let wide = wide && !item.kind.is_divider();
        ui::columns(ui, wide, |ui, col| {
            if col == 0 {
                self.basic_card(ui, ctx, item, place, kinds);
                if item.kind == ItemKind::Group
                    && let Place::Dock(g) = place
                {
                    self.group_children(ui, ctx, item, g);
                }
            } else if !item.kind.is_divider() {
                self.icon_card(ui, ctx, item, place);
                self.look_card(ui, item, place);
            }
        });
    }

    fn basic_card(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        item: &mut Item,
        place: Place,
        kinds: &[ItemKind],
    ) {
        let salt = place.salt();
        let boundaries = self.boundaries();
        let mut open_scroll_settings = false;
        let summary = if item.kind == ItemKind::ScrollBoundary {
            Some(self.scroll_range_summary())
        } else {
            None
        };
        card(ui, tr("Basic", "基本"), |ui| {
            row(ui, tr("Type", "種類"), kind_hint(item.kind), |ui| {
                egui::ComboBox::from_id_salt(("kind", &salt))
                    .width(ui::fit(ui, 240.0, 0.0))
                    .selected_text(item.kind.label())
                    .show_ui(ui, |ui| {
                        for &k in kinds {
                            let enabled = k != ItemKind::ScrollBoundary
                                || item.kind == ItemKind::ScrollBoundary
                                || boundaries < 2;
                            ui.add_enabled_ui(enabled, |ui| {
                                ui.selectable_value(&mut item.kind, k, k.label());
                            });
                        }
                    });
            });
            if !item.kind.is_divider() {
                row(
                    ui,
                    tr("Name", "名前"),
                    tr("Shown as a label when hovering over the icon.", "マウスを乗せたときに表示されます。"),
                    |ui| {
                        let hint_text = match item.kind {
                            ItemKind::Web => tr("Blank = page title", "空欄 = ページのタイトル").into(),
                            ItemKind::Settings => tr("Settings", "設定").into(),
                            ItemKind::Quit => tr("Quit", "終了").into(),
                            ItemKind::Widget => {
                                let unnamed = Item { title: String::new(), ..item.clone() };
                                self.cfg.item_title(&unnamed).into_owned()
                            }
                            _ => String::new(),
                        };
                        ui.add(
                            egui::TextEdit::singleline(&mut item.title)
                                .desired_width(ui::fit(ui, 340.0, 0.0))
                                .hint_text(hint_text),
                        );
                    },
                );
            }
            if let Some(summary) = &summary {
                row(ui, tr("Current range", "現在の範囲"), "", |ui| {
                    ui.label(summary);
                    if self.cfg.icons.max_visible == 0 {
                        ui.label(
                            RichText::new(tr(
                                "Note: Set \"When many items\" to \"Scroll\" on the Dock tab to use this boundary.",
                                "※ 「ドック」タブの「アイテムが多いとき」を「スクロールする」にすると、この境界が使われます。",
                            ))
                            .small()
                            .color(Color32::from_rgb(220, 140, 60)),
                        );
                    }
                    if ui.button(tr("Open Scroll Settings", "スクロールの設定を開く")).clicked() {
                        open_scroll_settings = true;
                    }
                });
            }
            match item.kind {
                ItemKind::Shortcut => self.shortcut_fields(ui, item, place, &salt),
                ItemKind::Web => self.web_fields(ui, ctx, item),
                ItemKind::Command => self.command_fields(ui, item, &salt),
                ItemKind::Keys => keys_fields(ui, item, &salt),
                ItemKind::Widget => self.widget_fields(ui, item, place, &salt),
                ItemKind::Stack => self.stack_fields(ui, item, &salt),
                ItemKind::Group => self.group_fields(ui, item, &salt),
                _ => {}
            }
            if let Place::Dock(i) = place
                && (self.cfg.deck_count() > 1 || item.shared != SharedPlace::No)
            {
                self.deck_fields(ui, item, i);
            }
        });
        if open_scroll_settings {
            self.page = Page::Dock;
            ui::set_highlight(ui.ctx(), tr("When many items", "アイテムが多いとき"));
        }
    }

    fn admin_and_run(&mut self, ui: &mut egui::Ui, item: &mut Item, salt: &str) {
        row(ui, tr("Window state", "起動時の状態"), "", |ui| {
            combo(
                ui,
                ("run", salt),
                &mut item.run,
                &RunMode::ALL,
                RunMode::label,
            );
        });
        row(
            ui,
            tr("Run as administrator", "管理者として実行"),
            tr(
                "Shows a UAC elevation prompt every time the item is launched.",
                "起動のたびに確認画面（UAC）が表示されます。",
            ),
            |ui| {
                toggle(ui, &mut item.admin);
            },
        );
    }

    fn shortcut_fields(&mut self, ui: &mut egui::Ui, item: &mut Item, place: Place, salt: &str) {
        row(
            ui,
            tr("Target", "リンク先"),
            tr(
                "App, file, folder, .lnk, .url or shell: location. Press Enter to apply a typed path.",
                "アプリ・ファイル・フォルダ、.lnk、.url、shell: など。手入力は Enter で確定します。",
            ),
            |ui| {
                self.target_input(ui, item, place);
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button(tr("Choose File...", "ファイルを選択...")).clicked()
                        && let Some(f) = crate::shortcuts::pick_files(false).into_iter().next()
                    {
                        let picked = crate::dock::item_from_path(&f.to_string_lossy());
                        self.choose_target(item, place, picked);
                    }
                    if ui.small_button(tr("Choose Folder...", "フォルダを選択...")).clicked()
                        && let Some(f) = rfd::FileDialog::new().pick_folder()
                    {
                        self.choose_target(item, place, crate::dock::item_from_path(&f.to_string_lossy()));
                    }
                    if self.target_check.as_ref().is_some_and(|(_, job)| job.is_finished())
                        && let Some((target, job)) = self.target_check.take()
                        && target == crate::util::item_target(item)
                    {
                        let Ok(result) = job.join() else {
                            self.set_status(tr("Check failed.", "確認できませんでした。"));
                            return;
                        };
                        self.path_hint = result.hint.map(|hint| (target, hint));
                        self.set_status(match result.exists {
                            Some(true) => tr("Path exists. Shortcut contents were not checked.", "パスは存在します。ショートカットの中身は未確認です。"),
                            Some(false) => tr("Path unavailable. Check the drive or choose a new location.", "パスを確認できません。ドライブの接続を確認するか、リンク先を選び直してください。"),
                            None => tr("Only file and folder paths on a drive can be checked.", "ドライブ上のファイル・フォルダのパスのみ確認できます。"),
                        });
                    }
                    if ui.add_enabled(self.target_check.is_none(), egui::Button::new(
                        tr("Check path", "パスを確認"),
                    ).small()).clicked() {
                        let target = crate::util::item_target(item);
                        self.path_hint = None;
                        match std::thread::Builder::new().spawn(move || check_target(&target)) {
                            Ok(job) => self.target_check = Some((crate::util::item_target(item), job)),
                            Err(_) => self.set_status(tr("Check failed.", "確認できませんでした。")),
                        }
                    }
                });
                if let Some((target, hint)) = &self.path_hint
                    && *target == crate::util::item_target(item)
                {
                    ui.colored_label(ui.visuals().warn_fg_color, tr(
                        "Unverified App Paths entry. Check the publisher, path and arguments before choosing a file. Nothing was changed.",
                        "App Paths の未検証の候補です。発行元・パス・引数を確認してからファイルを選び直してください。登録は変更していません。",
                    ));
                    ui.label(egui::RichText::new(hint).monospace());
                }
            },
        );
        self.shortcut_details(ui, item);
        if item.kind != ItemKind::Shortcut {
            return;
        }
        row(ui, tr("Arguments", "引数"), "", |ui| {
            ui.add(
                path_edit(&mut item.args).desired_width(ui::fit(ui, 340.0, 0.0)),
            );
            if item.literal_args || item.args.contains('%') {
                ui.checkbox(&mut item.literal_args, tr(
                    "Keep %variables% literal", "%変数% を展開せずに渡す",
                ));
            }
        });
        row(ui, tr("Working folder", "作業フォルダ"), "", |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    path_edit(&mut item.workdir)
                        .desired_width(ui::fit(ui, 320.0, 40.0))
                        .hint_text(tr("Blank = target's folder", "空欄 = リンク先のフォルダ")),
                );
                if ui.small_button("...").clicked()
                    && let Some(f) = rfd::FileDialog::new().pick_folder()
                {
                    item.workdir = f.to_string_lossy().to_string();
                }
            });
        });
        self.admin_and_run(ui, item, salt);
    }

    fn web_fields(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, item: &mut Item) {
        row(
            ui,
            "URL",
            tr(
                "You can also drag a link or URL from your browser's address bar directly onto the dock.",
                "ブラウザのアドレスバーからドックへドラッグしても登録できます。",
            ),
            |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut item.target)
                        .desired_width(ui::fit(ui, 340.0, 0.0))
                        .hint_text("https://"),
                );
                ui.horizontal(|ui| {
                    let url = item.target.trim().to_string();
                    let valid = is_web_url(&url);
                    if self.web.busy(&url) {
                        ui.spinner();
                        ui.label(RichText::new(tr("Fetching...", "取得しています...")).small());
                    } else if ui
                        .add_enabled(
                            valid,
                            egui::Button::new(tr("Fetch Title & Icon", "タイトルとアイコンを取得")).small(),
                        )
                        .on_hover_text(tr(
                            "Loads the web page to fetch its title and favicon",
                            "ページを開いてタイトルとサイトのアイコンを読み込みます",
                        ))
                        .clicked()
                    {
                        self.web.request(ctx, &url);
                    }
                    if !url.is_empty() && !valid {
                        ui.label(
                            RichText::new(tr(
                                "Enter a URL starting with http:// or https://",
                                "http:// か https:// で始まる URL を入力してください",
                            ))
                            .small()
                            .color(Color32::from_rgb(220, 110, 90)),
                        );
                    }
                });
            },
        );
        row(
            ui,
            tr("Browser", "ブラウザ"),
            tr(
                "Optionally open this page in a specific browser.",
                "このページだけ別のブラウザで開くこともできます。",
            ),
            |ui| {
                let mut own = !item.browser.trim().is_empty();
                let (default_path, default_name) = self.default_browser();
                ui.horizontal(|ui| {
                    if ui.radio(!own, tr("Default browser", "既定のブラウザ")).clicked() {
                        own = false;
                        item.browser.clear();
                    }
                    if let Some(p) = &default_path {
                        if let Some(t) = self.thumbs.file(ctx, p, 32) {
                            image(ui, &t, 16.0);
                        }
                        let name = default_name
                            .clone()
                            .unwrap_or_else(|| crate::util::file_name_lower(p));
                        let tag = if crate::i18n::is_ja() {
                            format!("（{name}）")
                        } else {
                            format!("({name})")
                        };
                        ui.label(RichText::new(tag).small().weak());
                    }
                    if ui.radio(own, tr("Custom", "指定する")).clicked()
                        && !own
                        && let Some(f) = rfd::FileDialog::new()
                            .add_filter(tr("Applications", "アプリ"), &["exe"])
                            .pick_file()
                    {
                        item.browser = f.to_string_lossy().to_string();
                    }
                });
                if !item.browser.trim().is_empty() {
                    ui.horizontal(|ui| {
                        if let Some(path) = crate::dock::launch::browser_program(&item.browser)
                            && let Some(t) = self.thumbs.file(ctx, &path, 32) {
                            image(ui, &t, 20.0);
                        }
                        ui.add(
                            path_edit(&mut item.browser)
                                .desired_width(ui::fit(ui, 300.0, 40.0)),
                        );
                        if ui.small_button("...").clicked()
                            && let Some(f) = rfd::FileDialog::new()
                                .add_filter(tr("Applications", "アプリ"), &["exe"])
                                .pick_file()
                        {
                            item.browser = f.to_string_lossy().to_string();
                        }
                    });
                    if !item.browser.trim().is_empty() && crate::dock::launch::browser_program(&item.browser).is_none() {
                        ui.colored_label(ui.visuals().warn_fg_color, tr(
                            "Choose a browser executable without command-line arguments.",
                            "引数を含めずにブラウザーの実行ファイルを指定してください。",
                        ));
                    }
                }
            },
        );
    }

    /// Path and name of the default web browser (looked up once).
    fn default_browser(&mut self) -> (Option<String>, Option<String>) {
        const KEY: &str = "::default-browser";
        if let Some(v) = self.programs.get(KEY) {
            return v.clone();
        }
        let path = crate::resolve::default_browser();
        let name = path
            .as_deref()
            .map(crate::apps::file_description)
            .filter(|s| !s.is_empty());
        self.programs
            .insert(KEY.into(), (path.clone(), name.clone()));
        (path, name)
    }

    fn command_fields(&mut self, ui: &mut egui::Ui, item: &mut Item, salt: &str) {
        row(
            ui,
            tr("Command", "コマンド"),
            tr(
                "e.g. cmd, powershell, regedit, services.msc, ncpa.cpl, ms-settings:, shell:startup",
                "例: cmd, powershell, regedit, services.msc, ncpa.cpl, ms-settings:, shell:startup",
            ),
            |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        path_edit(&mut item.target).desired_width(ui::fit(ui, 320.0, 150.0)),
                    );
                    egui::ComboBox::from_id_salt(("presets", salt))
                        .selected_text(tr("Presets", "よく使うもの"))
                        .width(130.0_f32.min(ui.available_width()))
                        .show_ui(ui, |ui| {
                            for (en, ja, cmd) in COMMAND_PRESETS {
                                let label = tr(en, ja);
                                if ui
                                    .selectable_label(item.target == cmd, format!("{label}  ({cmd})"))
                                    .clicked()
                                {
                                    let was_preset = COMMAND_PRESETS
                                        .iter()
                                        .any(|(e, j, _)| *e == item.title || *j == item.title);
                                    item.target = cmd.to_string();
                                    if item.title.trim().is_empty() || was_preset {
                                        item.title = label.to_string();
                                    }
                                }
                            }
                        });
                });
                let t = item.target.trim();
                if !t.is_empty()
                    && crate::resolve::command_icon(t).is_none()
                    && crate::resolve::url_scheme(t).is_none()
                    && !t.starts_with("shell:")
                {
                    ui.label(
                        RichText::new(tr(
                            "Command not found (it may still run via the shell)",
                            "このコマンドは見つかりません（実行はできる場合があります）",
                        ))
                        .small()
                        .weak(),
                    );
                }
            },
        );
        row(ui, tr("Arguments", "引数"), "", |ui| {
            ui.add(
                path_edit(&mut item.args)
                    .desired_width(ui::fit(ui, 340.0, 0.0))
                    .hint_text(tr("e.g. /k echo hello", "例: /k echo hello")),
            );
        });
        row(ui, tr("Working folder", "作業フォルダ"), "", |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    path_edit(&mut item.workdir)
                        .desired_width(ui::fit(ui, 320.0, 40.0))
                        .hint_text(tr("Blank = user profile folder", "空欄 = ユーザーのフォルダ")),
                );
                if ui.small_button("...").clicked()
                    && let Some(f) = rfd::FileDialog::new().pick_folder()
                {
                    item.workdir = f.to_string_lossy().to_string();
                }
            });
        });
        self.admin_and_run(ui, item, salt);
    }

    fn stack_fields(&mut self, ui: &mut egui::Ui, item: &mut Item, salt: &str) {
        row(ui, tr("Folder", "フォルダ"), "", |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    path_edit(&mut item.target)
                        .desired_width(ui::fit(ui, 320.0, 40.0)),
                );
                if ui.small_button("...").clicked()
                    && let Some(f) = rfd::FileDialog::new().pick_folder()
                {
                    item.target = f.to_string_lossy().to_string();
                }
            });
        });
        self.container_fields(ui, item, salt);
        folder_options(ui, &mut item.folder, salt);
    }

    fn group_fields(&mut self, ui: &mut egui::Ui, item: &mut Item, salt: &str) {
        self.container_fields(ui, item, salt);
    }

    fn container_fields(&mut self, ui: &mut egui::Ui, item: &mut Item, salt: &str) {
        row(ui, tr("View style", "表示方法"), "", |ui| {
            combo(
                ui,
                ("view", salt),
                &mut item.view,
                &StackView::ALL,
                StackView::label,
            );
        });
        row(
            ui,
            tr("Dock icon", "ドックのアイコン"),
            tr("Updates automatically when contents change.", "中身が変わると自動で更新されます。"),
            |ui| {
                combo(
                    ui,
                    ("preview", salt),
                    &mut item.preview,
                    &StackPreview::ALL,
                    StackPreview::label,
                );
            },
        );
    }

    /// The items of a group: list (drag to reorder, or to the dock's list to take an
    /// item out) and the editor of the selected one.
    fn group_children(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        group: &mut Item,
        g: usize,
    ) {
        let n = group.children.len();
        if self.selected_child.map(|k| k >= n).unwrap_or(false) {
            self.selected_child = n.checked_sub(1);
        }
        let heading = if crate::i18n::is_ja() {
            format!("グループの中身（{n} 個）")
        } else {
            format!("Group Contents ({n})")
        };
        card(ui, &heading, |ui| {
            let mut dropped: Option<(RowDrag, usize)> = None;
            let frame = egui::Frame::new().corner_radius(8).inner_margin(4);
            let (_, payload) = ui.dnd_drop_zone::<RowDrag, ()>(frame, |ui| {
                ui.set_width(ui.available_width().min(420.0));
                if n == 0 {
                    ui.label(
                        RichText::new(tr(
                            "Empty. Add items via \"+ Add\", drag from the strip above, or drop files onto this group on the dock.",
                            "まだ空です。「＋ 追加」や、上の一覧からのドラッグ、ドックのグループへのドロップで追加できます。",
                        ))
                        .weak(),
                    );
                }
                let children = group.children.clone();
                for (k, child) in children.iter().enumerate() {
                    let resp = self.list_row(
                        ui,
                        child,
                        self.selected_child == Some(k),
                        RowDrag {
                            group: Some(g),
                            index: k,
                        },
                        400.0,
                    );
                    if resp.clicked() {
                        self.selected_child = Some(k);
                    }
                    if resp.dnd_hover_payload::<RowDrag>().is_some()
                        && let Some(after) = Self::drop_after(ui, &resp)
                    {
                        Self::draw_drop_line(ui, &resp, after);
                    }
                    if let Some(d) = resp.dnd_release_payload::<RowDrag>() {
                        let after = Self::drop_after(ui, &resp).unwrap_or(false);
                        dropped = Some((*d, if after { k + 1 } else { k }));
                    }
                }
            });
            if dropped.is_none()
                && let Some(d) = payload
            {
                dropped = Some((*d, n));
            }
            ui.horizontal_wrapped(|ui| {
                let pos = self.selected_child.map(|k| k + 1).unwrap_or(n);
                ui.menu_button(tr("+ Add", "＋ 追加"), |ui| {
                    self.cfg.items[g] = group.clone();
                    self.add_menu(ui, Some(g), pos);
                    *group = self.cfg.items[g].clone();
                });
                if let Some(k) = self.selected_child.filter(|&k| k < group.children.len()) {
                    if icon_button(ui, glyph::UP, "")
                        .on_hover_text(tr("Move up", "上へ"))
                        .clicked()
                        && k > 0
                    {
                        group.children.swap(k, k - 1);
                        self.selected_child = Some(k - 1);
                    }
                    if icon_button(ui, glyph::DOWN, "")
                        .on_hover_text(tr("Move down", "下へ"))
                        .clicked()
                        && k + 1 < group.children.len()
                    {
                        group.children.swap(k, k + 1);
                        self.selected_child = Some(k + 1);
                    }
                    if icon_button(ui, glyph::DELETE, "")
                        .on_hover_text(tr("Remove from group", "グループから削除"))
                        .clicked()
                    {
                        group.children.remove(k);
                        self.selected_child = if group.children.is_empty() {
                            None
                        } else {
                            Some(k.min(group.children.len() - 1))
                        };
                    }
                    if ui
                        .button(tr("Move to Dock", "ドックへ出す"))
                        .on_hover_text(tr(
                            "Removes from the group and places it on the dock after the group",
                            "グループから出して、グループの後ろに置きます",
                        ))
                        .clicked()
                    {
                        let it = group.children.remove(k);
                        self.cfg.items[g] = group.clone();
                        let pos = self.view().place_of(g).map_or(usize::MAX, |p| p + 1);
                        self.selected = Some(self.cfg.insert_into_deck(&self.deck, pos, vec![it]));
                        self.structure_changed = true;
                        self.selected_child = None;
                    }
                }
            });
            if let Some((d, to)) = dropped {
                self.cfg.items[g] = group.clone();
                self.move_row(d, Some(g), to);
                self.structure_changed = true;
            }
        });
        if let Some(k) = self.selected_child.filter(|&k| k < group.children.len()) {
            let mut child = group.children[k].clone();
            let sub_heading = if crate::i18n::is_ja() {
                format!("「{}」の設定", self.cfg.item_title(&child))
            } else {
                format!("Settings for \"{}\"", self.cfg.item_title(&child))
            };
            ui.label(RichText::new(sub_heading).strong());
            ui.add_space(4.0);
            self.item_editor(
                ui,
                ctx,
                &mut child,
                Place::Child(g, k),
                &ItemKind::IN_GROUP,
                false,
            );
            if child != group.children[k] {
                group.children[k] = child;
            }
        }
    }

    fn icon_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, item: &mut Item, place: Place) {
        card(ui, tr("Icon", "アイコン"), |ui| {
            ui.horizontal_top(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(76.0), Sense::hover());
                let style = item.style_or(&self.cfg.icon_style);
                let light_lib_icon = item.icon.trim().starts_with("lib:")
                    && style.shape == IconShape::None
                    && {
                        let rgb = if style.color.trim().is_empty() {
                            [255, 255, 255]
                        } else {
                            parse_color(&style.color)
                        };
                        (rgb[0] as u32 * 299 + rgb[1] as u32 * 587 + rgb[2] as u32 * 114) / 1000
                            > 180
                    };
                let plate = if ui.visuals().dark_mode {
                    Color32::from_rgb(50, 53, 60)
                } else if light_lib_icon {
                    Color32::from_rgb(58, 62, 74)
                } else {
                    Color32::from_rgb(232, 235, 241)
                };
                ui.painter().rect_filled(rect, 10.0, plate);
                let in_group = matches!(place, Place::Child(..));
                match self.thumbs.item(ctx, item, &self.cfg.icon_style, 128) {
                    _ if !in_group && self.paint_tile(ui, item, rect, 10.0) => {}
                    Some(t) => {
                        let r = rect.shrink(6.0);
                        ui.painter().image(
                            t.id(),
                            r,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                    None => {
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            "?",
                            egui::FontId::proportional(24.0),
                            ui.visuals().weak_text_color(),
                        );
                    }
                }
                ui.vertical(|ui| {
                    let auto = match item.kind {
                        ItemKind::Web => tr("Blank = site favicon", "空欄 = サイトのアイコン"),
                        ItemKind::Command => tr("Blank = command icon", "空欄 = コマンドのアイコン"),
                        ItemKind::Keys => tr("Blank = keyboard icon", "空欄 = キーボードのアイコン"),
                        ItemKind::Widget => tr("Blank = widget's icon", "空欄 = ウィジェットのアイコン"),
                        ItemKind::Group | ItemKind::Stack => {
                            tr("Blank = folder icon", "空欄 = フォルダのアイコン")
                        }
                        _ => tr("Blank = target's icon", "空欄 = リンク先のアイコン"),
                    };
                    ui.add(
                        path_edit(&mut item.icon)
                            .desired_width(ui::fit(ui, 320.0, 0.0))
                            .hint_text(auto),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if icon_button(
                            ui,
                            glyph::PHOTO,
                            tr("Image / Icon File...", "画像・アイコンファイル..."),
                        )
                        .clicked()
                            && let Some(f) = pick_icon_file()
                        {
                            item.icon = f;
                        }
                        if icon_button(
                            ui,
                            glyph::APPS,
                            tr("Icon Library...", "アイコンライブラリ..."),
                        )
                        .clicked()
                        {
                            self.store_place(place, item);
                            self.open_icon_picker(place.icon_target(), &item.icon);
                        }
                        if ui.button(tr("Auto", "自動")).clicked() {
                            item.icon.clear();
                        }
                    });
                    if item.kind.is_container() && item.preview == StackPreview::Mini {
                        hint(
                            ui,
                            tr(
                                "This custom image is not used while \"Dock icon\" is set to \"Mini grid of contained icons\".",
                                "ドックのアイコンが「中のアイコンを縮小して並べる」のときは、この画像は使われません。",
                            ),
                        );
                    }
                    if item.kind == ItemKind::RecycleBin {
                        ui.add_space(4.0);
                        ui.label(tr(
                            "Icon when Recycle Bin is full",
                            "ごみ箱にファイルがあるときのアイコン",
                        ));
                        ui.horizontal(|ui| {
                            ui.add(
                                path_edit(&mut item.icon2)
                                    .desired_width(ui::fit(ui, 280.0, 40.0))
                                    .hint_text(tr("Blank = Auto", "空欄 = 自動")),
                            );
                            if ui.small_button("...").clicked()
                                && let Some(f) = pick_icon_file()
                            {
                                item.icon2 = f;
                            }
                        });
                    }
                    hint(ui, tr(
                        "For an icon inside an EXE or DLL, use path?index. Example:",
                        "exe や dll の中のアイコンは「パス?番号」で指定できます。例:",
                    ));
                    ui.label(RichText::new("C:\\Windows\\System32\\imageres.dll?-3").monospace().weak());
                });
            });
        });
    }

    fn look_card(&mut self, ui: &mut egui::Ui, item: &mut Item, place: Place) {
        // In a group it is an icon.
        if crate::dock::tile_widget(item, true).is_some() && !matches!(place, Place::Child(..)) {
            card(ui, tr("Appearance", "見た目"), |ui| {
                self.widget_look(ui, item);
                if place != Place::Draft && ui.link(tr("Look of all widgets", "全ウィジェット共通の見た目")).clicked() {
                    self.page = Page::Widgets;
                    self.widget_view = WidgetView::Look;
                }
            });
            return;
        }
        let mut open_common = false;
        card(ui, tr("Appearance", "見た目"), |ui| {
            hint(ui, tr(
                "Each part follows the shared look on the Icons tab when off.",
                "オフの項目は「アイコン」タブの共通の見た目に合わせます。",
            ));
            if place != Place::Draft {
                open_common = ui.link(tr("Open Shared Look", "共通の見た目を開く")).clicked();
            }
            let common = &self.cfg.icon_style;
            let mut image = item.custom_image().is_some();
            let mut background = item.custom_background().is_some();
            if ui::toggle_row(
                ui,
                tr("Customize icon image", "アイコン画像を個別に設定"),
                tr("Color, scale and opacity", "色・大きさ・不透明度"),
                &mut image,
            ) {
                item.set_style_overrides(common, background, image);
            }
            if image && let Some(style) = &mut item.style {
                image_editor(ui, style);
            }
            ui::divider(ui);
            if ui::toggle_row(
                ui,
                tr("Customize icon background", "アイコン背景を個別に設定"),
                tr("Shape, color, glass, padding and shadow", "形・色・ガラス・余白・影"),
                &mut background,
            ) {
                item.set_style_overrides(common, background, image);
            }
            if background && let Some(style) = &mut item.style {
                let behind = if matches!(place, Place::Child(..)) { Behind::GroupIcon } else { Behind::DockIcon };
                background_editor(ui, style, self.cfg.effects.lightweight, behind);
            }
        });
        if open_common {
            self.page = Page::Icons;
            ui::set_highlight(ui.ctx(), tr("Background shape", "背景の形"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_editor_keeps_backslashes_and_uses_monospace() {
        let original = "C:\\東京\\tools\\app.exe";
        let mut path = original.to_owned();
        let mut frame = egui::Context::default().run_ui(Default::default(), |ui| {
            let output = path_edit(&mut path).show(ui);
            assert_eq!(output.galley.text(), original);
            assert_eq!(
                output.galley.job.sections[0].format.font_id.family,
                egui::FontFamily::Monospace
            );
        });
        frame.textures_delta.clear();
        assert_eq!(path, original);
    }

    #[test]
    fn relocated_exe_is_only_a_hint_in_the_same_install_root() {
        let dir = std::env::temp_dir().join(format!("gd-hint-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let old = dir.join(r"old\app.exe");
        let candidate = dir.join("app.exe");
        std::fs::write(&candidate, b"dummy").unwrap();
        let path = candidate.to_str().unwrap();
        let hint = relocation_hint(&old, &dir, |name| {
            assert_eq!(name, "app.exe");
            Some(path.into())
        });
        assert_eq!(hint.as_deref(), Some(path));
        for original in [candidate.clone(), dir.join("app.lnk"), dir.join(r"..\app.exe")] {
            assert!(relocation_hint(&original, &dir, |_| panic!("unexpected lookup")).is_none());
        }
        for name in [r"\\server\app.exe", r"C:\elsewhere\app.exe", "app.exe", "shell:app.exe"] {
            assert!(relocation_hint(&old, &dir, |_| Some(name.into())).is_none());
        }
        assert!(!old.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn path_check_does_not_resolve_programs_or_virtual_targets() {
        for target in ["app.exe", "shell:AppsFolder\\id", "https://example.org", r"\\server\share\file", r"\\?\C:\device"] {
            assert_eq!(registered_path_exists(target), None);
        }
        let dir = std::env::temp_dir();
        assert_eq!(registered_path_exists(&dir.to_string_lossy()), Some(true));
        let missing = dir.join(format!("golideck-missing-東京-{}", std::process::id()));
        assert_eq!(registered_path_exists(&missing.to_string_lossy()), Some(false));
    }
}
