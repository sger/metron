//! What the inspector reads about one process, most of it only on a click,
//! and which computer this is. Command lines and paths are private: nobody
//! keeps, logs or exports them.

use metron_sampler::{OpenFiles, command_line, open_files};

use crate::signature::{Signature, signature};
use crate::sys;

/// For the first line of a bug report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Computer {
    /// Such as "Mac17,9".
    pub model: String,
    /// Such as "macOS 27.3.1".
    pub system: String,
}

/// Where it comes from. Made-up processes have made-up answers, as their
/// PIDs may belong to real ones.
#[derive(Clone, Copy)]
pub struct Reads {
    pub signature: fn(path: &str) -> Option<Signature>,
    /// Why the program's files don't match its signature.
    pub problem: fn(path: &str) -> Option<String>,
    pub files: fn(pid: i32, start_time_ms: u64) -> Option<OpenFiles>,
    pub arguments: fn(pid: i32, start_time_ms: u64) -> Option<Vec<String>>,
    pub computer: fn() -> Computer,
}

impl Reads {
    /// Those of this computer.
    pub const REAL: Self = Self {
        signature,
        problem: sys::signature_problem,
        files: open_files,
        arguments: command_line,
        computer: sys::computer,
    };
}

/// Nothing at all.
impl Default for Reads {
    fn default() -> Self {
        Self {
            signature: |_| None,
            problem: |_| None,
            files: |_, _| None,
            arguments: |_, _| None,
            computer: || Computer {
                model: "?".into(),
                system: "?".into(),
            },
        }
    }
}
