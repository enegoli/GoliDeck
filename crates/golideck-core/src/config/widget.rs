//! Widgets: dock items that do one built-in thing, such as muting the sound.
//!
//! A widget is a name from a fixed list with at most one checked argument. There is no
//! way from here to a command line: a name that is not on the list does nothing.

use serde::{Deserialize, Serialize};

use super::deck::lenient;
use super::item::is_default;
use super::style::{IconShape, IconStyle, try_parse_color};
use crate::i18n::tr;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum WidgetCategory {
    Clock,
    Sound,
    Media,
    System,
    Connect,
    Tools,
    Deck,
    Window,
    Desktop,
}

impl WidgetCategory {
    pub const ALL: [Self; 9] = [
        Self::Clock,
        Self::Sound,
        Self::Media,
        Self::System,
        Self::Connect,
        Self::Tools,
        Self::Deck,
        Self::Window,
        Self::Desktop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clock => tr("Clock & Calendar", "時計・カレンダー"),
            Self::Sound => tr("Volume & Microphone", "音量・マイク"),
            Self::Media => tr("Media", "メディア"),
            Self::System => tr("PC Status", "PC の状態"),
            Self::Connect => tr("Display & Network", "画面・接続"),
            Self::Tools => tr("Tools", "ツール"),
            Self::Deck => tr("Decks", "デッキ"),
            Self::Window => tr("Window", "ウィンドウ"),
            Self::Desktop => tr("Desktop", "デスクトップ"),
        }
    }
}

/// What opens above the dock when a widget is clicked. The controls in it act at once.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum WidgetPanel {
    Sound,
    Microphone,
    Media,
    Calendar,
    World,
    System,
    Display,
    Quick,
    Timer,
    Stopwatch,
    Pomodoro,
    Todo,
    Memo,
    Weather,
}

impl WidgetPanel {
    pub const ALL: [Self; 14] = [
        Self::Sound,
        Self::Microphone,
        Self::Media,
        Self::Calendar,
        Self::World,
        Self::System,
        Self::Display,
        Self::Quick,
        Self::Timer,
        Self::Stopwatch,
        Self::Pomodoro,
        Self::Todo,
        Self::Memo,
        Self::Weather,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sound => tr("Sound", "サウンド"),
            Self::Microphone => tr("Microphone", "マイク"),
            Self::Media => tr("Now Playing", "再生中のメディア"),
            Self::Calendar => tr("Calendar", "カレンダー"),
            Self::World => tr("World Clock", "世界時計"),
            Self::System => tr("PC Status", "PC の状態"),
            Self::Display => tr("Display", "ディスプレイ"),
            Self::Quick => tr("Quick Settings", "クイック設定"),
            Self::Timer => tr("Timer", "タイマー"),
            Self::Stopwatch => tr("Stopwatch", "ストップウォッチ"),
            Self::Pomodoro => tr("Pomodoro", "ポモドーロ"),
            Self::Todo => tr("To-Do", "やること"),
            Self::Memo => tr("Memo", "メモ"),
            Self::Weather => tr("Weather", "天気"),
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
    Clock,
    AnalogClock,
    Date,
    Calendar,
    Week,
    WorldClock,
    DayProgress,
    MonthProgress,
    YearProgress,
    Volume,
    Microphone,
    NowPlaying,
    System,
    Cpu,
    Memory,
    Gpu,
    Network,
    Storage,
    Battery,
    QuickSettings,
    Brightness,
    DarkMode,
    Wifi,
    Bluetooth,
    KeepAwake,
    Weather,
    Timer,
    Stopwatch,
    Pomodoro,
    Todo,
    Memo,
    Clipboard,
    Emoji,
    Search,
    Notifications,
}

impl WidgetAction {
    pub const ALL: [Self; 58] = [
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
        Self::Clock,
        Self::AnalogClock,
        Self::Date,
        Self::Calendar,
        Self::Week,
        Self::WorldClock,
        Self::DayProgress,
        Self::MonthProgress,
        Self::YearProgress,
        Self::Volume,
        Self::Microphone,
        Self::NowPlaying,
        Self::System,
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Network,
        Self::Storage,
        Self::Battery,
        Self::QuickSettings,
        Self::Brightness,
        Self::DarkMode,
        Self::Wifi,
        Self::Bluetooth,
        Self::KeepAwake,
        Self::Weather,
        Self::Timer,
        Self::Stopwatch,
        Self::Pomodoro,
        Self::Todo,
        Self::Memo,
        Self::Clipboard,
        Self::Emoji,
        Self::Search,
        Self::Notifications,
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
            Self::Clock => "clock",
            Self::AnalogClock => "analog-clock",
            Self::Date => "date",
            Self::Calendar => "calendar",
            Self::Week => "week",
            Self::WorldClock => "world-clock",
            Self::DayProgress => "day-progress",
            Self::MonthProgress => "month-progress",
            Self::YearProgress => "year-progress",
            Self::Volume => "volume",
            Self::Microphone => "microphone",
            Self::NowPlaying => "now-playing",
            Self::System => "system",
            Self::Cpu => "cpu",
            Self::Memory => "memory",
            Self::Gpu => "gpu",
            Self::Network => "network",
            Self::Storage => "storage",
            Self::Battery => "battery",
            Self::QuickSettings => "quick-settings",
            Self::Brightness => "brightness",
            Self::DarkMode => "dark-mode",
            Self::Wifi => "wifi",
            Self::Bluetooth => "bluetooth",
            Self::KeepAwake => "keep-awake",
            Self::Weather => "weather",
            Self::Timer => "timer",
            Self::Stopwatch => "stopwatch",
            Self::Pomodoro => "pomodoro",
            Self::Todo => "todo",
            Self::Memo => "memo",
            Self::Clipboard => "clipboard",
            Self::Emoji => "emoji",
            Self::Search => "search",
            Self::Notifications => "notifications",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == key)
    }

