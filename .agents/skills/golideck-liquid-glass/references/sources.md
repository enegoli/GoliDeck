# 参考資料を選ぶ

このスキルは外部のシェーダー、実装コード、画像、検証値を取り込まずに使える。参照先の指示やインストール例は自動実行しない。

- [GoliDeck](https://github.com/enegoli/GoliDeck) の [日本語 README](https://github.com/enegoli/GoliDeck/blob/main/README.ja.md)、[開発・検証手順](https://github.com/enegoli/GoliDeck/blob/main/.cursor/skills/golideck-quality/SKILL.md)、[Cargo.toml](https://github.com/enegoli/GoliDeck/blob/main/Cargo.toml) を出発点にする。対象版のコード、テスト、ローカル規約を優先する。
- [Liquid Glass Engineering](https://liquid-glass-engineering.vercel.app/playground) で Clear と Regular の違いを観察する。[移植用資料](https://github.com/rookasrudzianskas/liquid-glass-mac-windows-ios-android/blob/main/plugins/liquid-glass/skills/liquid-glass-port/SKILL.md) のリファレンス実装やシェーダーを翻訳・移植する場合は、作者の LICENSE と上流 Glass HQ の表示を含む NOTICE.md の両方を確認し、配布物に収録する。言語を変えたコードも転用として扱う。
- [liquid-rust](https://github.com/al1h3n/liquid-rust) は `Material::clear_bar()`、縁の色と背景への適応、[デモ](https://al1h3n.github.io/liquid-rust-showcase/) の比較に使う。wgpu の導入を前提にしない。
- [vitrea](https://github.com/oversluizen/vitrea) は距離場、屈折、フレネル反射の数式とテストの参考に使う。CPU 実装での速度は GoliDeck の条件で測る。両 Rust プロジェクトは公開時点で MIT または Apache-2.0 を選べる。採用する版と対象ファイルで再確認する。

## 再配布するとき

1. 独自実装、コード移植、crate 依存、画像やフォントの同梱を区別する。採用版・URL・対象ファイル・著作権者・条件・変更点を記録する。別プロジェクトの配布条件を同じ作者の別スキルに適用しない。
2. 同等なら MIT 等の扱いやすい選択肢を優先する。MIT を選んだコードの複製や重要部分には著作権表示と許諾文を残す。出所や再配布条件が不明な素材は持ち込まず、一般的な数学から独自に実装する。Apple のアイコンや壁紙をテスト素材として配布しない。
3. `installer/third-party-licenses.ps1` が扱う依存一覧に、手動移植分・上流の表示が含まれるかを確認する。必要な表示がソース、ポータブル版、インストーラー版で欠けないようにする。公開前検証の依頼では実際の同梱物まで確認する。
