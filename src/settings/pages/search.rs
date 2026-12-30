//! Search index and matcher for the settings window search bar.

use super::super::Page;
use crate::i18n::{Lang, current, fold};

/// (tab, English row label, Japanese row label, additional search words in both languages).
/// Those of the other languages are in their catalogs, by the English label.
pub const INDEX: &[(Page, &str, &str, &str)] = &[
    // Items
    (
        Page::Items,
        "Items",
        "アイテム",
        "add remove reorder app shortcut check path web url command keyboard hotkey keys powertoys widget group stack separator recycle bin scroll boundary 追加 削除 並べ替え アプリ ショートカット リンク先 パスを確認 コマンド ショートカットキー キーボード ウィジェット グループ スタック 区切り線 ごみ箱 スクロール境界",
    ),
    (
        Page::Widgets,
        "Add Widgets",
        "ウィジェットを追加",
        "gallery clock calendar date world clock weather forecast cpu memory gpu network battery storage brightness wifi bluetooth quick settings timer stopwatch pomodoro todo memo note keep awake dark mode 時計 カレンダー 日付 世界時計 天気 予報 メモリ ネットワーク 通信 バッテリー ストレージ 明るさ クイック設定 タイマー ストップウォッチ ポモドーロ やること メモ スリープ ダークモード 音量ミキサー volume sound mute microphone media play pause track window minimize maximize always on top snap desktop task view screenshot snip task manager mixer display deck ウィジェットを追加 音量 ミュート マイク メディア 再生 一時停止 曲 ウィンドウ 最小化 最大化 最前面 スナップ デスクトップ タスクビュー 画面の切り取り スクリーンショット タスクマネージャー ミキサー ディスプレイ デッキ",
    ),
    (
        Page::Widgets,
        "Tile Style",
        "タイルの見た目",
        "widget look liquid glass color no tile background ウィジェット リキッドグラス ガラス カラー 背景 色",
    ),
    (
        Page::Widgets,
        "Glass Color",
        "ガラスの色",
        "widget tile panel white black tint background ウィジェット タイル 操作パネル ホワイト ブラック 白 黒 背景",
    ),
    (
        Page::Widgets,
        "Tile Opacity",
        "タイルの不透明度",
        "widget transparent transparency clear glass background ウィジェット 透明度 透過 濃さ 背景",
    ),
    (
        Page::Widgets,
        "Tile Corners",
        "タイルの角の丸み",
        "widget corner radius round capsule ウィジェット 角丸 カプセル 形",
    ),
    (
        Page::Widgets,
        "Text and Signs",
        "文字とアイコンの色",
        "widget text color font sign white black ウィジェット 文字色 ホワイト ブラック 白 黒",
    ),
    (
        Page::Widgets,
        "Bend the Desktop",
        "背後をぼかして屈折",
        "widget liquid glass live refraction blur frosted ウィジェット リキッドグラス リアルタイム屈折 ぼかし すりガラス",
    ),
    (
        Page::Widgets,
        "Own look for this widget",
        "このウィジェットだけ見た目を変える",
        "individual override background shape color opacity ウィジェットごと 個別 背景 形 色 不透明度",
    ),
    (
        Page::Widgets,
        "Panel Opacity",
        "操作パネルの濃さ",
        "widget panel transparent opaque glass popup ウィジェット パネル 透過 透明 不透明度",
    ),
    (
        Page::Widgets,
        "City",
        "都市",
        "weather world clock place location time zone 天気 世界時計 場所 地域 時差",
    ),
    (
        Page::Items,
        "Shown On",
        "表示するデッキ",
        "deck shared all decks this deck only start end move copy 共通 全デッキ このデッキのみ 先頭 末尾 移動 コピー",
    ),
    (
        Page::Items,
        "Resolve Shortcut Target",
        "ショートカットの参照先を直接登録",
        "lnk shortcut target arguments description copy リンク先 引数 説明 コピー",
    ),
    (
        Page::Items,
        "Lock on dock",
        "ドック上でロック",
        "lock fix prevent drag delete ロック アイテムのロック 固定 誤操作 移動 削除",
    ),
    (
        Page::Items,
        "Customize icon image",
        "アイコン画像を個別に設定",
        "Customize look for this icon per-item override appearance color scale opacity このアイコンだけ見た目を変える アイテムごと 色 大きさ 不透明度",
    ),
    (
        Page::Items,
        "Customize icon background",
        "アイコン背景を個別に設定",
        "per-item override appearance shape color glass padding shadow アイテムごと 見た目 形 色 ガラス 余白 影",
    ),
    // Folder stacks (rows of the item editor)
    (
        Page::Items,
        "View style",
        "表示方法",
        "stack group auto fan grid list スタック グループ 自動 ファン グリッド リスト 一覧",
    ),
    (
        Page::Items,
        "Show in stack",
        "表示する対象",
        "stack filter files only folders only スタック 絞り込み ファイルのみ フォルダのみ",
    ),
    (
        Page::Items,
        "File extensions",
        "ファイルの拡張子",
        "stack filter type pdf xlsx png スタック 絞り込み 種類",
    ),
    (
        Page::Items,
        "Sort by",
        "並べ替え",
        "stack order name date modified type size ascending descending newest スタック 並び順 名前 更新日時 種類 サイズ 昇順 降順 新しい順",
    ),
    (
        Page::Items,
        "Folders first",
        "フォルダを先に表示",
        "stack order sort スタック 並び順 並べ替え",
    ),
    (
        Page::Items,
        "Click on a subfolder",
        "サブフォルダのクリック",
        "stack browse navigate folder explorer breadcrumb back スタック内で移動 階層 パンくず 戻る エクスプローラー",
    ),
    (
        Page::Items,
        "List columns",
        "リストに表示する情報",
        "stack list date modified size スタック リスト 更新日時 サイズ",
    ),
    // Icons: size, hover, labels, common look, click, motion
    (Page::Icons, "Icon size", "アイコンのサイズ", "size 大きさ"),
    (
        Page::Icons,
        "Icon spacing",
        "アイコンの間隔",
        "spacing gap スペース",
    ),
    (
        Page::Icons,
        "Base opacity",
        "基本の不透明度",
        "opacity transparency アイコンの不透明度 透明度",
    ),
    (
        Page::Icons,
        "Opaque while zoomed",
        "ズーム中は不透明にする",
        "zoom opacity 拡大 透明度",
    ),
    (
        Page::Icons,
        "Zoom effect",
        "ズーム効果",
        "magnify hover bubble plateau preview animation 拡大 マウスオーバー ホバー 魚眼 バブル プラトー プレビュー アニメーション",
    ),
    (
        Page::Icons,
        "Zoomed size",
        "ズーム時のサイズ",
        "magnify 拡大",
    ),
    (Page::Icons, "Zoom span", "ズームの幅", "width magnify 拡大"),
    (
        Page::Icons,
        "Zoom duration",
        "ズームの速さ",
        "speed animation 拡大 アニメーション",
    ),
    (
        Page::Icons,
        "Glow",
        "グロー",
        "hover light effect 光 発光 ホバー マウスオーバー 視覚効果",
    ),
    (
        Page::Icons,
        "Show labels",
        "名前を表示",
        "label title on hover always show never show ラベル タイトル ホバー時のみ 常に表示 常に非表示",
    ),
    (
        Page::Icons,
        "Font",
        "フォント",
        "typeface family label 書体 文字 ラベル",
    ),
    (
        Page::Icons,
        "Font size",
        "文字の大きさ",
        "label size サイズ ラベル",
    ),
    (
        Page::Icons,
        "Text color",
        "文字の色",
        "label color 色 ラベル",
    ),
    (
        Page::Icons,
        "Outline",
        "縁取り",
        "stroke label アウトライン ラベル",
    ),
    (
        Page::Icons,
        "Text shadow",
        "文字の影",
        "shadow label シャドウ ラベル",
    ),
    (
        Page::Icons,
        "Background shape",
        "背景の形",
        "plate rounded circle square hexagon diamond squircle common 見た目 形 角丸 円 正方形 六角形 ダイヤ スクワークル 共通",
    ),
    (
        Page::Icons,
        "Background color",
        "背景の色",
        "plate gradient 見た目 色 グラデーション",
    ),
    (
        Page::Icons,
        "Border",
        "枠線",
        "plate stroke 見た目 ボーダー",
    ),
    (
        Page::Icons,
        "Glass finish",
        "ガラスの質感",
        "liquid glass reflection 見た目 リキッドグラス 反射",
    ),
    (
        Page::Icons,
        "Background blur",
        "背景のぼかし",
        "blur frosted liquid glass icon 見た目 ブラー すりガラス リキッドグラス アイコン",
    ),
    (
        Page::Icons,
        "Live icon refraction",
        "アイコンのリアルタイム屈折",
        "live refraction liquid glass plate リキッドグラス 背景 共通の見た目",
    ),
    (
        Page::Icons,
        "Image scale",
        "画像の大きさ",
        "size scale 見た目 サイズ スケール",
    ),
    (
        Page::Icons,
        "Image opacity",
        "画像の不透明度",
        "transparency opacity 見た目 透明度",
    ),
    (
        Page::Icons,
        "Color",
        "色",
        "monochrome tint 見た目 単色 モノクロ",
    ),
    (
        Page::Icons,
        "Click effect",
        "クリック時の効果",
        "launch animation bounce pulse flash zoom preview 起動 アニメーション バウンド 跳ねる パルス フラッシュ ズーム プレビュー",
    ),
    (
        Page::Icons,
        "Effect strength",
        "効果の強さ",
        "launch animation 起動 アニメーション",
    ),
    (
        Page::Icons,
        "Effect duration",
        "効果の速さ",
        "launch speed animation 起動 アニメーション",
    ),
    (
        Page::Icons,
        "Bounce count",
        "跳ねる回数",
        "bounce repeat バウンド",
    ),
    (
        Page::Icons,
        "Stack / group open effect",
        "スタック・グループを開く効果",
        "stack group fly animation preview スタック グループ アニメーション 飛び出す プレビュー",
    ),
    (
        Page::Icons,
        "Stack / group open duration",
        "スタック・グループを開く速さ",
        "stack group speed animation スタック グループ アニメーション",
    ),
    (
        Page::Icons,
        "Add / remove animation",
        "追加・削除のアニメーション",
        "add remove preview 追加 削除 プレビュー",
    ),
    (
        Page::Icons,
        "Reorder animation",
        "並べ替えのアニメーション",
        "move glide preview 移動 プレビュー",
    ),
    // Dock: position, scrolling, showing and hiding, fullscreen, background
    (
        Page::Running,
        "Show running indicator",
        "起動中の印を表示",
        "running indicator open apps windows 起動中 実行中 インジケーター 印",
    ),
    (
        Page::Running,
        "Indicator shape",
        "印の形",
        "dot line pill ring triangle badge glow highlight 点 線 カプセル リング 三角形 バッジ",
    ),
    (
        Page::Running,
        "Indicator position",
        "印の位置",
        "side edge center top bottom left right 位置 端 中央 上下左右",
    ),
    (
        Page::Running,
        "Draw inside the icon",
        "アイコンの内側に描く",
        "inside overlay 内側 重ねる",
    ),
    (
        Page::Running,
        "Indicator color",
        "印の色",
        "theme fixed icon color テーマ 固定色 アイコン",
    ),
    (
        Page::Running,
        "Fixed color",
        "固定の色",
        "custom color hex 指定色",
    ),
    (
        Page::Running,
        "Indicator opacity",
        "印の不透明度",
        "opacity transparency 透明度",
    ),
    (Page::Running, "Indicator size", "印の大きさ", "size サイズ"),
    (
        Page::Running,
        "Indicator gap",
        "印との間隔",
        "gap spacing すき間",
    ),
    (
        Page::Running,
        "Mark the active window",
        "前面のウィンドウを示す",
        "active foreground 前面 アクティブ",
    ),
    (
        Page::Running,
        "Mark minimized windows",
        "最小化中も示す",
        "minimized 最小化",
    ),
    (
        Page::Running,
        "Show window count",
        "ウィンドウ数を表示",
        "count badge number 件数 数",
    ),
    (
        Page::Running,
        "Manage windows",
        "ウィンドウを操作",
        "management activate minimize list cycle shift click launch 操作 手前 最小化 一覧 切り替え Shift 起動",
    ),
    (
        Page::Running,
        "Click action",
        "クリック時の動作",
        "launch activate toggle list cycle shift multiple 起動 表示 最小化 一覧 切り替え 複数のとき一覧",
    ),
    (
        Page::Running,
        "Minimized windows",
        "最小化中のウィンドウ",
        "registered group unregistered minimized 登録 専用グループ 未登録 最小化",
    ),
    (
        Page::Running,
        "Current monitor only",
        "今のモニターだけ",
        "monitor display モニター 画面",
    ),
    (
        Page::Running,
        "Minimized windows only",
        "最小化中だけ",
        "only minimized 最小化のみ",
    ),
    (
        Page::Running,
        "Open list on hover",
        "ホバーで一覧を開く",
        "hover delay preview ホバー 待ち時間",
    ),
    (
        Page::Running,
        "Hover delay",
        "ホバーまでの時間",
        "hover ms delay ホバー ミリ秒",
    ),
    (
        Page::Running,
        "Hover only for multiple windows",
        "複数のときだけホバー",
        "hover multiple 複数",
    ),
    (
        Page::Running,
        "List style",
        "一覧の表示",
        "text details strip grid icons thumbnail lightweight テキスト 詳細 サムネイル グリッド アイコン 軽量",
    ),
    (
        Page::Running,
        "List color",
        "一覧の色",
        "window list glass color tint ウィンドウ一覧 ガラス 色",
    ),
    (
        Page::Running,
        "List opacity",
        "一覧の不透明度",
        "window list glass transparent opacity ウィンドウ一覧 ガラス 濃さ 透過 透明",
    ),
    (
        Page::Running,
        "List icon size",
        "一覧のアイコンサイズ",
        "icon size list アイコン 大きさ",
    ),
    (
        Page::Running,
        "Thumbnail size",
        "サムネイルの大きさ",
        "thumbnail preview サムネイル",
    ),
    (
        Page::Running,
        "List spacing",
        "一覧の間隔",
        "spacing gap 間隔",
    ),
    (
        Page::Running,
        "Items per page",
        "1 ページの件数",
        "limit page 件数 ページ",
    ),
    (Page::Running, "Columns", "列数", "columns grid 列"),
    (
        Page::Running,
        "Show titles",
        "タイトルを表示",
        "title window name タイトル 名前",
    ),
    (
        Page::Running,
        "Close button",
        "閉じるボタン",
        "close window 閉じる",
    ),
    (
        Page::Running,
        "Sort windows",
        "並べ替え",
        "recent title minimized sort 最近 タイトル 最小化",
    ),
    (
        Page::Dock,
        "Monitor",
        "モニター",
        "display screen position ディスプレイ 画面 位置",
    ),
    (
        Page::Dock,
        "Screen edge",
        "画面の端",
        "top bottom left right position 上 下 左 右 位置",
    ),
    (
        Page::Dock,
        "Alignment",
        "配置",
        "center offset position 中央 寄せ 位置",
    ),
    (
        Page::Dock,
        "Edge offset",
        "端からの距離",
        "margin offset position オフセット 位置",
    ),
    (
        Page::Dock,
        "Avoid taskbar",
        "タスクバーを避ける",
        "work area position 作業領域 位置",
    ),
    (
        Page::Dock,
        "When many items",
        "アイテムが多いとき",
        "scroll horizontal max visible limit スクロール 横スクロール 一度に表示する数 最大 上限",
    ),
    (
        Page::Dock,
        "Max visible items",
        "一度に表示する数",
        "scroll wheel limit 最大 スクロール 横スクロール ホイール 上限",
    ),
    (
        Page::Dock,
        "Pinned end icons",
        "端に固定するアイコン",
        "scroll fixed range boundary スクロール 固定 範囲 境界 可動範囲",
    ),
    (
        Page::Dock,
        "Scroll controls",
        "スクロール操作",
        "scroll buttons cursor wheel tilt スクロール ボタン マウスカーソル ホイール 左右 チルト",
    ),
    (
        Page::Dock,
        "Scroll duration",
        "スクロールの速さ",
        "scroll speed animation preview スクロール アニメーション プレビュー",
    ),
    (
        Page::Dock,
        "Layering",
        "重なり順",
        "z-order topmost desktop 最前面 手前 デスクトップ",
    ),
    (
        Page::Dock,
        "Pop up on mouseover",
        "手前に出す",
        "popup mouseover ポップアップ",
    ),
    (
        Page::Dock,
        "Stay visible on Show desktop",
        "デスクトップの表示中も表示",
        "win+d always on bottom layering minimize all 常に奥 重なり順 最小化",
    ),
    (
        Page::Dock,
        "Auto-hide",
        "自動的に隠す",
        "hide autohide 非表示 オートハイド",
    ),
    (
        Page::Dock,
        "Auto-hide delay",
        "隠すまでの待ち時間",
        "delay autohide 遅延 自動的に隠す",
    ),
    (
        Page::Dock,
        "Toggle hotkey",
        "表示切り替えキー",
        "hotkey shortcut ホットキー ショートカットキー",
    ),
    (
        Page::Dock,
        "Show / hide effect",
        "表示・非表示の効果",
        "autohide slide fade zoom preview animation 自動的に隠す スライド フェード ズーム プレビュー アニメーション",
    ),
    (
        Page::Dock,
        "Show / hide duration",
        "表示・非表示の速さ",
        "autohide speed animation 自動的に隠す アニメーション",
    ),
    (
        Page::Dock,
        "When an app is fullscreen",
        "フルスクリーンのとき",
        "disable hide move another monitor display game video 無効 隠す 移動 別のモニター ディスプレイ ゲーム 動画 全画面",
    ),
    (
        Page::Dock,
        "Monitor during fullscreen",
        "フルスクリーン中のモニター",
        "another display second screen 別のモニター ディスプレイ 表示先 全画面",
    ),
    (
        Page::Dock,
        "Excluded apps",
        "除外するアプリ",
        "ignore exception process running fullscreen 例外 プロセス 実行中 フルスクリーン",
    ),
    (
        Page::Dock,
        "Background type",
        "背景の種類",
        "none transparent theme skin glass liquid glass 背景なし 透明 テーマ スキン ガラス リキッドグラス なし",
    ),
    (
        Page::Dock,
        "Skin",
        "スキン",
        "theme background reload folder テーマ 背景 読み込み 再読み込み 更新 フォルダ",
    ),
    (
        Page::Dock,
        "Background opacity",
        "背景の不透明度",
        "opacity transparency 透明度",
    ),
    (
        Page::Dock,
        "Theme",
        "テーマ",
        "light dark none ライト ダーク 明るい 暗い 背景なし",
    ),
    (
        Page::Dock,
        "Glass tint opacity",
        "ガラスの濃さ",
        "tint opacity transparency 透明度 不透明度 色",
    ),
    (Page::Dock, "Glass color", "ガラスの色", "tint color 色"),
    (
        Page::Dock,
        "Background blur",
        "背景のぼかし",
        "blur acrylic dock ブラー アクリル ドック",
    ),
    (
        Page::Dock,
        "Live refraction",
        "リアルタイム屈折",
        "liquid glass backdrop real-time 背景 リキッドグラス ガラス",
    ),
    (
        Page::Dock,
        "Corner radius",
        "角の丸み",
        "rounded radius 角丸",
    ),
    (
        Page::Dock,
        "Rim brightness",
        "縁の明るさ",
        "border rim 枠線 ボーダー",
    ),
    (
        Page::Dock,
        "Highlight",
        "光の反射",
        "gloss highlight ハイライト",
    ),
    (Page::Dock, "Shadow", "影", "drop shadow シャドウ"),
    (
        Page::Dock,
        "Reflection",
        "反射",
        "mirror reflection effect リフレクション 鏡 視覚効果",
    ),
    // Decks
    (
        Page::Decks,
        "Decks",
        "デッキ",
        "create new duplicate rename reorder order delete remove undo redo switch 作成 新規 複製 名前 改名 並べ替え 順番 削除 元に戻す やり直す 切り替え",
    ),
    (
        Page::Decks,
        "Transition scope",
        "切り替え範囲",
        "deck items only entire dock motion animation 中央のみ ドック全体 モーション アニメーション デッキ",
    ),
    (
        Page::Decks,
        "Motion",
        "モーション",
        "transition animation effect slide crossfade zoom wave flip card stack revolver lift carousel none 切り替え アニメーション 効果 スライド クロスフェード ズーム ウェーブ フリップ カード リボルバー リフト カルーセル なし",
    ),
    (
        Page::Decks,
        "Transition time",
        "切り替えの時間",
        "duration speed milliseconds motion 速さ 長さ ミリ秒 モーション",
    ),
    (
        Page::Decks,
        "Include shared items",
        "共通アイコンも表示",
        "entire dock shared icons ドック全体 共通アイテム",
    ),
    (
        Page::Decks,
        "Preview",
        "プレビュー",
        "motion transition sample test モーション 切り替え 見本 試す",
    ),
    (
        Page::Decks,
        "Wheel over the dock",
        "ドック上のホイール",
        "mouse wheel shift ctrl alt modifier reverse switch change マウス ホイール 修飾キー 逆 切り替え",
    ),
    (
        Page::Decks,
        "Show the deck name",
        "デッキ名を表示",
        "label notice switch 名前 切り替え",
    ),
    (
        Page::Decks,
        "Deck hotkeys",
        "デッキのショートカットキー",
        "hotkey keyboard shortcut previous next switch キーボード ホットキー 前 次 切り替え",
    ),
    // General
    (
        Page::General,
        "Language",
        "言語",
        "english japanese locale ui 英語 日本語 表示言語",
    ),
    (
        Page::General,
        "Settings theme",
        "設定画面のテーマ",
        "light dark ライト ダーク",
    ),
    (
        Page::General,
        "Automatic Shortcut Resolution",
        "ショートカットの自動解決",
        "lnk resolve target copy reference original automatic リンク先 参照先 コピー 元ファイル 自動判定",
    ),
    (
        Page::General,
        "Convert existing shortcuts",
        "既存ショートカットの一括変換",
        "lnk preview conversion batch group backup プレビュー グループ 退避",
    ),
    (
        Page::General,
        "Translucent window (glass effect)",
        "背景を透過する（ガラス効果）",
        "settings window transparent blur acrylic 設定画面 透明 透過 ぼかし ブラー アクリル",
    ),
    (
        Page::General,
        "Start with Windows",
        "Windows の起動時に起動",
        "startup autostart スタートアップ 自動起動",
    ),
    (
        Page::General,
        "Lightweight Mode",
        "軽量モード",
        "performance cpu gpu animations パフォーマンス 重い 負荷 アニメーション",
    ),
    (
        Page::General,
        "Import from RocketDock",
        "RocketDock から移行",
        "import migrate 取り込み インポート",
    ),
    (
        Page::General,
        "Config file",
        "設定ファイル",
        "folder backup back up restore history フォルダ バックアップ 退避 復元 履歴",
    ),
    (
        Page::General,
        "Reset All to Defaults",
        "すべて初期設定に戻す",
        "reset リセット",
    ),
    (
        Page::General,
        "Licenses",
        "ライセンス",
        "mit third-party icon library copyright version releases update diagnostics アイコンライブラリ サードパーティ 著作権 バージョン リリース 更新 診断情報",
    ),
];