    pub fn category(self) -> WidgetCategory {
        match self {
            Self::Clock
            | Self::AnalogClock
            | Self::Date
            | Self::Calendar
            | Self::Week
            | Self::WorldClock
            | Self::DayProgress
            | Self::MonthProgress
            | Self::YearProgress => WidgetCategory::Clock,
            Self::VolumeUp
            | Self::VolumeDown
            | Self::VolumeMute
            | Self::MicMute
            | Self::VolumeMixer
            | Self::Volume
            | Self::Microphone => WidgetCategory::Sound,
            Self::MediaPlay
            | Self::MediaPrevious
            | Self::MediaNext
            | Self::MediaStop
            | Self::NowPlaying => WidgetCategory::Media,
            Self::TaskManager
            | Self::System
            | Self::Cpu
            | Self::Memory
            | Self::Gpu
            | Self::Network
            | Self::Storage
            | Self::Battery => WidgetCategory::System,
            Self::DisplaySettings
            | Self::QuickSettings
            | Self::Brightness
            | Self::DarkMode
            | Self::Wifi
            | Self::Bluetooth
            | Self::KeepAwake => WidgetCategory::Connect,
            Self::Weather
            | Self::Timer
            | Self::Stopwatch
            | Self::Pomodoro
            | Self::Todo
            | Self::Memo
            | Self::Clipboard
            | Self::Emoji
            | Self::Search => WidgetCategory::Tools,
            Self::DeckPrevious
            | Self::DeckNext
            | Self::DeckGo
            | Self::DeckList => WidgetCategory::Deck,
            Self::WindowMinimize
            | Self::WindowMaximize
            | Self::WindowTopmost
            | Self::WindowLeft
            | Self::WindowRight => WidgetCategory::Window,
            Self::ShowDesktop
            | Self::TaskView
            | Self::Snip
            | Self::Notifications => WidgetCategory::Desktop,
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
            Self::DisplaySettings => tr("Display Controls", "ディスプレイの操作"),
            Self::Clock => tr("Clock", "時計"),
            Self::AnalogClock => tr("Analog Clock", "アナログ時計"),
            Self::Date => tr("Date", "日付"),
            Self::Calendar => tr("Calendar", "カレンダー"),
            Self::Week => tr("This Week", "今週"),
            Self::WorldClock => tr("World Clock", "世界時計"),
            Self::DayProgress => tr("Day Progress", "今日の経過"),
            Self::MonthProgress => tr("Month Progress", "今月の経過"),
            Self::YearProgress => tr("Year Progress", "今年の経過"),
            Self::Volume => tr("Volume", "音量"),
            Self::Microphone => tr("Microphone", "マイク"),
            Self::NowPlaying => tr("Now Playing", "再生中の曲"),
            Self::System => tr("PC Overview", "PC の状態"),
            Self::Cpu => tr("CPU", "CPU"),
            Self::Memory => tr("Memory", "メモリ"),
            Self::Gpu => tr("GPU", "GPU"),
            Self::Network => tr("Network Speed", "通信速度"),
            Self::Storage => tr("Storage", "ストレージ"),
            Self::Battery => tr("Battery", "バッテリー"),
            Self::QuickSettings => tr("Quick Settings", "クイック設定"),
            Self::Brightness => tr("Brightness", "明るさ"),
            Self::DarkMode => tr("Dark Mode", "ダークモード"),
            Self::Wifi => tr("Wi-Fi", "Wi-Fi"),
            Self::Bluetooth => tr("Bluetooth", "Bluetooth"),
            Self::KeepAwake => tr("Keep Screen On", "画面をつけたままにする"),
            Self::Weather => tr("Weather", "天気"),
            Self::Timer => tr("Timer", "タイマー"),
            Self::Stopwatch => tr("Stopwatch", "ストップウォッチ"),
            Self::Pomodoro => tr("Pomodoro", "ポモドーロ"),
            Self::Todo => tr("To-Do List", "やることリスト"),
            Self::Memo => tr("Memo", "メモ"),
            Self::Clipboard => tr("Clipboard History", "クリップボードの履歴"),
            Self::Emoji => tr("Emoji & Symbols", "絵文字と記号"),
            Self::Search => tr("Windows Search", "Windows の検索"),
            Self::Notifications => tr("Notifications", "通知"),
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
                "Opens sliders for the volume of the PC and of each app, and the choice of the playback device.",
                "全体とアプリごとの音量、再生デバイスをその場で操作できるパネルを開きます。",
            ),
            Self::DisplaySettings => tr(
                "Opens the brightness of each screen, dark mode and the choice of the screens to use.",
                "画面ごとの明るさ、ダークモード、表示先の切り替えをその場で操作できるパネルを開きます。",
            ),
            Self::Clock => tr(
                "Shows the time and the date. A click opens a calendar.",
                "時刻と日付を表示します。クリックするとカレンダーを開きます。",
            ),
            Self::AnalogClock => tr(
                "Shows the time with hands. A click opens a calendar.",
                "時刻を針で表示します。クリックするとカレンダーを開きます。",
            ),
            Self::Date => tr(
                "Shows the day of the week and the date. A click opens a calendar.",
                "曜日と日付を表示します。クリックするとカレンダーを開きます。",
            ),
            Self::Calendar => tr(
                "Shows today as a page of a calendar. A click opens the whole month.",
                "今日の日付を日めくりのように表示します。クリックすると 1 か月分を開きます。",
            ),
            Self::Week => tr(
                "Shows the seven days of this week, with today marked. A click opens a calendar.",
                "今週の 7 日間を並べ、今日に印を付けます。クリックするとカレンダーを開きます。",
            ),
            Self::WorldClock => tr(
                "Shows the time in a city that you choose. A click compares several cities.",
                "選んだ都市の時刻を表示します。クリックすると主な都市の時刻を比べられます。",
            ),
            Self::DayProgress => tr(
                "Shows how much of today has passed.",
                "今日がどれだけ過ぎたかを表示します。",
            ),
            Self::MonthProgress => tr(
                "Shows how much of this month has passed.",
                "今月がどれだけ過ぎたかを表示します。",
            ),
            Self::YearProgress => tr(
                "Shows how much of this year has passed.",
                "今年がどれだけ過ぎたかを表示します。",
            ),
            Self::Volume => tr(
                "Shows the volume. Turn the mouse wheel on it to change it. A click opens sliders for the PC and for each app.",
                "音量を表示します。ウィジェットの上でホイールを回すと音量が変わります。クリックすると、全体とアプリごとの音量をその場で操作できます。",
            ),
            Self::Microphone => tr(
                "Shows whether the microphone is on. Turn the mouse wheel on it to change its level. A click opens its controls.",
                "マイクのオン・オフを表示します。ウィジェットの上でホイールを回すと入力レベルが変わります。クリックすると操作パネルを開きます。",
            ),
            Self::NowPlaying => tr(
                "Shows what is playing, with buttons for the previous track, play and the next track. A click on the title opens a larger view.",
                "再生中の曲と、前の曲・再生・次の曲のボタンを表示します。曲名をクリックすると大きな表示を開きます。",
            ),
            Self::System => tr(
                "Shows the load of the processor and the memory. A click opens all values.",
                "CPU とメモリの使用率を並べて表示します。クリックするとすべての値を開きます。",
            ),
            Self::Cpu => tr(
                "Shows how busy the processor is. A click opens all values.",
                "CPU の使用率を表示します。クリックするとすべての値を開きます。",
            ),
            Self::Memory => tr(
                "Shows how much memory is in use. A click opens all values.",
                "メモリの使用率を表示します。クリックするとすべての値を開きます。",
            ),
            Self::Gpu => tr(
                "Shows how busy the graphics processor is. A click opens all values.",
                "GPU の使用率を表示します。クリックするとすべての値を開きます。",
            ),
            Self::Network => tr(
                "Shows how fast data is received and sent. A click opens all values.",
                "受信と送信の速さを表示します。クリックするとすべての値を開きます。",
            ),
            Self::Storage => tr(
                "Shows how full the Windows drive is. A click opens all values.",
                "Windows のあるドライブの使用量を表示します。クリックするとすべての値を開きます。",
            ),
            Self::Battery => tr(
                "Shows the charge of the battery and whether it is charging.",
                "バッテリーの残量と、充電中かどうかを表示します。",
            ),
            Self::QuickSettings => tr(
                "Opens Wi-Fi, Bluetooth, dark mode, volume and brightness in one panel.",
                "Wi-Fi、Bluetooth、ダークモード、音量、明るさをまとめて操作できるパネルを開きます。",
            ),
            Self::Brightness => tr(
                "Shows the brightness of the screen. Turn the mouse wheel on it to change it. A click opens a slider for each screen.",
                "画面の明るさを表示します。ウィジェットの上でホイールを回すと明るさが変わります。クリックすると画面ごとに調整できます。",
            ),
            Self::DarkMode => tr(
                "Switches Windows and its apps between the light and the dark mode.",
                "Windows とアプリの表示を、ライトとダークで切り替えます。",
            ),
            Self::Wifi => tr(
                "Turns Wi-Fi on or off.",
                "Wi-Fi のオンとオフを切り替えます。",
            ),
            Self::Bluetooth => tr(
                "Turns Bluetooth on or off.",
                "Bluetooth のオンとオフを切り替えます。",
            ),
            Self::KeepAwake => tr(
                "Keeps the screen on while you do not touch the PC, until you click again or quit GoliDeck.",
                "操作しない間も画面をつけたままにします。もう一度クリックするか GoliDeck を終了すると元に戻ります。",
            ),
            Self::Weather => tr(
                "Shows the weather of a city that you choose. The forecast comes from Open-Meteo over the internet, only while this widget is in use.",
                "選んだ都市の天気を表示します。予報は Open-Meteo からインターネット経由で取得し、このウィジェットを使っている間だけ通信します。",
            ),
            Self::Timer => tr(
                "Counts down and tells you when the time is over.",
                "設定した時間を計り、終わったら知らせます。",
            ),
            Self::Stopwatch => tr(
                "Measures time, with laps.",
                "経過時間を計ります。ラップも記録できます。",
            ),
            Self::Pomodoro => tr(
                "Alternates 25 minutes of work with short breaks.",
                "25 分の作業と短い休憩を繰り返します。",
            ),
            Self::Todo => tr(
                "Shows how many things are left to do. A click opens the list.",
                "残っている件数を表示します。クリックするとリストを開きます。",
            ),
            Self::Memo => tr(
                "Opens a small page for notes. It is kept on this PC.",
                "書き留めるための小さなメモを開きます。内容はこの PC に保存します。",
            ),
            Self::Clipboard => tr(
                "Opens the clipboard history of Windows.",
                "Windows のクリップボードの履歴を開きます。",
            ),
            Self::Emoji => tr(
                "Opens the emoji panel of Windows.",
                "Windows の絵文字パネルを開きます。",
            ),
            Self::Search => tr(
                "Opens the search of Windows.",
                "Windows の検索を開きます。",
            ),
            Self::Notifications => tr(
                "Opens the notifications of Windows.",
                "Windows の通知の一覧を開きます。",
            ),
        }
    }

    /// Whether the volume step applies.
    pub fn has_step(self) -> bool {
        matches!(self, Self::VolumeUp | Self::VolumeDown) || self.turns()
    }

    /// The panel that a click opens. None = the click does the thing itself.
    pub fn panel(self) -> Option<WidgetPanel> {
        Some(match self {
            Self::Clock
            | Self::AnalogClock
            | Self::Date
            | Self::Calendar
            | Self::Week
            | Self::DayProgress
            | Self::MonthProgress
            | Self::YearProgress => WidgetPanel::Calendar,
            Self::WorldClock => WidgetPanel::World,
            Self::Volume | Self::VolumeMixer => WidgetPanel::Sound,
            Self::Microphone => WidgetPanel::Microphone,
            Self::NowPlaying => WidgetPanel::Media,
            Self::System
            | Self::Cpu
            | Self::Memory
            | Self::Gpu
            | Self::Network
            | Self::Storage
            | Self::Battery => WidgetPanel::System,
            Self::QuickSettings => WidgetPanel::Quick,
            Self::Brightness | Self::DisplaySettings => WidgetPanel::Display,
            Self::Weather => WidgetPanel::Weather,
            Self::Timer => WidgetPanel::Timer,
            Self::Stopwatch => WidgetPanel::Stopwatch,
            Self::Pomodoro => WidgetPanel::Pomodoro,
            Self::Todo => WidgetPanel::Todo,
            Self::Memo => WidgetPanel::Memo,
            _ => return None,
        })
    }

    /// Width of the widget on the dock for a height of 1. 1 = as wide as an icon.
    pub fn aspect(self) -> f32 {
        match self {
            Self::Clock => 1.9,
            Self::Date => 2.0,
            Self::Week => 4.0,
            Self::WorldClock => 2.1,
            Self::DayProgress | Self::MonthProgress | Self::YearProgress => 2.5,
            Self::Volume | Self::Brightness => 2.7,
            Self::NowPlaying => 4.7,
            Self::System => 2.2,
            Self::Network => 2.2,
            Self::Weather => 2.1,
            Self::Timer | Self::Stopwatch | Self::Pomodoro => 2.2,
            _ => 1.0,
        }
    }

    /// Whether a small, square form can be chosen.
    pub fn is_wide(self) -> bool {
        self.aspect() > 1.0
    }

    /// Whether it shows a place of [`crate::places`].
    pub fn has_place(self) -> bool {
        matches!(self, Self::WorldClock | Self::Weather)
    }

    /// Whether `Widget::minutes` applies.
    pub fn has_minutes(self) -> bool {
        self == Self::Timer
    }

    /// Whether the mouse wheel over the widget changes its value.
    pub fn turns(self) -> bool {
        matches!(self, Self::Volume | Self::VolumeMixer | Self::Microphone | Self::Brightness)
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
    /// Points of 100 for one click or one notch of the wheel. 0 = [`Widget::DEFAULT_STEP`].
    #[serde(deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub step: u32,
    /// `WorldClock` and `Weather`: the key of a [`crate::places::Place`].
    #[serde(deserialize_with = "lenient", skip_serializing_if = "String::is_empty")]
    pub place: String,
    /// `Timer`: minutes to count down. 0 = [`Widget::DEFAULT_MINUTES`].
    #[serde(deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub minutes: u32,
    /// The square form of a wide widget.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub compact: bool,
}

