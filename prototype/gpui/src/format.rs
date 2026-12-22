//! Text and shades of the cells, as in MetronKit's `ProcessFormat` and `Shade`.

const MB: f64 = 1_048_576.0;

pub fn percent(v: f64) -> String {
    format!("{v:.1}")
}

pub fn bytes(b: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut unit) = (b as f64, 0);
    while v >= 1024.0 && unit < units.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{b} B")
    } else {
        format!("{v:.1} {}", units[unit])
    }
}

pub fn bytes_per_second(v: f64) -> String {
    if v < 0.5 {
        "0".into()
    } else {
        bytes(v.round() as u64) + "/s"
    }
}

/// Short, for the tiles.
pub fn rate(v: f64) -> String {
    let units = ["KB", "MB", "GB"];
    let (mut v, mut unit) = (v / 1024.0, 0);
    while v >= 999.5 && unit < units.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    let decimals = usize::from(unit > 0 && v < 9.95);
    format!("{v:.decimals$} {}/s", units[unit])
}

pub fn power(w: f64) -> String {
    if w < 1.0 {
        format!("{:.0} mW", w * 1000.0)
    } else {
        format!("{w:.2} W")
    }
}

/// For the tiles: one decimal below 10 W.
pub fn watts(w: f64) -> String {
    let decimals = usize::from(w < 10.0);
    format!("{w:.decimals$} W")
}

pub fn uptime(ms: u64) -> String {
    let m = ms / 60_000;
    let (d, h, min) = (m / 1440, m / 60 % 24, m % 60);
    match (d, h) {
        (0, 0) => format!("{min} m"),
        (0, _) => format!("{h} h {min} m"),
        _ => format!("{d} d {h} h"),
    }
}

/// Zero as shown, or missing: drawn in grey.
pub fn is_nothing(text: &str) -> bool {
    ["0", "0.0", "0 mW", "0 B", "—"].contains(&text)
}

/// The least that earns shades 1 to 5.
pub const CPU: [f64; 5] = [5.0, 25.0, 50.0, 100.0, 400.0];
pub const GPU: [f64; 5] = [2.0, 10.0, 25.0, 50.0, 80.0];
pub const MEMORY: [f64; 5] = [
    512.0 * MB,
    1024.0 * MB,
    2048.0 * MB,
    4096.0 * MB,
    8192.0 * MB,
];
pub const TRAFFIC: [f64; 5] = [0.1 * MB, MB, 10.0 * MB, 100.0 * MB, 1024.0 * MB];
pub const ENERGY: [f64; 5] = [0.1, 0.5, 1.0, 3.0, 10.0];

pub fn shade(steps: &[f64; 5], value: f64) -> usize {
    steps.iter().filter(|&&least| value >= least).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_read_as_in_the_app() {
        assert_eq!(bytes(918 * 1_048_576), "918.0 MB");
        assert_eq!(bytes_per_second(0.4), "0");
        assert_eq!(rate(1.4 * MB), "1.4 MB/s");
        assert_eq!(rate(313.0 * 1024.0), "313 KB/s");
        assert_eq!(power(0.623), "623 mW");
        assert_eq!(power(5.09), "5.09 W");
        assert_eq!(uptime(74 * 3_600_000), "3 d 2 h");
        assert_eq!(shade(&CPU, 4.9), 0);
        assert_eq!(shade(&CPU, 242.6), 4);
    }
}
