//! Which app each process belongs to.
//!
//! macOS puts an app and everything it starts into one *coalition*, which is
//! also how Activity Monitor adds up energy. A terminal therefore owns the
//! programs started in it. The group is named after the app's bundle.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::raw::RawProcess;

/// An app, or several processes that belong together without one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    /// [`ProcessRow::app_id`](crate::ProcessRow::app_id) of its processes.
    /// It lasts until the app quits.
    pub id: u64,
    pub name: String,
    /// The `.app` bundle; `None` for a group without one.
    pub path: Option<String>,
}

/// The outermost bundle a program is in: Chrome's helpers are apps inside
/// `Google Chrome.app`.
pub fn bundle(path: &str) -> Option<&str> {
    let mut end = 0;
    for part in path.split_inclusive('/') {
        end += part.len();
        let name = part.strip_suffix('/')?; // the program itself isn't one
        if name.len() > 4 && name.ends_with(".app") {
            return Some(&path[..end - 1]);
        }
    }
    None
}

fn name(p: &RawProcess) -> &str {
    let bsd = p.bsd.as_ref().ok().or(p.bsd_fallback.as_ref());
    bsd.map_or("", |b| b.name.as_str())
}

/// The apps, by id, and the app of each pid. A process on its own without a
/// bundle, such as most daemons, belongs to none.
pub(crate) fn group(processes: &[RawProcess]) -> (Vec<AppInfo>, HashMap<i32, u64>) {
    let by_pid: HashMap<i32, &RawProcess> = processes.iter().map(|p| (p.pid, p)).collect();
    let mut groups: BTreeMap<u64, Vec<&RawProcess>> = BTreeMap::new();
    for p in processes {
        if let Some(id) = p.origin.coalition {
            groups.entry(id).or_default().push(p);
        }
    }

    let mut apps: Vec<AppInfo> = Vec::new();
    let mut by_bundle: HashMap<&str, u64> = HashMap::new();
    let mut app_of = HashMap::new();
    for (id, mut members) in groups {
        members.sort_by_key(|p| p.pid);
        // macOS starts some helpers in a coalition of their own; the process
        // it holds responsible for them still leads to the app.
        let leader = members
            .iter()
            .find_map(|p| by_pid.get(&p.origin.responsible_pid?).copied());
        let path = leader
            .into_iter()
            .chain(members.iter().copied())
            .find_map(|p| bundle(p.path.as_deref()?));
        let id = match path {
            Some(path) => {
                let first = *by_bundle.entry(path).or_insert(id);
                if first == id {
                    let file = path.rsplit('/').next().unwrap_or(path);
                    apps.push(AppInfo {
                        id,
                        name: file.trim_end_matches(".app").to_owned(),
                        path: Some(path.to_owned()),
                    });
                }
                first
            }
            None if members.len() > 1 => {
                apps.push(AppInfo {
                    id,
                    name: name(leader.unwrap_or(members[0])).to_owned(),
                    path: None,
                });
                id
            }
            None => continue,
        };
        app_of.extend(members.iter().map(|p| (p.pid, id)));
    }
    (apps, app_of)
}