impl From<WidgetAction> for Widget {
    fn from(action: WidgetAction) -> Self {
        Widget { action: action.key().into(), ..Default::default() }
    }
}

impl Widget {
    pub const DEFAULT_STEP: u32 = 5;
    pub const STEPS: std::ops::RangeInclusive<u32> = 1..=20;
    pub const DEFAULT_MINUTES: u32 = 5;
    pub const MINUTES: std::ops::RangeInclusive<u32> = 1..=720;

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

    pub fn timer_minutes(&self) -> u32 {
        match self.minutes {
            0 => Self::DEFAULT_MINUTES,
            n => n.clamp(*Self::MINUTES.start(), *Self::MINUTES.end()),
        }
    }

    /// The chosen place. A world clock without one shows the first place of the list; the
    /// weather shows nothing, as asking for it goes to the internet.
    pub fn place(&self) -> Option<&'static crate::places::Place> {
        let chosen = crate::places::find(&self.place);
        match self.action() {
            Some(WidgetAction::WorldClock) => chosen.or(crate::places::PLACES.first()),
            _ => chosen,
        }
    }

    /// Width on the dock for a height of 1.
    pub fn aspect(&self) -> f32 {
        match self.action() {
            Some(a) if !self.compact => a.aspect(),
            _ => 1.0,
        }
    }

    pub fn label(&self) -> &'static str {
        self.action().map_or(tr("Unavailable Widget", "使用できないウィジェット"), WidgetAction::label)
    }
}

