//! Cities for the world clock and the weather. A widget stores the key of a city; the
//! position and the time zone come from this list only, never from the PC's location.

use crate::i18n::{fold, tr};

#[derive(Debug, PartialEq)]
pub struct Place {
    /// The name in the configuration file. Never change one of these.
    pub key: &'static str,
    en: &'static str,
    ja: &'static str,
    /// Name of the time zone in Windows.
    pub zone: &'static str,
    pub lat: f32,
    pub lon: f32,
}

impl Place {
    pub fn label(&self) -> &'static str {
        tr(self.en, self.ja)
    }

    /// Search in the English, the Japanese and the shown name.
    pub fn matches(&self, query: &str) -> bool {
        let text = fold(&format!("{} {} {} {}", self.en, self.ja, self.label(), self.key));
        fold(query).split_whitespace().all(|word| text.contains(word))
    }
}

pub fn find(key: &str) -> Option<&'static Place> {
    PLACES.iter().find(|p| p.key == key)
}

/// Cities that the panel of the world clock compares, next to the chosen one.
pub const COMPARED: [&str; 6] = ["tokyo", "singapore", "london", "paris", "new-york", "los-angeles"];

const TOKYO: &str = "Tokyo Standard Time";
const EUROPE: &str = "W. Europe Standard Time";
const ROMANCE: &str = "Romance Standard Time";
const CENTRAL_EUROPE: &str = "Central European Standard Time";
const EASTERN: &str = "Eastern Standard Time";
const CENTRAL: &str = "Central Standard Time";
const PACIFIC: &str = "Pacific Standard Time";
const CHINA: &str = "China Standard Time";
const SE_ASIA: &str = "SE Asia Standard Time";
const SINGAPORE: &str = "Singapore Standard Time";

const fn at(
    key: &'static str,
    en: &'static str,
    ja: &'static str,
    zone: &'static str,
    lat: f32,
    lon: f32,
) -> Place {
    Place { key, en, ja, zone, lat, lon }
}

