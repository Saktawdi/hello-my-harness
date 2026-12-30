use crate::{Code, Result, registry::canonical};
use std::{
    fs::File,
    io::{BufRead, BufReader, Read, Write},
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

pub(crate) fn ignored(repo: &Path, path: &str) -> Result<bool> {
    match text(
        repo,
        &[
            "-c",
            "core.excludesFile=/dev/null",
            "-c",
            "core.quotePath=false",
            "check-ignore",
            "-v",
            "--",
            path,
        ],
    ) {
        Ok(m) => {
            let meta = m.split_once('\t').ok_or(Code::ErrGit)?.0;
            let (source_line, pattern) = meta.rsplit_once(':').ok_or(Code::ErrGit)?;
            let source = source_line.rsplit_once(':').ok_or(Code::ErrGit)?.0;
            if path == "uat-report/" && source != ".gitignore" && source != ".git/info/exclude" {
                // Linked worktrees can report an absolute path to the common exclude file.
                let expected = excludes(repo)?;
                if canonical(&repo.join(source))
                    .ok()
                    .zip(canonical(&expected).ok())
                    .is_none_or(|(actual, expected)| actual != expected)
                {
                    return Ok(false);
                }
            }
            Ok(!pattern.starts_with('!')
                && !pattern.is_empty()
                && (path != "uat-report/"
                    || matches!(
                        pattern,
                        "/uat-report/" | "uat-report/" | "uat-report" | "/uat-report"
                    )))
        }
        Err(e) if e.params["exit"] == 1 => Ok(false),
        Err(e) => Err(e),
    }
}
