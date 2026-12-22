//! What the inspector reads about one process, most of it only on a click.
//! Command lines and paths are private: nobody keeps, logs or exports them.

use metron_sampler::{OpenFiles, command_line, open_files};

use crate::signature::{Signature, signature};
use crate::sys;

/// Where it comes from. Made-up processes have made-up answers, as their
/// PIDs may belong to real ones.
#[derive(Clone, Copy)]
pub struct Reads {
    pub signature: fn(path: &str) -> Option<Signature>,
    /// Why the program's files don't match its signature.
    pub problem: fn(path: &str) -> Option<String>,
    pub files: fn(pid: i32, start_time_ms: u64) -> Option<OpenFiles>,
    pub arguments: fn(pid: i32, start_time_ms: u64) -> Option<Vec<String>>,
}

impl Reads {
    /// Those of this computer.
    pub const REAL: Self = Self {
        signature,
        problem: sys::signature_problem,
        files: open_files,
        arguments: command_line,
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
        }
    }
}
