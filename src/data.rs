use serde::{Deserialize, Serialize};
use windows::Win32::System::SystemInformation::GetLocalTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub opacity: f64,
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    pub refresh_min: u32,
    #[serde(default)]
    pub desktop_mode: bool,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default = "default_tray")]
    pub tray_icon: bool,
}

fn default_tray() -> bool { true }

impl Default for Config {
    fn default() -> Self {
        Self {
            x: -1,
            y: 140,
            width: 310,
            opacity: 0.94,
            city: "北京".into(),
            latitude: 39.9042,
            longitude: 116.4074,
            refresh_min: 30,
            desktop_mode: false,
            autostart: false,
            tray_icon: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Daily {
    pub date: String,
    pub code: i32,
    pub min: i32,
    pub max: i32,
}

#[derive(Debug, Clone, Default)]
pub struct Weather {
    pub temp: i32,
    pub code: i32,
    pub wind: i32,
    pub humidity: i32,
    pub daily: Vec<Daily>,
    pub updated: bool,
}

pub fn weather_desc(code: i32) -> &'static str {
    match code {
        0 => "晴",
        1 => "多云",
        2 => "局部多云",
        3 => "阴",
        45 | 48 => "雾",
        51 | 53 | 55 => "毛毛雨",
        56 | 57 => "冻雨",
        61 | 63 | 65 => "雨",
        66 | 67 => "冻雨",
        71 | 73 | 75 | 77 => "雪",
        80 | 81 | 82 => "阵雨",
        85 | 86 => "阵雪",
        95 => "雷阵雨",
        96 | 99 => "雷暴冰雹",
        _ => "未知",
    }
}

pub fn fetch_weather(lat: f64, lon: f64) -> Option<Weather> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}\
         &current=temperature_2m,weather_code,wind_speed_10m,relative_humidity_2m\
         &daily=weather_code,temperature_2m_max,temperature_2m_min\
         &timezone=auto&forecast_days=7",
        lat, lon
    );
    let resp = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .ok()?
        .get(&url)
        .send()
        .ok()?;
    let v: serde_json::Value = resp.json().ok()?;
    let cur = v.get("current")?;
    let daily = v.get("daily")?;
    let times = daily.get("time")?.as_array()?;
    let codes = daily.get("weather_code")?.as_array()?;
    let maxs = daily.get("temperature_2m_max")?.as_array()?;
    let mins = daily.get("temperature_2m_min")?.as_array()?;
    let mut days = Vec::new();
    for i in 0..times.len().min(7) {
        days.push(Daily {
            date: times[i].as_str().unwrap_or("").to_string(),
            code: codes[i].as_i64().unwrap_or(0) as i32,
            min: mins[i].as_f64().unwrap_or(0.0).round() as i32,
            max: maxs[i].as_f64().unwrap_or(0.0).round() as i32,
        });
    }
    Some(Weather {
        temp: cur.get("temperature_2m")?.as_f64().unwrap_or(0.0).round() as i32,
        code: cur.get("weather_code")?.as_i64().unwrap_or(0) as i32,
        wind: cur.get("wind_speed_10m").and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i32,
        humidity: cur.get("relative_humidity_2m").and_then(|x| x.as_f64()).unwrap_or(0.0).round() as i32,
        daily: days,
        updated: true,
    })
}

pub fn geocode_city(name: &str) -> Option<(String, f64, f64)> {
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1&language=zh&format=json",
        urlencode(name)
    );
    let v: serde_json::Value = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .ok()?
        .get(&url)
        .send()
        .ok()?
        .json()
        .ok()?;
    let r = v.get("results")?.as_array()?.first()?;
    Some((
        r.get("name")?.as_str()?.to_string(),
        r.get("latitude")?.as_f64()?,
        r.get("longitude")?.as_f64()?,
    ))
}

fn urlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_' {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[derive(Debug, Clone, Copy)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub weekday: u32, // 0=Sunday
}

