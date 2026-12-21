//! What one process has open, put in order for showing it. Never part of a
//! [`Snapshot`](crate::Snapshot): paths are private.

use std::collections::BTreeMap;

// `st_mode`'s file types.
const S_IFMT: u16 = 0o170_000;
const S_IFCHR: u16 = 0o020_000;
const S_IFDIR: u16 = 0o040_000;
const S_IFBLK: u16 = 0o060_000;

/// One open descriptor as macOS describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RawDescriptor {
    /// Anything with a place in the file system.
    File {
        path: String,
        /// `st_mode`.
        mode: u16,
        /// 0 once it was deleted.
        links: u16,
        writable: bool,
    },
    Socket,
    Pipe,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpenFileKind {
    File,
    Folder,
    /// The folder the process works in (`cwd`), whether or not it is open.
    WorkingFolder,
    /// Such as `/dev/null` or a terminal.
    Device,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFile {
    pub path: String,
    pub kind: OpenFileKind,
    /// Open for writing, not only for reading.
    pub writable: bool,
    /// It has no name any more, but takes up room until it is closed.
    pub deleted: bool,
}

/// Files and folders by path, each once. Everything else is only counted: no
/// addresses, ports or host names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenFiles {
    pub files: Vec<OpenFile>,
    pub sockets: u32,
    pub pipes: u32,
    /// Event queues, shared memory and the like.
    pub others: u32,
}

impl OpenFiles {
    pub(crate) fn new(descriptors: Vec<RawDescriptor>, working_folder: Option<String>) -> Self {
        let mut result = Self::default();
        let mut files: BTreeMap<String, OpenFile> = BTreeMap::new();
        for descriptor in descriptors {
            match descriptor {
                RawDescriptor::Socket => result.sockets += 1,
                RawDescriptor::Pipe => result.pipes += 1,
                RawDescriptor::File {
                    path,
                    mode,
                    links,
                    writable,
                } if !path.is_empty() => {
                    let kind = match mode & S_IFMT {
                        m if m == S_IFDIR => OpenFileKind::Folder,
                        m if m == S_IFCHR || m == S_IFBLK => OpenFileKind::Device,
                        _ => OpenFileKind::File,
                    };
                    let file = files.entry(path.clone()).or_insert(OpenFile {
                        path,
                        kind,
                        writable: false,
                        deleted: links == 0,
                    });
                    file.writable |= writable;
                    // Its path may be another file's by now.
                    file.deleted &= links == 0;
                }
                RawDescriptor::File { .. } | RawDescriptor::Other => result.others += 1,
            }
        }
        if let Some(path) = working_folder.filter(|p| !p.is_empty()) {
            let folder = files.entry(path.clone()).or_insert(OpenFile {
                path,
                kind: OpenFileKind::WorkingFolder,
                writable: false,
                deleted: false,
            });
            folder.kind = OpenFileKind::WorkingFolder;
        }
        result.files = files.into_values().collect();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S_IFREG: u16 = 0o100_000;

    fn file(path: &str, mode: u16, links: u16, writable: bool) -> RawDescriptor {
        RawDescriptor::File {
            path: path.into(),
            mode: mode | 0o644,
            links,
            writable,
        }
    }

    #[test]
    fn each_path_once_and_the_rest_counted() {
        let open = OpenFiles::new(
            vec![
                file("/dev/null", S_IFCHR, 1, false),
                file("/dev/null", S_IFCHR, 1, true),
                file("/src", S_IFDIR, 9, false),
                file("/src/notes.txt", S_IFREG, 1, false),
                file("/cache/old", S_IFREG, 0, true),
                file("", S_IFREG, 1, false),
                RawDescriptor::Socket,
                RawDescriptor::Socket,
                RawDescriptor::Pipe,
                RawDescriptor::Other,
            ],
            Some("/src".into()),
        );
        let seen: Vec<_> = open
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.kind, f.writable, f.deleted))
            .collect();
        assert_eq!(
            seen,
            [
                ("/cache/old", OpenFileKind::File, true, true),
                ("/dev/null", OpenFileKind::Device, true, false),
                ("/src", OpenFileKind::WorkingFolder, false, false),
                ("/src/notes.txt", OpenFileKind::File, false, false),
            ]
        );
        assert_eq!((open.sockets, open.pipes, open.others), (2, 1, 2));
    }

    /// A program deletes its log and starts a new one with the same name.
    #[test]
    fn a_new_file_in_the_place_of_a_deleted_one() {
        let open = OpenFiles::new(
            vec![
                file("/log", S_IFREG, 0, false),
                file("/log", S_IFREG, 1, false),
            ],
            None,
        );
        assert_eq!(open.files.len(), 1);
        assert!(!open.files[0].deleted);
        assert_eq!(OpenFiles::new(vec![], None), OpenFiles::default());
    }
}