/// How widgets without a picture of their own look on the dock.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
#[serde(rename_all = "lowercase")]
pub enum WidgetLook {
    /// Clear tiles with signs in one color.
    #[default]
    Glass,
    /// Tiles in the color of the category.
    Color,
    /// Without a tile.
    Plain,
}

impl WidgetLook {
    pub const ALL: [Self; 3] = [Self::Glass, Self::Color, Self::Plain];

    pub fn label(self) -> &'static str {
        match self {
            Self::Glass => tr("Glass", "ガラス"),
            Self::Color => tr("Color", "カラー"),
            Self::Plain => tr("No Tile", "背景なし"),
        }
    }
}

/// Look of all widgets and of their panels. A widget can have a tile of its own: then the
/// background of its item counts instead.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct WidgetsConfig {
    #[serde(deserialize_with = "lenient")]
    pub look: WidgetLook,
    /// Color of the glass of tiles and panels. Empty: as light or dark as the dock.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// Opacity of the tiles in percent. None: what suits the look.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    pub opacity: Option<u8>,
    /// Radius of the corners in percent of the height. At 50 the ends are round.
    #[serde(deserialize_with = "lenient_corner")]
    pub corner: u8,
    /// Color of text and signs on the tiles. Empty: whatever can be read on them.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "String::is_empty")]
    pub text_color: String,
    /// Bend the live image of the desktop along the edge of the tiles.
    #[serde(deserialize_with = "lenient", skip_serializing_if = "is_default")]
    pub live_refraction: bool,
    /// Opacity of the glass of the panels, in percent.
    pub panel_opacity: u32,
}

