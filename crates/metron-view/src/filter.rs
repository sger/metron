//! What the search field says.

use metron_sampler::ProcessRow;

use crate::list::{disk_per_s, network_per_s};
use crate::text;

/// Words must all match, in any order:
///
/// - `chrome` in the name, app, script, path or user, or the start of a PID
/// - `app:safari`, `name:`, `user:`, `path:` in just that one
/// - `cpu:>50`, `gpu:>0`, `mem:>1g`, `disk:>5m`, `net:>100k` compare a figure
/// - `!renderer` leaves matches out, with any of the above
/// - `"two words"` belong together
///
/// Something that isn't finished yet, like `cpu:>`, changes nothing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    conditions: Vec<Condition>,
}

#[derive(Debug, Clone, PartialEq)]
struct Condition {
    term: Term,
    excludes: bool,
}

/// The words are in lower case.
#[derive(Debug, Clone, PartialEq)]
enum Term {
    Word(String),
    Field(Field, String),
    Figure(Figure, Comparison, f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    App,
    Name,
    User,
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Figure {
    Cpu,
    Gpu,
    Memory,
    Disk,
    Network,
}

impl Figure {
    fn value(self, r: &ProcessRow) -> Option<f64> {
        match self {
            Self::Cpu => r.cpu_pct,
            Self::Gpu => r.gpu_pct,
            Self::Memory => r.footprint_bytes.map(|b| b as f64),
            Self::Disk => disk_per_s(r),
            Self::Network => network_per_s(r),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Comparison {
    AtLeast,
    AtMost,
    Above,
    Below,
    Equal,
}

impl Comparison {
    /// Longest first: ">=" also starts with ">".
    const SIGNS: [(&str, Self); 5] = [
        (">=", Self::AtLeast),
        ("<=", Self::AtMost),
        (">", Self::Above),
        ("<", Self::Below),
        ("=", Self::Equal),
    ];

    fn holds(self, a: f64, b: f64) -> bool {
        match self {
            Self::AtLeast => a >= b,
            Self::AtMost => a <= b,
            Self::Above => a > b,
            Self::Below => a < b,
            Self::Equal => a == b,
        }
    }
}

impl Filter {
    pub fn new(text: &str) -> Self {
        Self {
            conditions: words(text).iter().filter_map(|w| condition(w)).collect(),
        }
    }

    /// Everything matches.
    pub fn is_empty(&self) -> bool {
        self.conditions.is_empty()
    }

    /// It compares the GPU, which is only read when something needs it.
    pub fn needs_gpu(&self) -> bool {
        self.uses(Figure::Gpu)
    }

    /// The same for the network.
    pub fn needs_network(&self) -> bool {
        self.uses(Figure::Network)
    }

    fn uses(&self, figure: Figure) -> bool {
        self.conditions
            .iter()
            .any(|c| matches!(c.term, Term::Figure(f, ..) if f == figure))
    }

    /// `app` is the name of the app it belongs to.
    pub fn matches(&self, row: &ProcessRow, app: Option<&str>) -> bool {
        self.conditions
            .iter()
            .all(|c| c.term.matches(row, app) != c.excludes)
    }
}

impl Term {
    fn matches(&self, row: &ProcessRow, app: Option<&str>) -> bool {
        let has = |text: Option<&str>, word: &str| text.is_some_and(|t| text::contains(t, word));
        let (name, user) = (Some(row.name.as_str()), row.user.as_deref());
        let (script, path) = (row.script.as_deref(), row.path.as_deref());
        match self {
            Self::Word(w) => {
                [name, user, app, script, path].iter().any(|t| has(*t, w))
                    || (w.bytes().all(|b| b.is_ascii_digit()) && row.pid.to_string().starts_with(w))
            }
            // A process on its own is its own app.
            Self::Field(Field::App, w) => has(app.or(name), w),
            Self::Field(Field::Name, w) => has(name, w) || has(script, w),
            Self::Field(Field::User, w) => has(user, w),
            Self::Field(Field::Path, w) => has(path, w),
            Self::Figure(figure, comparison, limit) => figure
                .value(row)
                .is_some_and(|v| comparison.holds(v, *limit)),
        }
    }
}

/// Split at spaces, except inside quotes. The quotes go.
fn words(text: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quoted = false;
    for c in text.chars() {
        if matches!(c, '"' | '“' | '”') {
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            words.push(String::new());
        } else if let Some(word) = words.last_mut() {
            word.push(c);
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

fn condition(text: &str) -> Option<Condition> {
    let (word, excludes) = match text.strip_prefix('!') {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    if word.is_empty() {
        return None;
    }
    let term = match word.split_once(':') {
        Some((key, value)) => match special(&text::lowercase(key), value) {
            Some(term) => term?,
            None => Term::Word(text::lowercase(word)),
        },
        None => Term::Word(text::lowercase(word)),
    };
    Some(Condition { term, excludes })
}

/// `key:value`. `None` when there is no such key, `Some(None)` when the
/// value isn't finished.
fn special(key: &str, value: &str) -> Option<Option<Term>> {
    let field = match key {
        "app" => Some(Field::App),
        "name" => Some(Field::Name),
        "user" => Some(Field::User),
        "path" => Some(Field::Path),
        _ => None,
    };
    if let Some(field) = field {
        return Some((!value.is_empty()).then(|| Term::Field(field, text::lowercase(value))));
    }
    let figure = match key {
        "cpu" => Figure::Cpu,
        "gpu" => Figure::Gpu,
        "mem" => Figure::Memory,
        "disk" => Figure::Disk,
        "net" => Figure::Network,
        _ => return None,
    };
    let (comparison, amount) = Comparison::SIGNS
        .iter()
        .find_map(|&(sign, c)| Some((c, value.strip_prefix(sign)?)))
        .unwrap_or((Comparison::AtLeast, value));
    let is_percent = matches!(figure, Figure::Cpu | Figure::Gpu);
    Some(number(amount, is_percent).map(|limit| Term::Figure(figure, comparison, limit)))
}

/// `50`, `50%`, `1.5g`, `1,5gb`. A size without a unit is in megabytes.
fn number(text: &str, is_percent: bool) -> Option<f64> {
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .unwrap_or(text.len());
    let value: f64 = text[..end].replace(',', ".").parse().ok()?;
    if is_percent {
        return Some(value);
    }
    let power = match text::lowercase(&text[end..]).as_str() {
        "b" => 0,
        "k" | "kb" => 1,
        "" | "m" | "mb" => 2,
        "g" | "gb" => 3,
        "t" | "tb" => 4,
        _ => return None,
    };
    Some(value * 1024_f64.powi(power))
}
