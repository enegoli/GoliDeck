//! Widgets: dock items that do one built-in thing, such as muting the sound.
//!
//! A widget is a name from a fixed list with at most one checked argument. There is no
//! way from here to a command line: a name that is not on the list does nothing.

use serde::{Deserialize, Serialize};

use super::deck::lenient;
use super::item::is_default;
use crate::i18n::tr;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum WidgetCategory {
    Deck,
    Volume,
    Microphone,
    Media,
    Window,
    Desktop,
    System,
}

impl WidgetCategory {
    pub const ALL: [Self; 7] = [
        Self::Deck,
        Self::Volume,
        Self::Microphone,
        Self::Media,
        Self::Window,
        Self::Desktop,
        Self::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Deck => tr("Decks", "デッキ"),
            Self::Volume => tr("Volume", "音量"),
            Self::Microphone => tr("Microphone", "マイク"),
            Self::Media => tr("Media", "メディア"),
            Self::Window => tr("Window", "ウィンドウ"),
            Self::Desktop => tr("Desktop", "デスクトップ"),
            Self::System => tr("System Tools", "システムツール"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum WidgetAction {
    DeckPrevious,
    DeckNext,
    /// Goes to the deck `Widget::deck`.
    DeckGo,
    DeckList,
    /// Changes the volume by `Widget::step`.
    VolumeUp,
    VolumeDown,
    VolumeMute,
    MicMute,
    MediaPlay,
    MediaPrevious,
    MediaNext,
    MediaStop,
    WindowMinimize,
    WindowMaximize,
    WindowTopmost,
    WindowLeft,
    WindowRight,
    ShowDesktop,
    TaskView,
    Snip,
    TaskManager,
    VolumeMixer,
    DisplaySettings,
}

impl WidgetAction {
    pub const ALL: [Self; 23] = [
        Self::DeckPrevious,
        Self::DeckNext,
        Self::DeckGo,
        Self::DeckList,
        Self::VolumeUp,
        Self::VolumeDown,
        Self::VolumeMute,
        Self::MicMute,
        Self::MediaPlay,
        Self::MediaPrevious,
        Self::MediaNext,
        Self::MediaStop,
        Self::WindowMinimize,
        Self::WindowMaximize,
        Self::WindowTopmost,
        Self::WindowLeft,
        Self::WindowRight,
        Self::ShowDesktop,
        Self::TaskView,
        Self::Snip,
        Self::TaskManager,
        Self::VolumeMixer,
        Self::DisplaySettings,
    ];

    /// The name in the configuration file. Never change one of these.
    pub fn key(self) -> &'static str {
        match self {
            Self::DeckPrevious => "deck-previous",
            Self::DeckNext => "deck-next",
            Self::DeckGo => "deck-go",
            Self::DeckList => "deck-list",
            Self::VolumeUp => "volume-up",
            Self::VolumeDown => "volume-down",
            Self::VolumeMute => "volume-mute",
            Self::MicMute => "mic-mute",
            Self::MediaPlay => "media-play",
            Self::MediaPrevious => "media-previous",
            Self::MediaNext => "media-next",
            Self::MediaStop => "media-stop",
            Self::WindowMinimize => "window-minimize",
            Self::WindowMaximize => "window-maximize",
            Self::WindowTopmost => "window-topmost",
            Self::WindowLeft => "window-left",
            Self::WindowRight => "window-right",
            Self::ShowDesktop => "show-desktop",
            Self::TaskView => "task-view",
            Self::Snip => "snip",
            Self::TaskManager => "task-manager",
            Self::VolumeMixer => "volume-mixer",
            Self::DisplaySettings => "display-settings",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == key)
    }

    pub fn category(self) -> WidgetCategory {
        match self {
            Self::DeckPrevious | Self::DeckNext | Self::DeckGo | Self::DeckList => {
                WidgetCategory::Deck
            }
            Self::VolumeUp | Self::VolumeDown | Self::VolumeMute => WidgetCategory::Volume,
            Self::MicMute => WidgetCategory::Microphone,
            Self::MediaPlay | Self::MediaPrevious | Self::MediaNext | Self::MediaStop => {
                WidgetCategory::Media
            }
            Self::WindowMinimize
            | Self::WindowMaximize
            | Self::WindowTopmost
            | Self::WindowLeft
            | Self::WindowRight => WidgetCategory::Window,
            Self::ShowDesktop | Self::TaskView | Self::Snip => WidgetCategory::Desktop,
            Self::TaskManager | Self::VolumeMixer | Self::DisplaySettings => WidgetCategory::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::DeckPrevious => tr("Previous Deck", "前のデッキ"),
            Self::DeckNext => tr("Next Deck", "次のデッキ"),
            Self::DeckGo => tr("Go to Deck", "指定したデッキへ"),
            Self::DeckList => tr("Deck List", "デッキの一覧"),
            Self::VolumeUp => tr("Volume Up", "音量を上げる"),
            Self::VolumeDown => tr("Volume Down", "音量を下げる"),
            Self::VolumeMute => tr("Mute Sound", "音量のミュート"),
            Self::MicMute => tr("Mute Microphone", "マイクのミュート"),
            Self::MediaPlay => tr("Play / Pause", "再生／一時停止"),
            Self::MediaPrevious => tr("Previous Track", "前の曲"),
            Self::MediaNext => tr("Next Track", "次の曲"),
            Self::MediaStop => tr("Stop Playback", "再生を停止"),
            Self::WindowMinimize => tr("Minimize Window", "ウィンドウを最小化"),
            Self::WindowMaximize => tr("Maximize / Restore", "最大化／元に戻す"),
            Self::WindowTopmost => tr("Always on Top", "最前面に固定"),
            Self::WindowLeft => tr("Snap Left", "左にスナップ"),
            Self::WindowRight => tr("Snap Right", "右にスナップ"),
            Self::ShowDesktop => tr("Show Desktop", "デスクトップを表示"),
            Self::TaskView => tr("Task View", "タスクビュー"),
            Self::Snip => tr("Screen Snip", "画面の切り取り"),
            Self::TaskManager => tr("Task Manager", "タスクマネージャー"),
            Self::VolumeMixer => tr("Volume Mixer", "音量ミキサー"),
            Self::DisplaySettings => tr("Display Settings", "ディスプレイ設定"),
        }
    }

    /// What a click does, in one or two sentences.
    pub fn hint(self) -> &'static str {
        match self {
            Self::DeckPrevious => tr(
                "Shows the deck before the current one. The first is followed by the last.",
                "1つ前のデッキを表示します。先頭の前は末尾です。",
            ),
            Self::DeckNext => tr(
                "Shows the deck after the current one. The last is followed by the first.",
                "1つ次のデッキを表示します。末尾の次は先頭です。",
            ),
            Self::DeckGo => tr(
                "Shows the chosen deck, also after it is renamed or moved.",
                "選んだデッキを表示します。名前や並び順を変えても同じデッキへ移動します。",
            ),
            Self::DeckList => tr(
                "Opens a list of the decks to choose from.",
                "デッキの一覧を開き、そこから選びます。",
            ),
            Self::VolumeUp => tr(
                "Turns up the default playback device, up to 100%.",
                "既定の再生デバイスの音量を上げます。上限は100%です。",
            ),
            Self::VolumeDown => tr(
                "Turns down the default playback device, down to 0%.",
                "既定の再生デバイスの音量を下げます。下限は0%です。",
            ),
            Self::VolumeMute => tr(
                "Mutes the default playback device, or turns its sound back on.",
                "既定の再生デバイスをミュートします。もう一度押すと元に戻します。",
            ),
            Self::MicMute => tr(
                "Mutes the default recording device in Windows, or turns it back on. This is not the mute button of a meeting app, which keeps its own state.",
                "Windows の既定の録音デバイスをミュートします。もう一度押すと元に戻します。会議アプリ内のミュートとは別のもので、アプリ側の表示は変わりません。",
            ),
            Self::MediaPlay => tr(
                "Pauses or continues what is playing. Does nothing if no app plays media.",
                "再生中のメディアを一時停止・再開します。再生中のアプリがなければ何もしません。",
            ),
            Self::MediaPrevious => tr(
                "Goes to the previous track of the app that plays media.",
                "メディアを再生しているアプリで前の曲へ移動します。",
            ),
            Self::MediaNext => tr(
                "Goes to the next track of the app that plays media.",
                "メディアを再生しているアプリで次の曲へ移動します。",
            ),
            Self::MediaStop => tr(
                "Stops what is playing, if the app allows that.",
                "再生中のメディアを停止します（アプリが対応している場合）。",
            ),
            Self::WindowMinimize => tr(
                "Minimizes the window you used right before the dock.",
                "ドックを操作する直前に使っていたウィンドウを最小化します。",
            ),
            Self::WindowMaximize => tr(
                "Maximizes the window you used right before the dock, or restores its size.",
                "ドックを操作する直前に使っていたウィンドウを最大化します。最大化中なら元のサイズに戻します。",
            ),
            Self::WindowTopmost => tr(
                "Keeps the window you used right before the dock above the others, or lets it go again.",
                "ドックを操作する直前に使っていたウィンドウを、ほかのウィンドウより手前に固定します。もう一度押すと解除します。",
            ),
            Self::WindowLeft => tr(
                "Puts the window you used right before the dock into the left half of its monitor.",
                "ドックを操作する直前に使っていたウィンドウを、そのモニターの左半分に配置します。",
            ),
            Self::WindowRight => tr(
                "Puts the window you used right before the dock into the right half of its monitor.",
                "ドックを操作する直前に使っていたウィンドウを、そのモニターの右半分に配置します。",
            ),
            Self::ShowDesktop => tr(
                "Shows the desktop, or brings the windows back.",
                "デスクトップを表示します。もう一度押すとウィンドウを元に戻します。",
            ),
            Self::TaskView => tr(
                "Opens the Task View of Windows with all open windows.",
                "開いているウィンドウを一覧する Windows のタスクビューを開きます。",
            ),
            Self::Snip => tr(
                "Opens the screen snipping of Windows. Needs Windows 10 version 1809 or later.",
                "Windows の画面切り取りを開きます。Windows 10 バージョン 1809 以降で使えます。",
            ),
            Self::TaskManager => tr(
                "Opens the Task Manager of Windows.",
                "Windows のタスクマネージャーを開きます。",
            ),
            Self::VolumeMixer => tr(
                "Opens the volume mixer of Windows.",
                "Windows の音量ミキサーを開きます。",
            ),
            Self::DisplaySettings => tr(
                "Opens the display page of the Windows Settings app.",
                "Windows の設定アプリのディスプレイのページを開きます。",
            ),
        }
    }

    /// Whether the volume step applies.
    pub fn has_step(self) -> bool {
        matches!(self, Self::VolumeUp | Self::VolumeDown)
    }

    /// Whether it acts on the window that was used before the dock.
    pub fn needs_window(self) -> bool {
        self.category() == WidgetCategory::Window
    }

    /// Case-insensitive search in names, categories and descriptions of both languages.
    pub fn matches(self, query: &str) -> bool {
        let text = format!(
            "{} {} {} {}",
            self.label(),
            self.category().label(),
            self.hint(),
            self.key().replace('-', " "),
        )
        .to_lowercase();
        query.to_lowercase().split_whitespace().all(|word| text.contains(word))
    }
}

/// What a widget item does. The action stays as it was written, also when this version
/// does not know it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default, Hash)]
#[serde(default)]
pub struct Widget {
    #[serde(deserialize_with = "lenient")]
    pub action: String,
    /// `DeckGo`: the id of the deck.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "String::is_empty")]
    pub deck: String,
    /// `VolumeUp` and `VolumeDown`: points of 100. 0 = [`Widget::DEFAULT_STEP`].
    #[serde(deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub step: u32,
}

impl From<WidgetAction> for Widget {
    fn from(action: WidgetAction) -> Self {
        Widget { action: action.key().into(), ..Default::default() }
    }
}

impl Widget {
    pub const DEFAULT_STEP: u32 = 5;
    pub const STEPS: std::ops::RangeInclusive<u32> = 1..=20;

