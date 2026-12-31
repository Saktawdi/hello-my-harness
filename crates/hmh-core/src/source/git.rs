use crate::{Code, Result, registry::canonical};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub(crate) fn run(dir: &Path, args: &[&str]) -> Result<Vec<u8>> {
    invoke(dir, args, None)
}

pub(super) fn invoke(dir: &Path, args: &[&str], input: Option<File>) -> Result<Vec<u8>> {
    let mut cmd = command(dir, args);
    cmd.stdin(input.map_or_else(Stdio::null, Stdio::from));
    read_command(cmd, |mut stdout| {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes)?;
        Ok(bytes)
    })
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .args([
            "--no-optional-locks",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "credential.interactive=false",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.file.allow=never",
            "-c",
            "http.lowSpeedLimit=1",
            "-c",
            "http.lowSpeedTime=15",
            "-c",
            "gc.auto=0",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GCM_INTERACTIVE", "never")
        .env(
            "GIT_SSH_COMMAND",
            "ssh -o BatchMode=yes -o ConnectTimeout=10",
        )
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_ASKPASS",
        "SSH_ASKPASS",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    ] {
        cmd.env_remove(var);
    }
    cmd
}

fn read_command<T: Send + 'static>(
    mut cmd: Command,
    read: impl FnOnce(std::process::ChildStdout) -> Result<T> + Send + 'static,
) -> Result<T> {
    let mut child = cmd.spawn().map_err(|_| Code::ErrGit)?;
    let stdout = child.stdout.take().ok_or(Code::ErrGit)?;
    let reader = thread::spawn(move || read(stdout));
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Code::ErrTimeout.into());
        }
        thread::sleep(Duration::from_millis(5));
    };
    let result = reader.join().map_err(|_| Code::ErrGit)??;
    if !status.success() {
        return Err(Code::ErrGit.with(serde_json::json!({"exit":status.code()})));
    }
    Ok(result)
}

/// Send only object IDs to a single local Git process. Blob bytes never go to disk.
pub(crate) fn visit_index<T: Send + 'static>(
    root: &Path,
    mut state: T,
    mut visit: impl FnMut(&mut T, &str, Option<&[u8]>) -> Result<()> + Send + 'static,
) -> Result<T> {
    let index = run(root, &["ls-files", "--stage", "-z"])?;
    let mut records = Vec::new();
    let mut ids = tempfile::tempfile()?;
    for record in index.split(|b| *b == 0).filter(|r| !r.is_empty()) {
        let (info, path) = std::str::from_utf8(record)
            .map_err(|_| Code::ErrUnsafePath)?
            .split_once('\t')
            .ok_or(Code::ErrGit)?;
        let mut fields = info.split(' ');
        let mode = fields.next().ok_or(Code::ErrGit)?;
        let oid = fields.next().ok_or(Code::ErrGit)?;
        if !matches!(mode, "100644" | "100755" | "120000" | "160000")
            || !matches!(oid.len(), 40 | 64)
            || !oid.bytes().all(|b| b.is_ascii_hexdigit())
            || path.is_empty()
            || path.contains('\\')
            || path
                .split('/')
                .any(|s| matches!(s, "" | "." | "..") || s.eq_ignore_ascii_case(".git"))
            || Path::new(path)
                .components()
                .any(|p| !matches!(p, std::path::Component::Normal(_)))
        {
            return Err(Code::ErrUnsafePath.into());
        }
        if mode != "160000" {
            writeln!(ids, "{oid}")?;
        }
        records.push((path.to_owned(), mode != "160000"));
    }
    std::io::Seek::rewind(&mut ids)?;
    let mut cmd = command(root, &["cat-file", "--batch"]);
    cmd.stdin(ids);
    read_command(cmd, move |stdout| {
        let mut stream = BufReader::new(stdout);
        for (file, blob) in records {
            if !blob {
                visit(&mut state, &file, None)?;
                continue;
            }
            let mut header = String::new();
            stream.read_line(&mut header)?;
            let size = header
                .trim_end()
                .split_once(" blob ")
                .and_then(|(_, n)| n.parse::<usize>().ok())
                .ok_or(Code::ErrGit)?;
            if size > 128 << 20 {
                return Err(Code::ErrPreflight.with(serde_json::json!({"reason":"BLOB_TOO_LARGE"})));
            }
            let mut data = zeroize::Zeroizing::new(vec![0; size + 1]);
            stream.read_exact(&mut data)?;
            if data[size] != b'\n' {
                return Err(Code::ErrGit.into());
            }
            visit(&mut state, &file, Some(&data[..size]))?;
        }
        Ok(state)
    })
}

