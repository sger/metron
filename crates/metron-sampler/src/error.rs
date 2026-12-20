use thiserror::Error;

/// Errors that stop a whole tick. Per-process failures (EPERM on another
/// user's process, a process exiting mid-sample) are never errors: they show
/// up as `restricted` rows instead.
#[derive(Debug, Error)]
pub enum Error {
    #[error("sysctl {name} failed (errno {errno})")]
    Sysctl { name: String, errno: i32 },

    #[error("host_processor_info failed (kern_return {0})")]
    HostProcessorInfo(i32),

    #[error("proc_listallpids failed (errno {0})")]
    ListPids(i32),

    #[error("topology: {0}")]
    Topology(String),

    #[error("core count changed between samples ({prev} -> {cur})")]
    CoreCountChanged { prev: usize, cur: usize },
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