    /// None if the action is unknown: such a widget is shown, but does nothing.
    pub fn action(&self) -> Option<WidgetAction> {
        WidgetAction::from_key(&self.action)
    }

    pub fn volume_step(&self) -> u32 {
        match self.step {
            0 => Self::DEFAULT_STEP,
            n => n.clamp(*Self::STEPS.start(), *Self::STEPS.end()),
        }
    }

    pub fn label(&self) -> &'static str {
        self.action().map_or(tr("Unavailable Widget", "使用できないウィジェット"), WidgetAction::label)
    }
}

/// The volume after a step, in points of 100.
pub fn stepped_volume(now: f32, points: f32) -> f32 {
    // Steps end on whole points, so that five steps up and down lead back.
    if !now.is_finite() {
        return 0.0;
    }
    ((now.clamp(0.0, 1.0) * 100.0 + points).round()).clamp(0.0, 100.0) / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Item, ItemKind};

    #[test]
    fn every_action_has_its_own_name_and_survives_restart() {
        let mut keys: Vec<_> = WidgetAction::ALL.iter().map(|a| a.key()).collect();
        for a in WidgetAction::ALL {
            assert_eq!(WidgetAction::from_key(a.key()), Some(a));
            assert!(WidgetCategory::ALL.contains(&a.category()));
            assert!(!a.label().is_empty() && a.hint().len() > a.label().len());
        }
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), WidgetAction::ALL.len());

        let mut group = Item::group("Sound");
        group.children = vec![Item::widget(WidgetAction::VolumeMute.into())];
        let cfg = Config {
            items: WidgetAction::ALL
                .into_iter()
                .map(|a| Item::widget(Widget { step: 7, ..a.into() }))
                .chain([group])
                .collect(),
            ..Default::default()
        };
        let back = Config::from_toml(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(back, cfg);
        assert!(ItemKind::IN_GROUP.contains(&ItemKind::Widget));
    }

    #[test]
    fn unknown_or_broken_widgets_do_nothing_and_cost_nothing_else() {
        let text = r#"
            [[items]]
            kind = "widget"
            title = "Later"
            target = "calc.exe"
            [items.widget]
            action = "coffee"
            step = 9
            [[items]]
            kind = "widget"
            widget = 3
            [[items]]
            kind = "widget"
            [items.widget]
            action = 5
            deck = ["a"]
            step = "many"
            [[items]]
            kind = "widget"
            [items.widget]
            action = "volume-up"
            step = -3
            [[items]]
            target = "a.exe"
        "#;
        let cfg = Config::from_toml(text).unwrap();
        assert_eq!(cfg.items.len(), 5);
        for it in &cfg.items[..3] {
            assert_eq!(it.kind, ItemKind::Widget);
            assert_eq!(it.widget.action(), None);
        }
        assert_eq!(cfg.items[3].widget.action(), Some(WidgetAction::VolumeUp));
        assert_eq!(cfg.items[3].widget.volume_step(), Widget::DEFAULT_STEP);
        assert_eq!(cfg.items[4].target, "a.exe");
        // The name is kept for the version that knows it.
        assert!(toml::to_string_pretty(&cfg).unwrap().contains("action = \"coffee\""));
        assert_eq!(cfg.items[0].widget.label(), Widget::default().label());
    }

    #[test]
    fn power_is_not_on_the_list() {
        let banned = [
            "shutdown", "shut down", "restart", "reboot", "sleep", "hibernate", "power", "lock",
            "sign out", "sign-out", "log off", "logoff", "switch user", "monitor off", "screen off",
            "シャットダウン", "再起動", "スリープ", "休止", "電源", "ロック", "サインアウト",
            "ログオフ", "ユーザーの切り替え", "消灯",
        ];
        for a in WidgetAction::ALL {
            let text = format!("{} {} {}", a.key(), a.label(), a.hint()).to_lowercase();
            for word in banned {
                assert!(!text.contains(word), "{word} in {text}");
                assert!(!a.matches(word), "{word} finds {a:?}");
            }
        }
    }

    #[test]
    fn search_finds_names_and_categories() {
        let found = |q: &str| WidgetAction::ALL.into_iter().filter(|a| a.matches(q)).collect::<Vec<_>>();
        assert!(found("volume up").contains(&WidgetAction::VolumeUp));
        assert!(found("MIC").contains(&WidgetAction::MicMute));
        assert_eq!(found("").len(), WidgetAction::ALL.len());
        assert!(found("no such thing").is_empty());
    }

    #[test]
    fn volume_steps_stay_within_the_scale() {
        for (now, points, expected) in [
            (0.5, 5.0, 0.55),
            (0.98, 5.0, 1.0),
            (0.02, -5.0, 0.0),
            (0.0, -1.0, 0.0),
            (1.0, 20.0, 1.0),
            (0.333, 1.0, 0.34),
            (f32::NAN, 5.0, 0.0),
        ] {
            assert!((stepped_volume(now, points) - expected).abs() < 1e-4, "{now} {points}");
        }
        assert_eq!(Widget { step: 99, ..Default::default() }.volume_step(), 20);
    }
}
