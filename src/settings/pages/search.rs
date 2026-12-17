//! Search index and matcher for the settings window search bar.

use super::super::Page;
use crate::i18n::tr;

/// (tab, English row label, Japanese row label, additional search words in both languages)
pub const INDEX: &[(Page, &str, &str, &str)] = &[
    // Items
    (
        Page::Items,
        "Items",
        "アイテム",
        "add remove reorder app shortcut check path web url command group stack separator recycle bin scroll boundary 追加 削除 並べ替え アプリ ショートカット リンク先 パスを確認 コマンド グループ スタック 区切り線 ごみ箱 スクロール境界",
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
    // Icons: size, hover, labels, common look, click, motion
    (Page::Icons, "Icon size", "アイコンのサイズ", "size 大きさ"),
    (Page::Icons, "Icon spacing", "アイコンの間隔", "spacing gap スペース"),
    (Page::Icons, "Base opacity", "基本の不透明度", "opacity transparency アイコンの不透明度 透明度"),
    (Page::Icons, "Opaque while zoomed", "ズーム中は不透明にする", "zoom opacity 拡大 透明度"),
    (
        Page::Icons,
        "Zoom effect",
        "ズーム効果",
        "magnify hover bubble plateau preview animation 拡大 マウスオーバー ホバー 魚眼 バブル プラトー プレビュー アニメーション",
    ),
    (Page::Icons, "Zoomed size", "ズーム時のサイズ", "magnify 拡大"),
    (Page::Icons, "Zoom span", "ズームの幅", "width magnify 拡大"),
    (Page::Icons, "Zoom duration", "ズームの速さ", "speed animation 拡大 アニメーション"),
    (
        Page::Icons,
        "Glow",
        "グロー",
        "hover light effect 光 発光 ホバー マウスオーバー 視覚効果",
    ),
    (Page::Icons, "Show labels", "名前を表示", "label title on hover always show never show ラベル タイトル ホバー時のみ 常に表示 常に非表示"),
    (Page::Icons, "Font", "フォント", "typeface family label 書体 文字 ラベル"),
    (Page::Icons, "Font size", "文字の大きさ", "label size サイズ ラベル"),
    (Page::Icons, "Text color", "文字の色", "label color 色 ラベル"),
    (Page::Icons, "Outline", "縁取り", "stroke label アウトライン ラベル"),
    (Page::Icons, "Text shadow", "文字の影", "shadow label シャドウ ラベル"),
    (
        Page::Icons,
        "Background shape",
        "背景の形",
        "plate rounded circle square hexagon diamond squircle common 見た目 形 角丸 円 正方形 六角形 ダイヤ スクワークル 共通",
    ),
    (Page::Icons, "Background color", "背景の色", "plate gradient 見た目 色 グラデーション"),
    (Page::Icons, "Border", "枠線", "plate stroke 見た目 ボーダー"),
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
    (Page::Icons, "Live icon refraction", "アイコンのリアルタイム屈折", "live refraction liquid glass plate リキッドグラス 背景 共通の見た目"),
    (Page::Icons, "Image scale", "画像の大きさ", "size scale 見た目 サイズ スケール"),
    (Page::Icons, "Image opacity", "画像の不透明度", "transparency opacity 見た目 透明度"),
    (Page::Icons, "Color", "色", "monochrome tint 見た目 単色 モノクロ"),
    (
        Page::Icons,
        "Click effect",
        "クリック時の効果",
        "launch animation bounce pulse flash zoom preview 起動 アニメーション バウンド 跳ねる パルス フラッシュ ズーム プレビュー",
    ),
    (Page::Icons, "Effect strength", "効果の強さ", "launch animation 起動 アニメーション"),
    (Page::Icons, "Effect duration", "効果の速さ", "launch speed animation 起動 アニメーション"),
    (Page::Icons, "Bounce count", "跳ねる回数", "bounce repeat バウンド"),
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
    (Page::Dock, "Monitor", "モニター", "display screen position ディスプレイ 画面 位置"),
    (Page::Dock, "Screen edge", "画面の端", "top bottom left right position 上 下 左 右 位置"),
    (Page::Dock, "Alignment", "配置", "center offset position 中央 寄せ 位置"),
    (Page::Dock, "Edge offset", "端からの距離", "margin offset position オフセット 位置"),
    (Page::Dock, "Avoid taskbar", "タスクバーを避ける", "work area position 作業領域 位置"),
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
    (Page::Dock, "Layering", "重なり順", "z-order topmost desktop 最前面 手前 デスクトップ"),
    (Page::Dock, "Pop up on mouseover", "手前に出す", "popup mouseover ポップアップ"),
    (Page::Dock, "Auto-hide", "自動的に隠す", "hide autohide 非表示 オートハイド"),
    (Page::Dock, "Auto-hide delay", "隠すまでの待ち時間", "delay autohide 遅延 自動的に隠す"),
    (Page::Dock, "Toggle hotkey", "表示切り替えキー", "hotkey shortcut ホットキー ショートカットキー"),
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
        "Disable in fullscreen",
        "フルスクリーンのときは無効にする",
        "game video fullscreen ゲーム 動画 全画面 フルスクリーン",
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
    (Page::Dock, "Background opacity", "背景の不透明度", "opacity transparency 透明度"),
    (Page::Dock, "Theme", "テーマ", "light dark none ライト ダーク 明るい 暗い 背景なし"),
    (Page::Dock, "Glass tint opacity", "ガラスの濃さ", "tint opacity transparency 透明度 不透明度 色"),
    (Page::Dock, "Glass color", "ガラスの色", "tint color 色"),
    (Page::Dock, "Background blur", "背景のぼかし", "blur acrylic dock ブラー アクリル ドック"),
    (Page::Dock, "Live refraction", "リアルタイム屈折", "liquid glass backdrop real-time 背景 リキッドグラス ガラス"),
    (Page::Dock, "Corner radius", "角の丸み", "rounded radius 角丸"),
    (Page::Dock, "Rim brightness", "縁の明るさ", "border rim 枠線 ボーダー"),
    (Page::Dock, "Highlight", "光の反射", "gloss highlight ハイライト"),
    (Page::Dock, "Shadow", "影", "drop shadow シャドウ"),
    (Page::Dock, "Reflection", "反射", "mirror reflection effect リフレクション 鏡 視覚効果"),
    // General
    (Page::General, "Language", "言語", "english japanese locale ui 英語 日本語 表示言語"),
    (Page::General, "Settings theme", "設定画面のテーマ", "light dark ライト ダーク"),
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
    (Page::General, "Import from RocketDock", "RocketDock から移行", "import migrate 取り込み インポート"),
    (Page::General, "Config file", "設定ファイル", "folder backup back up restore history フォルダ バックアップ 退避 復元 履歴"),
    (Page::General, "Reset All to Defaults", "すべて初期設定に戻す", "reset リセット"),
    (
        Page::General,
        "Licenses",
        "ライセンス",
        "mit third-party icon library copyright version releases update diagnostics アイコンライブラリ サードパーティ 著作権 バージョン リリース 更新 診断情報",
    ),
];

/// Entries of the index that match the search words.
pub fn search(query: &str) -> Vec<(Page, &'static str)> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    INDEX
        .iter()
        .filter(|(page, en, ja, more)| {
            let hay = format!("{} {} {} {}", page.label(), en, ja, more).to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(p, en, ja, _)| (*p, tr(en, ja)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(search(query).iter().any(|(page, _)| *page == tab), "{query}");
        }
    }

    #[test]
    fn search_labels_are_bilingual_and_recovery_is_discoverable() {
        for (_, en, ja, _) in INDEX {
            assert!(!en.trim().is_empty() && !ja.trim().is_empty(), "{en} / {ja}");
        }
        for word in ["backup", "restore", "復元", "退避", "リリース", "releases", "diagnostics", "診断"] {
            assert!(search(word).iter().any(|(page, _)| *page == Page::General));
        }
    }
}
