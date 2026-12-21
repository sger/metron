//! The LaunchAgent that starts the recorder at login: its plist, and the
//! `launchctl` calls that load, unload and inspect it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use std::{fs, io};

use anyhow::{Context, Result, bail};

pub const LABEL: &str = "com.spirosgerokostas.metron.agent";

/// The plist that runs `program agent run`.
///
/// - No `KeepAlive`: after an update macOS may ask before it runs the new
///   copy, and every restart would ask again.
/// - `Background` makes macOS treat Metron's own recorder as low priority.
/// - The bundle identifier lets System Settings › Login Items name the app
///   instead of the program, as far as it does that for unsigned ones.
pub fn plist(program: &str, log: &str) -> String {
    let (program, log) = (escape(program), escape(log));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{LABEL}</string>
	<key>ProgramArguments</key>
	<array>
		<string>{program}</string>
		<string>agent</string>
		<string>run</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>ProcessType</key>
	<string>Background</string>
	<key>AssociatedBundleIdentifiers</key>
	<string>com.spirosgerokostas.metron</string>
	<key>StandardErrorPath</key>
	<string>{log}</string>
</dict>
</plist>
"#
    )
}

/// The program a plist written by [`plist`] runs.
pub fn program(plist: &str) -> Option<PathBuf> {
    let (_, arguments) = plist.split_once("<key>ProgramArguments</key>")?;
    let (_, first) = arguments.split_once("<string>")?;
    let (first, _) = first.split_once("</string>")?;
    Some(PathBuf::from(unescape(first)))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// What launchd knows about the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Job {
    /// `None` when loaded but not running.
    pub pid: Option<i32>,
}

/// `None` when the job isn't loaded.
pub fn job() -> Result<Option<Job>> {
    let out = launchctl(&["print", &target()])?;
    Ok(out
        .status
        .success()
        .then(|| parse_job(&String::from_utf8_lossy(&out.stdout))))
}

/// `launchctl print` indents the job's own fields by one tab.
fn parse_job(print: &str) -> Job {
    let pid = print.lines().find_map(|l| l.strip_prefix("\tpid = "));
    Job {
        pid: pid.and_then(|p| p.trim().parse().ok()),
    }
}

pub fn load(plist: &Path) -> Result<()> {
    // Undo an earlier "off" in System Settings: the user just asked for it.
    // Only then, because launchd remembers every label it is told to enable.
    let disabled = launchctl(&["print-disabled", &domain()])?;
    if is_disabled(&String::from_utf8_lossy(&disabled.stdout)) {
        launchctl(&["enable", &target()])?;
    }
    let path = plist.to_str().context("the plist's path isn't UTF-8")?;
    let out = launchctl(&["bootstrap", &domain(), path])?;
    if !out.status.success() {
        bail!(
            "launchctl couldn't load {path}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Reads `launchctl print-disabled`: `"label" => disabled`, or `=> true` on
/// older versions of macOS.
fn is_disabled(print: &str) -> bool {
    let label = format!("\"{LABEL}\" => ");
    print.lines().any(|l| {
        let state = l.trim().strip_prefix(&label);
        matches!(state, Some("disabled" | "true"))
    })
}

/// Stops the job and waits until it is gone. Fine when it isn't loaded.
pub fn unload() -> Result<()> {
    if job()?.is_none() {
        return Ok(());
    }
    let out = launchctl(&["bootout", &target()])?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while job()?.is_some() {
        if Instant::now() > deadline {
            bail!(
                "launchctl couldn't stop {LABEL}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Writes the plist for `program`, replacing an older one.
pub fn write_plist(path: &Path, program: &str, log: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(path, plist(program, log))
}

fn domain() -> String {
    format!("gui/{}", metron_sampler::current_uid())
}

fn target() -> String {
    format!("{}/{LABEL}", domain())
}

fn launchctl(args: &[&str]) -> Result<Output> {
    Command::new("/bin/launchctl")
        .args(args)
        .output()
        .context("running launchctl")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plist_keeps_awkward_paths() {
        for path in [
            "/Applications/Metron.app/Contents/Helpers/metron",
            "/Users/dev/My Apps/R&D <old>/&lt;/metron",
        ] {
            let text = plist(path, "/tmp/a & b.log");
            assert_eq!(program(&text), Some(PathBuf::from(path)));
            assert!(!text.contains("& "), "unescaped &");
        }
        assert_eq!(program("<plist/>"), None);
    }

    #[test]
    fn the_plist_never_restarts_and_is_low_priority() {
        let text = plist("/usr/local/bin/metron", "/tmp/log");
        assert!(!text.contains("KeepAlive"));
        assert!(text.contains("<key>ProcessType</key>\n\t<string>Background</string>"));
        assert!(text.contains("<string>agent</string>\n\t\t<string>run</string>"));
    }

    #[test]
    fn disabled_in_system_settings() {
        let print = |state| {
            format!(
                "disabled services = {{\n\t\t\"a.b\" => disabled\n\t\t\"{LABEL}\" => {state}\n}}"
            )
        };
        assert!(is_disabled(&print("disabled")));
        assert!(is_disabled(&print("true")));
        assert!(!is_disabled(&print("enabled")));
        assert!(!is_disabled(
            "disabled services = {\n\t\t\"a.b\" => disabled\n}"
        ));
    }

    #[test]
    fn the_pid_comes_from_the_job_itself() {
        let running =
            "gui/501/x = {\n\tstate = running\n\tpid = 42\n\tsub = {\n\t\tpid = 7\n\t}\n}";
        assert_eq!(parse_job(running).pid, Some(42));
        let stopped = "gui/501/x = {\n\tstate = not running\n\tsub = {\n\t\tpid = 7\n\t}\n}";
        assert_eq!(parse_job(stopped).pid, None);
    }
}