/// Entries of the index that match the search words.
pub fn search(query: &str) -> Vec<(Page, &'static str)> {
    search_in(query, current())
}

fn search_in(query: &str, lang: Lang) -> Vec<(Page, &'static str)> {
    let words: Vec<String> = query.split_whitespace().map(fold).collect();
    if words.is_empty() {
        return Vec::new();
    }
    INDEX
        .iter()
        .filter(|(page, en, ja, more)| {
            let own = lang.catalog().and_then(|c| c.search.get(*en)).map_or("", String::as_str);
            let hay = fold(&format!("{} {} {} {} {} {}", page.label(), en, ja, more, lang.text(en, ja), own));
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(p, en, ja, _)| (*p, lang.text(en, ja)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_discoverable_in_the_languages_of_the_catalogs() {
        for (lang, query, row) in [
            (Lang::ZhCn, "自动隐藏", "自动隐藏"),
            (Lang::ZhCn, "天气", "添加小组件"),
            (Lang::ZhCn, "备份", "配置文件"),
            (Lang::ZhCn, "简体中文", "语言"),
            (Lang::Ko, "자동 숨기기", "자동 숨기기"),
            (Lang::Ko, "날씨", "위젯 추가"),
            (Lang::Ko, "백업", "설정 파일"),
            (Lang::Ko, "한국어", "언어"),
            (Lang::Tr, "otomatik gizle", "Otomatik gizle"),
            // Without the Turkish letters, and with their capitals.
            (Lang::Tr, "gecis suresi", "Geçiş süresi"),
            (Lang::Tr, "GEÇİŞ SÜRESİ", "Geçiş süresi"),
            (Lang::Tr, "hava durumu", "Widget Ekle"),
            (Lang::Tr, "yedek", "Yapılandırma dosyası"),
            (Lang::Tr, "language", "Dil"),
        ] {
            let found = search_in(query, lang);
            assert!(found.iter().any(|(_, name)| *name == row), "{query}: {found:?}");
        }
    }

    #[test]
    fn catalogs_have_words_only_for_rows_that_exist() {
        for lang in Lang::ALL {
            for row in lang.catalog().iter().flat_map(|catalog| catalog.search.keys()) {
                assert!(INDEX.iter().any(|(_, en, ..)| en == row), "{}: {row}", lang.code());
            }
        }
    }

    #[test]
    fn shortcut_actions_are_discoverable_in_both_languages() {
        for (query, tab) in [
            ("Automatic Shortcut Resolution", Page::General),
            ("ショートカットの自動解決", Page::General),
            ("Resolve Shortcut Target", Page::Items),
            ("参照先を直接登録", Page::Items),
            ("convert existing shortcuts", Page::General),
            ("一括変換", Page::General),
        ] {
            assert!(
                search(query).iter().any(|(page, _)| *page == tab),
                "{query}"
            );
        }
    }

    #[test]
    fn decks_motions_and_widgets_are_discoverable_in_both_languages() {
        for (query, tab) in [
            ("デッキ", Page::Decks),
            ("deck", Page::Decks),
            ("モーション", Page::Decks),
            ("motion", Page::Decks),
            ("リボルバー", Page::Decks),
            ("carousel", Page::Decks),
            ("切り替え範囲", Page::Decks),
            ("transition scope", Page::Decks),
            ("ウィジェット", Page::Widgets),
            ("widget", Page::Widgets),
            ("widgets", Page::Widgets),
            ("音量", Page::Widgets),
            ("volume", Page::Widgets),
            ("カレンダー", Page::Widgets),
            ("weather city", Page::Widgets),
            ("タイルの見た目", Page::Widgets),
            ("panel opacity", Page::Widgets),
            ("リキッドグラス", Page::Widgets),
            ("透明度 ウィジェット", Page::Widgets),
            ("widget white", Page::Widgets),
            ("個別 背景", Page::Widgets),
            ("全デッキ", Page::Items),
            ("shared", Page::Items),
        ] {
            assert!(search(query).iter().any(|(page, _)| *page == tab), "{query}");
        }
    }

    #[test]
    fn search_labels_are_bilingual_and_recovery_is_discoverable() {
        for (_, en, ja, _) in INDEX {
            assert!(
                !en.trim().is_empty() && !ja.trim().is_empty(),
                "{en} / {ja}"
            );
        }
        for word in [
            "backup",
            "restore",
            "復元",
            "退避",
            "リリース",
            "releases",
            "diagnostics",
            "診断",
        ] {
            assert!(search(word).iter().any(|(page, _)| *page == Page::General));
        }
    }

    #[test]
    fn folder_stack_settings_are_discoverable_in_both_languages() {
        for (query, label) in [
            ("newest", "Sort by"),
            ("更新日時", "Sort by"),
            ("xlsx", "File extensions"),
            ("拡張子", "File extensions"),
            ("ファイルのみ", "Show in stack"),
            ("folders first", "Folders first"),
            ("スタック内で移動", "Click on a subfolder"),
            ("breadcrumb", "Click on a subfolder"),
            ("リスト", "View style"),
            ("サイズ", "List columns"),
        ] {
            let ja = INDEX.iter().find(|entry| entry.1 == label).unwrap().2;
            let found = search(query);
            let hit = |(page, name): &(Page, &str)| *page == Page::Items && [label, ja].contains(name);
            assert!(found.iter().any(hit), "{query}");
        }
    }

    #[test]
    fn running_settings_are_discoverable_in_both_languages() {
        for query in [
            "running indicator",
            "Shift click",
            "hover delay",
            "thumbnail lightweight",
            "起動中の印",
            "複数のとき一覧",
            "軽量",
            "ホバーまでの時間",
            "window list transparent",
            "一覧の色",
            "透過",
        ] {
            assert!(
                search(query).iter().any(|(page, _)| *page == Page::Running),
                "{query}"
            );
        }
    }
}
