//! The script an interpreter runs: `train.py` tells more than `python3`.

/// Programs whose name says little about what they do.
const INTERPRETERS: [&str; 16] = [
    "bash",
    "bun",
    "dash",
    "deno",
    "fish",
    "java",
    "ksh",
    "lua",
    "node",
    "osascript",
    "perl",
    "php",
    "python",
    "ruby",
    "sh",
    "zsh",
];

const SCRIPTS: [&str; 22] = [
    "applescript",
    "bash",
    "cjs",
    "fish",
    "jar",
    "js",
    "jsx",
    "lua",
    "mjs",
    "mts",
    "php",
    "pl",
    "ps1",
    "py",
    "pyc",
    "rb",
    "scpt",
    "sh",
    "ts",
    "tsx",
    "wasm",
    "zsh",
];

/// Whether `name` is an interpreter, with or without a version: `python3.12`.
pub(crate) fn is_interpreter(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let plain = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    INTERPRETERS.contains(&plain)
}

/// The script's file name, from the arguments after the program's own name.
///
/// Arguments can hold passwords, so this only accepts what must be a script:
/// the very first argument, the name after `-m` or `-jar`, or, after other
/// options, a file name with a script's extension. An option's value is
/// skipped or not known to be one, so it never comes out.
pub(crate) fn script_name(args: &[String]) -> Option<String> {
    let mut first = true;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            // The program text itself follows, or nothing does.
            "-" | "-c" | "-e" | "-p" | "-pe" | "-r" | "--eval" | "--print" | "eval" => return None,
            "-m" | "-jar" => return args.next().and_then(|a| file_name(a)),
            "run" if first => {} // bun, deno
            a if a.starts_with('-') => {}
            a if first || has_script_extension(a) => return file_name(a),
            _ => return None,
        }
        first = first && arg == "run";
    }
    None
}

fn has_script_extension(arg: &str) -> bool {
    let name = arg.rsplit('/').next().unwrap_or(arg);
    name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty() && SCRIPTS.contains(&extension.to_ascii_lowercase().as_str())
    })
}

fn file_name(arg: &str) -> Option<String> {
    let name = arg.trim_end_matches('/').rsplit('/').next()?;
    // A URL's query, or text that is no file name at all.
    let plain = !name.is_empty() && name.len() <= 100 && !name.contains(['=', '?', '@', '\n']);
    plain.then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(args: &str) -> Option<String> {
        script_name(&args.split(' ').map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn finds_the_script() {
        for (args, expected) in [
            ("/home/a/train.py --epochs 3", "train.py"),
            ("-u -W ignore", ""),
            ("-u train.py", "train.py"),
            ("-m http.server 8000", "http.server"),
            ("-Xmx2g -jar /opt/app/server.jar --port 1", "server.jar"),
            ("./deploy", "deploy"),
            ("run build.ts", "build.ts"),
            ("--max-old-space-size=4096 dist/index.js", "index.js"),
        ] {
            let expected = (!expected.is_empty()).then(|| expected.to_owned());
            assert_eq!(script(args), expected, "{args}");
        }
    }

    /// Whatever else is on the command line stays there.
    #[test]
    fn never_shows_a_password() {
        for args in [
            "-c print('example')",
            "-e example",
            "--token example app.js",
            "--password=example",
            "-cp example Main",
            "https://name@example.com",
            "https://example.com/x?key=example",
        ] {
            assert_eq!(script(args), None, "{args}");
        }
        for args in ["app.js --token example", "-m tool --password example"] {
            assert!(!script(args).unwrap().contains("example"), "{args}");
        }
    }

    #[test]
    fn knows_interpreters_with_a_version() {
        for name in ["python3", "Python", "python3.12", "node", "zsh", "java"] {
            assert!(is_interpreter(name), "{name}");
        }
        for name in ["pythonista", "cargo", "nodemon", "3"] {
            assert!(!is_interpreter(name), "{name}");
        }
    }
}
