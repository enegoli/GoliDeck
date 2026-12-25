//! The weather of a place: the address to ask and the meaning of the answer.
//! Data: Open-Meteo.com (CC BY 4.0). Only the position of a listed city is sent.

use crate::civil::Day;
use crate::i18n::tr;
use crate::json;
use crate::places::Place;

pub const HOST: &str = "api.open-meteo.com";
pub const SOURCE: &str = "Open-Meteo.com";
const DAYS: usize = 7;
const HOURS: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Sky {
    Clear,
    Partly,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
}

impl Sky {
    pub const ALL: [Self; 8] = [
        Self::Clear,
        Self::Partly,
        Self::Cloudy,
        Self::Fog,
        Self::Drizzle,
        Self::Rain,
        Self::Snow,
        Self::Thunder,
    ];

    /// The weather codes of the World Meteorological Organization, as Open-Meteo uses them.
    pub fn from_code(code: u32) -> Self {
        match code {
            0 => Sky::Clear,
            1 | 2 => Sky::Partly,
            3 => Sky::Cloudy,
            45 | 48 => Sky::Fog,
            51..=57 => Sky::Drizzle,
            61..=67 | 80..=82 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            95..=99 => Sky::Thunder,
            _ => Sky::Cloudy,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Sky::Clear => tr("Clear", "晴れ"),
            Sky::Partly => tr("Partly cloudy", "晴れ時々くもり"),
            Sky::Cloudy => tr("Cloudy", "くもり"),
            Sky::Fog => tr("Fog", "霧"),
            Sky::Drizzle => tr("Drizzle", "小雨"),
            Sky::Rain => tr("Rain", "雨"),
            Sky::Snow => tr("Snow", "雪"),
            Sky::Thunder => tr("Thunderstorm", "雷雨"),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Forecast {
    pub day: Day,
    pub sky: Sky,
    pub high: f32,
    pub low: f32,
    /// Chance of rain or snow, percent.
    pub rain: Option<f32>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Hour {
    pub hour: u32,
    pub sky: Sky,
    pub temp: f32,
}

/// Temperatures in degrees Celsius, wind in m/s.
#[derive(Clone, PartialEq, Debug)]
pub struct Weather {
    pub temp: f32,
    pub feels: Option<f32>,
    pub humidity: Option<f32>,
    pub wind: Option<f32>,
    pub sky: Sky,
    pub daylight: bool,
    /// From the current hour on.
    pub hours: Vec<Hour>,
    /// From today on.
    pub days: Vec<Forecast>,
}

pub fn url(place: &Place) -> String {
    format!(
        "https://{HOST}/v1/forecast?latitude={:.2}&longitude={:.2}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day\
         &hourly=temperature_2m,weather_code\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max\
         &wind_speed_unit=ms&timezone=auto&forecast_days={DAYS}",
        place.lat, place.lon
    )
}

/// `2026-12-26` or `2026-12-26T09:00`.
fn stamp(s: &str) -> Option<(Day, u32)> {
    let mut date = s.get(..10)?.split('-').map(|n| n.parse::<u32>().ok());
    let (y, m, d) = (date.next()??, date.next()??, date.next()??);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1900..=9999).contains(&y) {
        return None;
    }
    let hour = s.get(11..13).map_or(Some(0), |h| h.parse().ok())?;
    (hour < 24).then_some((Day::new(y as i32, m, d), hour))
}

fn plausible(v: f64) -> Option<f32> {
    ((-150.0..=150.0).contains(&v)).then_some(v as f32)
}

/// None if the answer is not a weather report. Values that are missing or absurd in the
/// middle of a list end that list.
pub fn parse(text: &str) -> Option<Weather> {
    let root = json::parse(text)?;
    let now = root.get("current")?;
    let number = |key: &str| now.get(key)?.as_f64();
    let temp = plausible(number("temperature_2m")?)?;
    let sky = Sky::from_code(number("weather_code")? as u32);
    let (today, this_hour) = stamp(now.get("time")?.as_str()?)?;

    let list = |part: &str, key: &str| root.get(part).and_then(|p| p.get(key)).map(|v| v.as_array().to_vec()).unwrap_or_default();
    let hours = {
        let (times, temps, codes) =
            (list("hourly", "time"), list("hourly", "temperature_2m"), list("hourly", "weather_code"));
        times
            .iter()
            .zip(&temps)
            .zip(&codes)
            .map_while(|((time, temp), code)| {
                let (day, hour) = stamp(time.as_str()?)?;
                let sky = Sky::from_code(code.as_f64()? as u32);
                Some((day, Hour { hour, sky, temp: plausible(temp.as_f64()?)? }))
            })
            .skip_while(|(day, h)| (*day, h.hour) < (today, this_hour))
            .map(|(_, h)| h)
            .take(HOURS)
            .collect()
    };
    let days = {
        let rain = list("daily", "precipitation_probability_max");
        let (times, codes) = (list("daily", "time"), list("daily", "weather_code"));
        let (highs, lows) = (list("daily", "temperature_2m_max"), list("daily", "temperature_2m_min"));
        (0..times.len().min(DAYS))
            .map_while(|i| {
                Some(Forecast {
                    day: stamp(times[i].as_str()?)?.0,
                    sky: Sky::from_code(codes.get(i)?.as_f64()? as u32),
                    high: plausible(highs.get(i)?.as_f64()?)?,
                    low: plausible(lows.get(i)?.as_f64()?)?,
                    rain: rain.get(i).and_then(|v| v.as_f64()).map(|v| v.clamp(0.0, 100.0) as f32),
                })
            })
            .collect()
    };
    Some(Weather {
        temp,
        feels: number("apparent_temperature").and_then(plausible),
        humidity: number("relative_humidity_2m").map(|v| v.clamp(0.0, 100.0) as f32),
        wind: number("wind_speed_10m").filter(|v| (0.0..200.0).contains(v)).map(|v| v as f32),
        sky,
        daylight: number("is_day") != Some(0.0),
        hours,
        days,
    })
}

/// `21°`. Never `-0°`.
pub fn degrees(celsius: f32, fahrenheit: bool) -> String {
    let v = if fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
    format!("{}°", v.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::find;

    const REPORT: &str = r#"{"latitude":35.7,"current_units":{"temperature_2m":"°C"},
        "current":{"time":"2026-12-26T09:15","interval":900,"temperature_2m":7.4,"apparent_temperature":4.1,
          "relative_humidity_2m":41,"weather_code":2,"wind_speed_10m":3.2,"is_day":1},
        "hourly":{"time":["2026-12-26T08:00","2026-12-26T09:00","2026-12-26T10:00","2026-12-27T00:00"],
          "temperature_2m":[5.0,7.0,8.5,3.0],"weather_code":[0,2,61,95]},
        "daily":{"time":["2026-12-26","2026-12-27","2026-12-28"],"weather_code":[61,0,71],
          "temperature_2m_max":[10.2,11.0,null],"temperature_2m_min":[2.1,1.0,0.0],
          "precipitation_probability_max":[55,null,10]}}"#;

    #[test]
    fn a_report_is_read_from_now_on() {
        let w = parse(REPORT).unwrap();
        assert_eq!((w.temp, w.feels, w.humidity, w.wind), (7.4, Some(4.1), Some(41.0), Some(3.2)));
        assert_eq!((w.sky, w.daylight), (Sky::Partly, true));
        let hours: Vec<_> = w.hours.iter().map(|h| (h.hour, h.sky)).collect();
        assert_eq!(hours, [(9, Sky::Partly), (10, Sky::Rain), (0, Sky::Thunder)]);
        assert_eq!(w.days.len(), 2, "the day without a temperature is left out");
        assert_eq!((w.days[0].day, w.days[0].rain, w.days[1].rain), (Day::new(2026, 12, 26), Some(55.0), None));
    }

    #[test]
    fn broken_answers_are_no_weather() {
        for text in [
            "",
            "<html>",
            "{}",
            r#"{"error":true,"reason":"limit"}"#,
            r#"{"current":{"time":"2026-12-26T09:00","weather_code":0}}"#,
            r#"{"current":{"time":"soon","temperature_2m":5,"weather_code":0}}"#,
            r#"{"current":{"time":"2026-13-26T09:00","temperature_2m":5,"weather_code":0}}"#,
            r#"{"current":{"time":"2026-12-26T09:00","temperature_2m":5e9,"weather_code":0}}"#,
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
        let alone = r#"{"current":{"time":"2026-12-26T09:00","temperature_2m":5,"weather_code":999}}"#;
        let w = parse(alone).unwrap();
        assert!(w.hours.is_empty() && w.days.is_empty() && w.sky == Sky::Cloudy);
    }

    #[test]
    fn only_the_position_of_the_city_is_sent() {
        let url = url(find("osaka").unwrap());
        assert!(url.starts_with("https://api.open-meteo.com/v1/forecast?latitude=34.69&longitude=135.50&"));
        assert!(!url.contains("osaka") && !url.contains(' ') && !url.contains('\n'));
    }

    #[test]
    fn temperatures_are_rounded_in_either_unit() {
        assert_eq!(degrees(-0.4, false), "0°");
        assert_eq!(degrees(21.5, false), "22°");
        assert_eq!(degrees(-40.0, true), "-40°");
        assert_eq!(degrees(0.0, true), "32°");
    }
}