pub fn now_local() -> LocalDateTime {
    unsafe {
        let st = GetLocalTime();
        let dow = (st.wDayOfWeek % 7) as u32;
        LocalDateTime {
            year: st.wYear as i32,
            month: st.wMonth as u32,
            day: st.wDay as u32,
            hour: st.wHour as u32,
            minute: st.wMinute as u32,
            second: st.wSecond as u32,
            weekday: dow,
        }
    }
}

/// Howard Hinnant's civil date <-> days since 1970-01-01
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let d = d as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    ( (y + if m <= 2 { 1 } else { 0 }) as i32, m as u32, d as u32 )
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 },
        _ => 30,
    }
}

pub const LUNAR_MONTHS: [&str; 12] = [
    "正", "二", "三", "四", "五", "六", "七", "八", "九", "十", "冬", "腊",
];

pub fn lunar_day_name(day: u8) -> String {
    const N: [&str; 10] = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    match day {
        1 => "初一".into(),
        10 => "初十".into(),
        20 => "二十".into(),
        30 => "三十".into(),
        d if d < 10 => format!("初{}", N[d as usize]),
        d if d < 20 => format!("十{}", N[(d - 10) as usize]),
        d => format!("廿{}", N[(d - 20) as usize]),
    }
}

pub fn solar_term_name(term: lunar_lite::SolarTerm) -> &'static str {
    use lunar_lite::SolarTerm::*;
    match term {
        XiaoHan => "小寒", DaHan => "大寒", LiChun => "立春", YuShui => "雨水",
        JingZhe => "惊蛰", ChunFen => "春分", QingMing => "清明", GuYu => "谷雨",
        LiXia => "立夏", XiaoMan => "小满", MangZhong => "芒种", XiaZhi => "夏至",
        XiaoShu => "小暑", DaShu => "大暑", LiQiu => "立秋", ChuShu => "处暑",
        BaiLu => "白露", QiuFen => "秋分", HanLu => "寒露", ShuangJiang => "霜降",
        LiDong => "立冬", XiaoXue => "小雪", DaXue => "大雪", DongZhi => "冬至",
    }
}

/// Returns label for a Gregorian date: 节气 / 农历节日 / 公历节日 / 农历日
pub fn day_label(y: i32, m: u32, d: u32, lunar: lunar_lite::LunarDate) -> (String, bool) {
    use lunar_lite::solar_term_on;
    let solar = lunar_lite::SolarDate { year: y, month: m as u8, day: d as u8 };
    if let Ok(Some(term)) = solar_term_on(solar) {
        return (solar_term_name(term).into(), true);
    }
    // 公历节日
    let greg = match (m, d) {
        (1, 1) => Some("元旦"),
        (2, 14) => Some("情人节"),
        (3, 8) => Some("妇女节"),
        (3, 12) => Some("植树节"),
        (4, 1) => Some("愚人节"),
        (5, 1) => Some("劳动节"),
        (5, 4) => Some("青年节"),
        (6, 1) => Some("儿童节"),
        (7, 1) => Some("建党节"),
        (8, 1) => Some("建军节"),
        (9, 10) => Some("教师节"),
        (10, 1) => Some("国庆节"),
        (12, 24) => Some("平安夜"),
        (12, 25) => Some("圣诞节"),
        _ => None,
    };
    if let Some(s) = greg { return (s.into(), true); }
    // 农历节日
    let ld = if lunar.is_leap_month { None } else {
        match (lunar.month, lunar.day) {
            (1, 1) => Some("春节"),
            (1, 15) => Some("元宵"),
            (2, 2) => Some("龙抬头"),
            (5, 5) => Some("端午"),
            (7, 7) => Some("七夕"),
            (7, 15) => Some("中元"),
            (8, 15) => Some("中秋"),
            (9, 9) => Some("重阳"),
            (12, 8) => Some("腊八"),
            _ => None,
        }
    };
    if let Some(s) = ld { return (s.into(), true); }
    (lunar_day_name(lunar.day), false)
}