pub static PLACES: [Place; 66] = [
    at("tokyo", "Tokyo", "東京", TOKYO, 35.68, 139.69),
    at("sapporo", "Sapporo", "札幌", TOKYO, 43.06, 141.35),
    at("aomori", "Aomori", "青森", TOKYO, 40.82, 140.74),
    at("sendai", "Sendai", "仙台", TOKYO, 38.27, 140.87),
    at("niigata", "Niigata", "新潟", TOKYO, 37.92, 139.04),
    at("utsunomiya", "Utsunomiya", "宇都宮", TOKYO, 36.56, 139.88),
    at("saitama", "Saitama", "さいたま", TOKYO, 35.86, 139.65),
    at("chiba", "Chiba", "千葉", TOKYO, 35.61, 140.12),
    at("yokohama", "Yokohama", "横浜", TOKYO, 35.45, 139.64),
    at("nagano", "Nagano", "長野", TOKYO, 36.65, 138.19),
    at("kanazawa", "Kanazawa", "金沢", TOKYO, 36.59, 136.63),
    at("shizuoka", "Shizuoka", "静岡", TOKYO, 34.98, 138.38),
    at("nagoya", "Nagoya", "名古屋", TOKYO, 35.18, 136.91),
    at("kyoto", "Kyoto", "京都", TOKYO, 35.01, 135.77),
    at("osaka", "Osaka", "大阪", TOKYO, 34.69, 135.50),
    at("kobe", "Kobe", "神戸", TOKYO, 34.69, 135.20),
    at("okayama", "Okayama", "岡山", TOKYO, 34.66, 133.93),
    at("hiroshima", "Hiroshima", "広島", TOKYO, 34.40, 132.46),
    at("matsue", "Matsue", "松江", TOKYO, 35.47, 133.05),
    at("takamatsu", "Takamatsu", "高松", TOKYO, 34.34, 134.05),
    at("matsuyama", "Matsuyama", "松山", TOKYO, 33.84, 132.77),
    at("kochi", "Kochi", "高知", TOKYO, 33.56, 133.53),
    at("fukuoka", "Fukuoka", "福岡", TOKYO, 33.61, 130.42),
    at("kumamoto", "Kumamoto", "熊本", TOKYO, 32.79, 130.74),
    at("kagoshima", "Kagoshima", "鹿児島", TOKYO, 31.56, 130.56),
    at("naha", "Naha", "那覇", TOKYO, 26.21, 127.68),
    at("seoul", "Seoul", "ソウル", "Korea Standard Time", 37.57, 126.98),
    at("beijing", "Beijing", "北京", CHINA, 39.90, 116.41),
    at("shanghai", "Shanghai", "上海", CHINA, 31.23, 121.47),
    at("hong-kong", "Hong Kong", "香港", CHINA, 22.32, 114.17),
    at("taipei", "Taipei", "台北", "Taipei Standard Time", 25.03, 121.57),
    at("manila", "Manila", "マニラ", SINGAPORE, 14.60, 120.98),
    at("singapore", "Singapore", "シンガポール", SINGAPORE, 1.35, 103.82),
    at("bangkok", "Bangkok", "バンコク", SE_ASIA, 13.76, 100.50),
    at("hanoi", "Hanoi", "ハノイ", SE_ASIA, 21.03, 105.85),
    at("jakarta", "Jakarta", "ジャカルタ", SE_ASIA, -6.21, 106.85),
    at("delhi", "New Delhi", "ニューデリー", "India Standard Time", 28.61, 77.21),
    at("dubai", "Dubai", "ドバイ", "Arabian Standard Time", 25.20, 55.27),
    at("istanbul", "Istanbul", "イスタンブール", "Turkey Standard Time", 41.01, 28.98),
    at("cairo", "Cairo", "カイロ", "Egypt Standard Time", 30.04, 31.24),
    at("johannesburg", "Johannesburg", "ヨハネスブルグ", "South Africa Standard Time", -26.20, 28.05),
    at("athens", "Athens", "アテネ", "GTB Standard Time", 37.98, 23.73),
    at("helsinki", "Helsinki", "ヘルシンキ", "FLE Standard Time", 60.17, 24.94),
    at("warsaw", "Warsaw", "ワルシャワ", CENTRAL_EUROPE, 52.23, 21.01),
    at("stockholm", "Stockholm", "ストックホルム", EUROPE, 59.33, 18.07),
    at("berlin", "Berlin", "ベルリン", EUROPE, 52.52, 13.40),
    at("vienna", "Vienna", "ウィーン", EUROPE, 48.21, 16.37),
    at("rome", "Rome", "ローマ", EUROPE, 41.90, 12.50),
    at("zurich", "Zurich", "チューリッヒ", EUROPE, 47.37, 8.54),
    at("amsterdam", "Amsterdam", "アムステルダム", EUROPE, 52.37, 4.90),
    at("paris", "Paris", "パリ", ROMANCE, 48.86, 2.35),
    at("madrid", "Madrid", "マドリード", ROMANCE, 40.42, -3.70),
    at("london", "London", "ロンドン", "GMT Standard Time", 51.51, -0.13),
    at("sao-paulo", "São Paulo", "サンパウロ", "E. South America Standard Time", -23.55, -46.63),
    at("new-york", "New York", "ニューヨーク", EASTERN, 40.71, -74.01),
    at("toronto", "Toronto", "トロント", EASTERN, 43.65, -79.38),
    at("chicago", "Chicago", "シカゴ", CENTRAL, 41.88, -87.63),
    at("mexico-city", "Mexico City", "メキシコシティ", "Central Standard Time (Mexico)", 19.43, -99.13),
    at("denver", "Denver", "デンバー", "Mountain Standard Time", 39.74, -104.99),
    at("los-angeles", "Los Angeles", "ロサンゼルス", PACIFIC, 34.05, -118.24),
    at("san-francisco", "San Francisco", "サンフランシスコ", PACIFIC, 37.77, -122.42),
    at("vancouver", "Vancouver", "バンクーバー", PACIFIC, 49.28, -123.12),
    at("honolulu", "Honolulu", "ホノルル", "Hawaiian Standard Time", 21.31, -157.86),
    at("sydney", "Sydney", "シドニー", "AUS Eastern Standard Time", -33.87, 151.21),
    at("melbourne", "Melbourne", "メルボルン", "AUS Eastern Standard Time", -37.81, 144.96),
    at("auckland", "Auckland", "オークランド", "New Zealand Standard Time", -36.85, 174.76),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_can_be_found_and_lies_on_earth() {
        for (i, p) in PLACES.iter().enumerate() {
            assert_eq!(PLACES.iter().position(|q| q.key == p.key), Some(i), "{}", p.key);
            assert_eq!(find(p.key), Some(p));
            assert!(p.matches(p.en) && p.matches(p.ja) && !p.label().is_empty());
            assert!((-90.0..=90.0).contains(&p.lat) && (-180.0..=180.0).contains(&p.lon));
            assert!(p.zone.contains("Standard Time"), "{}", p.key);
        }
        assert!(COMPARED.iter().all(|key| find(key).is_some()));
        assert_eq!(find("atlantis"), None);
        assert!(!PLACES[0].matches("osaka"));
    }
}