pub(crate) fn text(dir: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8(run(dir, args)?)
        .map_err(|_| Code::ErrGit)?
        .trim_end_matches(['\r', '\n'])
        .into())
}

pub(crate) fn root(cwd: &Path) -> Result<PathBuf> {
    let path = text(cwd, &["rev-parse", "--show-toplevel"]).map_err(|_| Code::ErrNotRepository)?;
    canonical(Path::new(&path))
}

pub(crate) fn excludes(repo: &Path) -> Result<PathBuf> {
    Ok(repo.join(text(repo, &["rev-parse", "--git-path", "info/exclude"])?))
}

pub(crate) fn tracked(repo: &Path, path: &str) -> Result<bool> {
    Ok(!run(repo, &["--literal-pathspecs", "ls-files", "-z", "--", path])?.is_empty())
}

#[derive(Debug)]
struct IgnoreMatch {
    source: PathBuf,
    pattern: String,
}

fn ignore_match(
    repo: &Path,
    path: &str,
    global_config: Option<&Path>,
) -> Result<Option<IgnoreMatch>> {
    let mut args = vec!["check-ignore", "--verbose", "-z", "--stdin"];
    if global_config.is_none() {
        // An empty value disables user-wide excludes on every supported host.
        args.splice(0..0, ["-c", "core.excludesFile="]);
    }
    let mut cmd = command(repo, &args);
    let mut input = tempfile::tempfile()?;
    input.write_all(path.as_bytes())?;
    input.write_all(&[0])?;
    input.seek(SeekFrom::Start(0))?;
    cmd.stdin(Stdio::from(input));
    if let Some(config) = global_config {
        cmd.env("GIT_CONFIG_GLOBAL", config);
    }
    match read_command(cmd, |mut stdout| {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes)?;
        Ok(bytes)
    }) {
        Ok(output) => {
            let output = output.strip_suffix(&[0]).ok_or(Code::ErrGit)?;
            let fields: Vec<_> = output.split(|&byte| byte == 0).collect();
            if fields.len() != 4 || fields[1].is_empty() {
                return Err(Code::ErrGit.into());
            }
            let source = std::str::from_utf8(fields[0]).map_err(|_| Code::ErrGit)?;
            let pattern = std::str::from_utf8(fields[2])
                .map_err(|_| Code::ErrGit)?
                .replace('\\', "/");
            Ok(Some(IgnoreMatch {
                source: PathBuf::from(source.replace('\\', "/")),
                pattern: pattern.trim_end_matches(char::is_whitespace).to_owned(),
            }))
        }
        Err(error) if error.params["exit"] == 1 => Ok(None),
        Err(error) => Err(error),
    }
}

fn source_is_local(repo: &Path, source: &Path) -> bool {
    let path = if source.is_absolute() {
        source.to_owned()
    } else {
        repo.join(source)
    };
    let expected = [
        canonical(&repo.join(".gitignore")).ok(),
        excludes(repo).ok().and_then(|path| canonical(&path).ok()),
    ];
    canonical(&path)
        .ok()
        .is_some_and(|actual| expected.iter().flatten().any(|p| *p == actual))
}

fn whole_report_directory(pattern: &str) -> bool {
    matches!(
        pattern.trim_end_matches(char::is_whitespace),
        "/uat-report/"
            | "uat-report/"
            | "uat-report"
            | "/uat-report"
            | "**/uat-report/"
            | "**/uat-report"
    )
}

fn safe_report_pattern(pattern: &str) -> Option<&str> {
    matches!(
        pattern,
        "/uat-report/"
            | "uat-report/"
            | "uat-report"
            | "/uat-report"
            | "**/uat-report/"
            | "**/uat-report"
            | "uat-report/*"
            | "/uat-report/*"
            | "**/uat-report/*"
            | "!/uat-report/"
            | "!uat-report/"
    )
    .then_some(pattern)
}

fn report_ignore_error(repo: &Path, matched: Option<&IgnoreMatch>) -> crate::Error {
    let reason = match matched {
        None => "NO_MATCH",
        Some(found) if !source_is_local(repo, &found.source) => "SOURCE_NOT_REPO_LOCAL",
        Some(_) => "PATTERN_TOO_NARROW",
    };
    let pattern = matched
        .and_then(|found| safe_report_pattern(&found.pattern))
        .unwrap_or_default();
    Code::ErrUatNotGitignored.with(serde_json::json!({
        "reason": reason,
        "pattern": pattern,
    }))
}

