//! How the user wants times to be written.

use metron_view::Clock;
use metron_view::clock::TimeZone;
use objc2_foundation::{NSDateFormatter, NSLocale, NSString};

/// As System Settings have it now.
pub fn clock() -> Clock {
    let locale = NSLocale::currentLocale();
    let order = |template: &str| {
        let template = NSString::from_str(template);
        let format =
            NSDateFormatter::dateFormatFromTemplate_options_locale(&template, 0, Some(&locale));
        format.map_or(String::new(), |f| f.to_string())
    };
    // "j" is the hour as the user reads it; "a" stands for AM or PM.
    let (hour, day) = (order("j"), order("MMMd"));
    Clock {
        time_zone: TimeZone::system(),
        is_12_hour: hour.contains('a'),
        month_first: day.find('M') < day.find('d'),
    }
}
