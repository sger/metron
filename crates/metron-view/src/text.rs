//! Comparing names the way people read them.
//!
//! Both functions compare character by character, like the alert patterns in
//! `metron-model`: "é" as one character isn't "e" plus an accent, and "ß"
//! isn't "ss".

use std::cmp::Ordering;

fn fold(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase()
}

/// Lower case, one character at a time.
pub(crate) fn lowercase(s: &str) -> String {
    s.chars().flat_map(fold).collect()
}

/// Whether `text` has `word` in it, in any case. `word` is lower case
/// already (see [`lowercase`]).
pub(crate) fn contains(text: &str, word: &str) -> bool {
    if word.is_empty() {
        return true;
    }
    if text.is_ascii() {
        return word.is_ascii()
            && text
                .as_bytes()
                .windows(word.len())
                .any(|w| w.eq_ignore_ascii_case(word.as_bytes()));
    }
    lowercase(text).contains(word)
}

/// Without case, and with numbers by their value: "node9" comes before
/// "Node10".
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a, b);
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.is_empty().cmp(&b.is_empty()).reverse();
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (m, rest_a) = number(a);
            let (n, rest_b) = number(b);
            // Without leading zeros the longer one is larger.
            let order = m.len().cmp(&n.len()).then_with(|| m.cmp(n));
            if order.is_ne() {
                return order;
            }
            (a, b) = (rest_a, rest_b);
        } else {
            if x != y {
                let order = fold(x).cmp(fold(y));
                if order.is_ne() {
                    return order;
                }
            }
            (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
        }
    }
}

/// The digits at the start of `s` without leading zeros, and what follows.
fn number(s: &str) -> (&str, &str) {
    let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
    (s[..end].trim_start_matches('0'), &s[end..])
}

/// "1 process", "3 processes".
pub(crate) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
