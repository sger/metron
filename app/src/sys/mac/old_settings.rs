//! Reads what 0.1.0 and 0.2.0 kept in macOS's own settings. Nothing is
//! changed there.

use objc2::runtime::AnyObject;
use objc2::{AnyThread, ClassType};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSKeyedUnarchiver, NSNumber, NSSet, NSString, NSUserDefaults,
};
use serde_json::{Map, Value};

/// Where AppKit put a table's columns in their archive.
const COLUMNS: &str = "Array";

/// `None` when that app never ran here.
pub fn old_settings() -> Option<Map<String, Value>> {
    let name = NSString::from_str(crate::ID);
    let saved = NSUserDefaults::standardUserDefaults().persistentDomainForName(&name)?;
    match dictionary(saved.as_super())? {
        Value::Object(all) if !all.is_empty() => Some(all),
        _ => None,
    }
}

/// What has no place in JSON, such as a date, is left out.
fn value(object: &AnyObject) -> Option<Value> {
    if let Some(text) = object.downcast_ref::<NSString>() {
        Some(Value::from(text.to_string()))
    } else if let Some(number) = object.downcast_ref::<NSNumber>() {
        Some(Value::from(number.as_f64()))
    } else if let Some(list) = object.downcast_ref::<NSArray>() {
        Some(list.iter().filter_map(|o| value(&o)).collect())
    } else if let Some(data) = object.downcast_ref::<NSData>() {
        inside(data)
    } else {
        dictionary(object)
    }
}

fn dictionary(object: &AnyObject) -> Option<Value> {
    let all = object.downcast_ref::<NSDictionary>()?;
    let (names, values) = all.to_vecs();
    let entries = names.iter().zip(&values).filter_map(|(name, object)| {
        let name = name.downcast_ref::<NSString>()?.to_string();
        Some((name, value(object)?))
    });
    Some(Value::Object(entries.collect()))
}

/// The alert rules are JSON, and AppKit archived the list's columns.
fn inside(data: &NSData) -> Option<Value> {
    if let Ok(json) = serde_json::from_slice(&data.to_vec()) {
        return Some(json);
    }
    let classes = NSSet::from_slice(&[
        NSArray::<AnyObject>::class(),
        NSDictionary::<AnyObject, AnyObject>::class(),
        NSString::class(),
        NSNumber::class(),
    ]);
    let archive = NSKeyedUnarchiver::alloc();
    // SAFETY: only these classes are made, and `value` looks at each one.
    let object = unsafe {
        let archive = NSKeyedUnarchiver::initForReadingFromData_error(archive, data).ok()?;
        archive.decodeObjectOfClasses_forKey(Some(&classes), &NSString::from_str(COLUMNS))?
    };
    if object.downcast_ref::<NSData>().is_some() {
        return None;
    }
    value(&object)
}

#[cfg(test)]
mod tests {
    use objc2::AnyThread;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{
        NSArray, NSData, NSDate, NSDictionary, NSKeyedArchiver, NSNumber, NSString,
    };
    use serde_json::json;

    use super::{COLUMNS, value};

    #[test]
    fn whatever_was_kept_there_can_be_read() {
        let text = |t: &str| -> Retained<AnyObject> { NSString::from_str(t).into() };
        let dictionary = |names: &[&str], values: &[Retained<AnyObject>]| {
            let names: Vec<_> = names.iter().map(|n| NSString::from_str(n)).collect();
            let names: Vec<&NSString> = names.iter().map(|n| &**n).collect();
            NSDictionary::from_retained_objects(&names, values)
        };
        let hidden: Retained<AnyObject> = NSNumber::new_bool(true).into();
        let width: Retained<AnyObject> = NSNumber::new_f64(90.5).into();
        let column = dictionary(
            &["Identifier", "Width", "Hidden"],
            &[text("pid"), width, hidden],
        );
        let columns = NSArray::from_retained_slice(&[column]);
        let archive = NSKeyedArchiver::initRequiringSecureCoding(NSKeyedArchiver::alloc(), true);
        // SAFETY: strings and numbers can be archived.
        unsafe { archive.encodeObject_forKey(Some(&columns), &NSString::from_str(COLUMNS)) };
        archive.finishEncoding();
        let all = dictionary(
            &["columns", "rules", "sort", "date", "odd"],
            &[
                archive.encodedData().into(),
                NSData::with_bytes(br#"[{"id": "A"}]"#).into(),
                text("cpu"),
                NSDate::now().into(),
                NSData::with_bytes(b"\x00\x01").into(),
            ],
        );
        let expected = json!({
            "columns": [{"Identifier": "pid", "Width": 90.5, "Hidden": 1.0}],
            "rules": [{"id": "A"}],
            "sort": "cpu",
        });
        assert_eq!(value(&all), Some(expected));
    }
}