pub(crate) fn ignored(repo: &Path, path: &str) -> Result<bool> {
    let Some(found) = ignore_match(repo, path, None)? else {
        return Ok(false);
    };
    if path == "uat-report/" {
        return Ok(source_is_local(repo, &found.source)
            && !found.pattern.starts_with('!')
            && whole_report_directory(&found.pattern));
    }
    Ok(!found.pattern.starts_with('!') && !found.pattern.is_empty())
}

pub(crate) fn require_report_ignored(repo: &Path) -> Result<()> {
    require_report_ignored_with_config(repo, None)
}

fn require_report_ignored_with_config(repo: &Path, global_config: Option<&Path>) -> Result<()> {
    let matched = ignore_match(repo, "uat-report/", global_config)?;
    let allowed = matched.as_ref().is_some_and(|found| {
        source_is_local(repo, &found.source)
            && !found.pattern.starts_with('!')
            && whole_report_directory(&found.pattern)
    });
    if allowed {
        return Ok(());
    }

    Err(report_ignore_error(repo, matched.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let output = Command::new("git")
            .current_dir(dir.path())
            .args(["init", "-q", "--template="])
            .output()
            .unwrap();
        assert!(output.status.success());
        dir
    }

    #[test]
    fn report_ignore_accepts_only_local_whole_directory_rules() {
        let dir = repo();
        for (pattern, newline) in [
            ("/uat-report/", "\n"),
            ("uat-report/", "\r\n"),
            ("uat-report", "\n"),
            ("/uat-report", "\r\n"),
            ("**/uat-report/", "\n"),
            ("**/uat-report", "\r\n"),
            ("uat-report/   ", "\r\n"),
        ] {
            fs::write(dir.path().join(".gitignore"), format!("{pattern}{newline}")).unwrap();
            require_report_ignored(dir.path())
                .unwrap_or_else(|error| panic!("{pattern:?}: {error:?} {:#}", error.params));
            assert!(ignored(dir.path(), "uat-report/").unwrap());
        }

        for pattern in [
            "",
            "uat-report/*",
            "!uat-report/",
            "/uat-report/\n!/uat-report/",
        ] {
            fs::write(dir.path().join(".gitignore"), pattern).unwrap();
            let error = require_report_ignored(dir.path()).unwrap_err();
            assert_eq!(error.code, Code::ErrUatNotGitignored);
            assert!(
                matches!(
                    error.params["reason"].as_str(),
                    Some("NO_MATCH" | "PATTERN_TOO_NARROW")
                ),
                "{pattern:?}: {}",
                error.params
            );
            assert!(
                !error
                    .params
                    .to_string()
                    .contains(dir.path().to_str().unwrap())
            );
        }
    }

    #[test]
    fn report_ignore_accepts_repository_info_exclude_and_blocks_user_excludes() {
        let dir = repo();
        let local = excludes(dir.path()).unwrap();
        fs::create_dir_all(local.parent().unwrap()).unwrap();
        fs::write(&local, "/uat-report/\n").unwrap();
        require_report_ignored(dir.path()).unwrap();
        let global = dir.path().join("user-ignore");
        let config = dir.path().join("global.gitconfig");
        fs::write(&global, "/uat-report/\n").unwrap();
        fs::write(&local, "/uat-report/*\n").unwrap();
        assert_eq!(
            require_report_ignored(dir.path()).unwrap_err().params["reason"],
            "PATTERN_TOO_NARROW"
        );
        fs::remove_file(&local).unwrap();
        fs::write(
            &config,
            format!(
                "[core]\n\texcludesFile = {}\n",
                global.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        assert_eq!(
            require_report_ignored_with_config(dir.path(), Some(&config))
                .unwrap_err()
                .params["reason"],
            "SOURCE_NOT_REPO_LOCAL"
        );
        let user_match = IgnoreMatch {
            source: global,
            pattern: "/uat-report/".into(),
        };
        assert!(!source_is_local(dir.path(), &user_match.source));
        let error = report_ignore_error(dir.path(), Some(&user_match));
        assert_eq!(error.params["reason"], "SOURCE_NOT_REPO_LOCAL");
        assert!(
            !error
                .params
                .to_string()
                .contains(dir.path().to_str().unwrap())
        );
    }

    #[cfg(windows)]
    #[test]
    fn source_comparison_accepts_absolute_backslash_paths() {
        let dir = repo();
        fs::write(dir.path().join(".gitignore"), "/uat-report/\n").unwrap();
        let source = canonical(&dir.path().join(".gitignore")).unwrap();
        assert!(source_is_local(dir.path(), &source));
        assert!(source_is_local(
            dir.path(),
            Path::new(&source.to_string_lossy().replace('/', "\\"))
        ));
    }
}
