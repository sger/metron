//! What a process has open, in words.

use metron_sampler::{OpenFile, OpenFileKind, OpenFiles};

use crate::text::{self, count};

/// The files whose path has every word of `search`.
pub fn matching<'a>(open: &'a OpenFiles, search: &str) -> Vec<&'a OpenFile> {
    let search = text::lowercase(search);
    let words: Vec<&str> = search.split_whitespace().collect();
    let matches = |f: &&OpenFile| words.iter().all(|w| text::contains(&f.path, w));
    open.files.iter().filter(matches).collect()
}

/// "12 files · 1 folder · 3 sockets".
pub fn summary(open: &OpenFiles) -> String {
    let of = |kinds: &[OpenFileKind]| {
        open.files
            .iter()
            .filter(|f| kinds.contains(&f.kind))
            .count()
    };
    let parts: Vec<String> = [
        (of(&[OpenFileKind::File]), "file", "files"),
        (
            of(&[OpenFileKind::Folder, OpenFileKind::WorkingFolder]),
            "folder",
            "folders",
        ),
        (of(&[OpenFileKind::Device]), "device", "devices"),
        (open.sockets as usize, "socket", "sockets"),
        (open.pipes as usize, "pipe", "pipes"),
        (open.others as usize, "other", "others"),
    ]
    .into_iter()
    .filter(|&(n, ..)| n > 0)
    .map(|(n, one, many)| count(n, one, many))
    .collect();
    if parts.is_empty() {
        "Nothing is open".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// The last part of the path.
pub fn name(file: &OpenFile) -> &str {
    split(file).1
}

/// What comes before it.
pub fn folder(file: &OpenFile) -> &str {
    split(file).0
}

fn split(file: &OpenFile) -> (&str, &str) {
    match file.path.rsplit_once('/') {
        Some(("", "")) => ("/", "/"),
        Some(("", name)) => ("/", name),
        Some(parts) => parts,
        None => ("", &file.path),
    }
}

/// What is worth knowing about it, if anything.
pub fn note(file: &OpenFile) -> Option<&'static str> {
    if file.deleted {
        Some("deleted")
    } else if file.kind == OpenFileKind::WorkingFolder {
        Some("working folder")
    } else {
        file.writable.then_some("writes")
    }
}