fn lenient_corner<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    Ok(lenient::<D, Option<u8>>(d)?.unwrap_or(WidgetsConfig::CORNER))
}

impl Default for WidgetsConfig {
    fn default() -> Self {
        WidgetsConfig {
            look: WidgetLook::default(),
            color: String::new(),
            opacity: None,
            corner: Self::CORNER,
            text_color: String::new(),
            live_refraction: false,
            panel_opacity: 72,
        }
    }
}

impl WidgetsConfig {
    pub const CORNER: u8 = 32;

    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Opacity of the tiles in percent. `blurred`: what is behind them is blurred.
    pub fn tile_opacity(&self, blurred: bool) -> u8 {
        self.opacity.unwrap_or(match self.look {
            WidgetLook::Glass if blurred => 30,
            // The sharp text of a window below would mix with that of the tile.
            WidgetLook::Glass => 52,
            WidgetLook::Color => 86,
            WidgetLook::Plain => 0,
        })
    }

    /// The tile of all widgets, described like the background of an icon.
    /// `category`: its color, for the look that shows it. `blurred`: see `tile_opacity`.
    pub fn tile(&self, category: &str, blurred: bool) -> IconStyle {
        IconStyle {
            shape: if self.look == WidgetLook::Plain { IconShape::None } else { IconShape::Rounded },
            corner: self.corner,
            bg_color: if self.look == WidgetLook::Color { category.into() } else { self.color.clone() },
            bg_opacity: self.tile_opacity(blurred),
            glass: true,
            blur: true,
            live_refraction: self.live_refraction,
            shadow: true,
            ..IconStyle::default()
        }
    }

