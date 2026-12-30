//! Local-time helpers and Russian formatting for the history, bookmarks and
//! downloads pages (the app has no chrono dependency; Windows API does the
//! timezone conversion).

#[derive(Clone, Copy, Debug, Default)]
pub struct LocalTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// Days since 1970-01-01 of this local date.
    pub days: i64,
}

const MONTHS: [&str; 12] = [
    "Январь",
    "Февраль",
    "Март",
    "Апрель",
    "Май",
    "Июнь",
    "Июль",
    "Август",
    "Сентябрь",
    "Октябрь",
    "Ноябрь",
    "Декабрь",
];

pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i32, month: i32, day: i32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = (year - era * 400) as i64;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) as i64 + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era as i64 * 146_097 + doe - 719_468
}

#[cfg(target_os = "windows")]
mod win {
    use super::LocalTime;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct SystemTime {
        pub year: u16,
        pub month: u16,
        pub day_of_week: u16,
        pub day: u16,
        pub hour: u16,
        pub minute: u16,
        pub second: u16,
        pub milliseconds: u16,
    }

    #[repr(C)]
    pub struct FileTime {
        pub low: u32,
        pub high: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        pub fn FileTimeToSystemTime(ft: *const FileTime, st: *mut SystemTime) -> i32;
        pub fn SystemTimeToTzSpecificLocalTime(
            tz: *const core::ffi::c_void,
            utc: *const SystemTime,
            local: *mut SystemTime,
        ) -> i32;
        pub fn GetLocalTime(st: *mut SystemTime);
    }

    pub fn convert(st: SystemTime) -> LocalTime {
        let (year, month, day) = (st.year as i32, st.month as u32, st.day as u32);
        LocalTime {
            year,
            month,
            day,
            hour: st.hour as u32,
            minute: st.minute as u32,
            days: super::days_from_civil(year, month as i32, day as i32),
        }
    }
}

#[cfg(target_os = "windows")]
pub fn now_local() -> LocalTime {
    unsafe {
        let mut st = win::SystemTime::default();
        win::GetLocalTime(&mut st);
        win::convert(st)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn now_local() -> LocalTime {
    local_from_unix(now_unix())
}

#[cfg(target_os = "windows")]
pub fn local_from_unix(unix: u64) -> LocalTime {
    let ticks = (unix as i128 + 11_644_473_600) * 10_000_000;
    let ft = win::FileTime {
        low: (ticks & 0xFFFF_FFFF) as u32,
        high: (ticks >> 32) as u32,
    };
    unsafe {
        let mut utc = win::SystemTime::default();
        if win::FileTimeToSystemTime(&ft, &mut utc) == 0 {
            return LocalTime::default();
        }
        let mut local = win::SystemTime::default();
        if win::SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return win::convert(utc);
        }
        win::convert(local)
    }
}

#[cfg(target_os = "macos")]
pub fn local_from_unix(unix: u64) -> LocalTime {
    #[repr(C)]
    struct Tm {
        tm_sec: i32,
        tm_min: i32,
        tm_hour: i32,
        tm_mday: i32,
        tm_mon: i32,
        tm_year: i32,
        tm_wday: i32,
        tm_yday: i32,
        tm_isdst: i32,
        tm_gmtoff: std::ffi::c_long,
        tm_zone: *const std::ffi::c_char,
    }
    unsafe extern "C" {
        fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
    }
    let time = unix as i64;
    let mut tm = Tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 1,
        tm_mon: 0,
        tm_year: 70,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    };
    let ok = unsafe { !localtime_r(&time, &mut tm).is_null() };
    if !ok {
        return LocalTime::default();
    }
    let year = tm.tm_year + 1900;
    let month = (tm.tm_mon + 1) as u32;
    let day = tm.tm_mday as u32;
    LocalTime {
        year,
        month,
        day,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        days: days_from_civil(year, month as i32, day as i32),
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn local_from_unix(unix: u64) -> LocalTime {
    let days = (unix / 86_400) as i64;
    let secs = (unix % 86_400) as u32;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + if m <= 2 { 1 } else { 0 }) as i32;
    LocalTime {
        year,
        month: m as u32,
        day: d as u32,
        hour: secs / 3600,
        minute: (secs % 3600) / 60,
        days,
    }
}

pub fn format_time(unix: u64) -> String {
    let t = local_from_unix(unix);
    format!("{:02}:{:02}", t.hour, t.minute)
}

pub fn format_date(unix: u64) -> String {
    let t = local_from_unix(unix);
    format!("{:02}.{:02}.{}", t.day, t.month, t.year)
}

pub fn month_label(unix: u64) -> String {
    let t = local_from_unix(unix);
    let index = (t.month as usize).clamp(1, 12) - 1;
    format!("{} {}", MONTHS[index], t.year)
}

/// Firefox-style history group: today, yesterday, last 7 days, last 30 days
/// or an older month.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryGroup {
    Today,
    Yesterday,
    Week,
    Month,
    Older,
}

impl HistoryGroup {
    pub fn of(unix: u64, now: &LocalTime) -> Self {
        let days = local_from_unix(unix).days;
        let diff = now.days - days;
        if diff <= 0 {
            Self::Today
        } else if diff == 1 {
            Self::Yesterday
        } else if diff < 7 {
            Self::Week
        } else if diff < 30 {
            Self::Month
        } else {
            Self::Older
        }
    }

    pub fn label(self, unix: u64) -> String {
        match self {
            Self::Today => "Сегодня".to_owned(),
            Self::Yesterday => "Вчера".to_owned(),
            Self::Week => "Последние 7 дней".to_owned(),
            Self::Month => "Последние 30 дней".to_owned(),
            Self::Older => month_label(unix),
        }
    }
}

/// "12,3 МБ" / "512 КБ" / "1,4 ГБ".
pub fn format_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if value >= GB {
        format!("{:.1} ГБ", value / GB).replace('.', ",")
    } else if value >= MB {
        format!("{:.1} МБ", value / MB).replace('.', ",")
    } else if value >= KB {
        format!("{:.0} КБ", value / KB)
    } else {
        format!("{bytes} Б")
    }
}