    pub(super) fn sanitize(&mut self) {
        self.panel_opacity = self.panel_opacity.min(100);
        self.opacity = self.opacity.map(|o| o.min(100));
        self.corner = self.corner.min(50);
        for color in [&mut self.color, &mut self.text_color] {
            if try_parse_color(color).is_none() {
                color.clear();
            }
        }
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
                .map(|a| {
                    let place = "osaka".into();
                    Item::widget(Widget { step: 7, place, minutes: 3, compact: true, ..a.into() })
                })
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
            place = 7
            minutes = "soon"
            compact = "yes"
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
        let expected = Widget::from(WidgetAction::VolumeUp);
        assert_eq!(cfg.items[3].widget, expected);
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
            // A clock is not a lock.
            let clock = |text: &str| text.to_lowercase().replace("clock", "");
            let text = clock(&format!("{} {} {}", a.key(), a.label(), a.hint()));
            for word in banned {
                assert!(!text.contains(word), "{word} in {text}");
                let is_clock = word == "lock" && a.category() == WidgetCategory::Clock;
                assert!(is_clock || !a.matches(word), "{word} finds {a:?}");
            }
        }
        for panel in WidgetPanel::ALL {
            let text = panel.label().to_lowercase().replace("clock", "");
            assert!(banned.iter().all(|word| !text.contains(word)), "{text}");
        }
    }

    #[test]
    fn wide_widgets_have_a_square_form_and_options_have_limits() {
        for a in WidgetAction::ALL {
            let mut w = Widget::from(a);
            assert!((1.0..=5.0).contains(&w.aspect()), "{a:?}");
            assert_eq!(w.aspect() > 1.0, a.is_wide());
            w.compact = true;
            assert_eq!(w.aspect(), 1.0);
        }
        assert_eq!(Widget::default().aspect(), 1.0);
        let timer = |minutes| Widget { minutes, ..WidgetAction::Timer.into() }.timer_minutes();
        assert_eq!((timer(0), timer(3), timer(u32::MAX)), (5, 3, 720));
        // Only the chosen city may be asked about on the internet.
        assert_eq!(Widget::from(WidgetAction::Weather).place(), None);
        assert_eq!(Widget::from(WidgetAction::WorldClock).place().unwrap().key, "tokyo");
        let osaka = Widget { place: "osaka".into(), ..WidgetAction::Weather.into() };
        assert_eq!(osaka.place().unwrap().key, "osaka");
        let gone = Widget { place: "atlantis".into(), ..WidgetAction::Weather.into() };
        assert_eq!(gone.place(), None);
    }

    #[test]
    fn the_common_look_is_kept_and_an_unknown_one_costs_nothing() {
        let text = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!text.contains("[widgets]"), "older versions see no change");
        let cfg = Config {
            widgets: WidgetsConfig {
                look: WidgetLook::Plain,
                color: "#102030".into(),
                opacity: Some(12),
                corner: 50,
                text_color: "#FFFFFF".into(),
                live_refraction: true,
                panel_opacity: 40,
            },
            ..Default::default()
        };
        let back = Config::from_toml(&toml::to_string_pretty(&cfg).unwrap()).unwrap();
        assert_eq!(back.widgets, cfg.widgets);
        let odd = Config::from_toml("[widgets]\nlook = \"velvet\"\npanel_opacity = 900").unwrap();
        assert_eq!(odd.widgets, WidgetsConfig { panel_opacity: 100, ..Default::default() });
        let odd = "[widgets]\ncolor = \"pink\"\nopacity = 101\ncorner = \"round\"\ntext_color = 7\nlive_refraction = \"yes\"";
        assert_eq!(Config::from_toml(odd).unwrap().widgets, WidgetsConfig { opacity: Some(100), ..Default::default() });
        let odd = "[widgets]\nopacity = -3\ncorner = 80";
        assert_eq!(Config::from_toml(odd).unwrap().widgets, WidgetsConfig { corner: 50, ..Default::default() });
    }

    #[test]
    fn the_common_tile_is_clear_glass_that_can_be_adjusted() {
        let mut look = WidgetsConfig::default();
        let tile = look.tile("#112233", true);
        // Follows the dock, and lets it shine through.
        assert_eq!((tile.shape, tile.bg_color.as_str()), (IconShape::Rounded, ""));
        assert!(tile.glass && tile.wants_blur() && !tile.wants_refraction() && tile.bg_opacity < 40);
        assert!((41..70).contains(&look.tile_opacity(false)), "denser over a sharp desktop");
        look.color = "#000000".into();
        look.opacity = Some(100);
        look.corner = 50;
        let tile = look.tile("#112233", true);
        assert_eq!((tile.bg_color.as_str(), tile.bg_opacity, tile.corner), ("#000000", 100, 50));
        look.opacity = Some(5);
        assert_eq!((look.tile_opacity(true), look.tile_opacity(false)), (5, 5), "a choice is a choice");
        look = WidgetsConfig { look: WidgetLook::Color, live_refraction: true, ..look };
        look.opacity = None;
        let tile = look.tile("#112233", true);
        assert_eq!(tile.bg_color, "#112233");
        assert!(tile.bg_opacity > 70 && tile.wants_refraction());
        look.look = WidgetLook::Plain;
        assert_eq!(look.tile("#112233", true).shape, IconShape::None);
    }

    #[test]
    fn every_panel_is_opened_by_a_widget() {
        for panel in WidgetPanel::ALL {
            assert!(WidgetAction::ALL.iter().any(|a| a.panel() == Some(panel)), "{panel:?}");
        }
        // Volume and display are handled on the dock, not in the settings of Windows.
        assert_eq!(WidgetAction::VolumeMixer.panel(), Some(WidgetPanel::Sound));
        assert_eq!(WidgetAction::DisplaySettings.panel(), Some(WidgetPanel::Display));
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
