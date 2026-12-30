use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

fn run(home: &Path, dir: &Path, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_hmh"))
        .env("USERPROFILE", home)
        .env("HOME", home)
        .env("LOCALAPPDATA", home.join("local"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count(), 1);
    assert!(!text.contains("bad-arg-probe"));
    let response: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?} {:?}",
        response["code"]
    );
    assert_eq!(response["ok"], code == 0);
    response
}

#[test]
fn non_tty_and_cli_guardrails() {
    let temp = tempfile::tempdir().unwrap();
    let call = |args: &[&str], code| run(temp.path(), temp.path(), args, code);
    assert_eq!(call(&["uat", "edit"], 2)["code"], "ERR_TTY_REQUIRED");
    call(
        &[
            "uat",
            "wait-login",
            "--cdp",
            "http://localhost:9222",
            "--success-url",
            "/done",
        ],
        2,
    );
    call(
        &[
            "source",
            "add",
            "sample",
            "https://example.invalid/shim.git",
            "--auth",
            "pat",
        ],
        2,
    );
    call(
        &[
            "source",
            "add",
            "sample",
            "https://bad-arg-probe@example.invalid/shim.git",
        ],
        4,
    );
    for arg in ["get", "decrypt", "--secret", "--token", "--pat"] {
        call(&["uat", arg, "bad-arg-probe"], 1);
    }
    assert!(!temp.path().join(".hello-my-harness").exists());
}

#[cfg(unix)]
#[test]
fn bootstrap_forwards_both_streams_and_only_contract_exit_codes() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join(".hello-my-harness/bin");
    let project = root.path().join("project with spaces");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir(&project).unwrap();
    let helper = bin.join("hmh");
    fs::write(
        &helper,
        "#!/bin/sh\nprintf receipt\nprintf diagnostic >&2\nexit \"$TEST_EXIT\"\n",
    )
    .unwrap();
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
    for code in [0, 1, 2, 3, 4, 7] {
        let output = Command::new("bash")
            .env("HOME", root.path())
            .env("TEST_EXIT", code.to_string())
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/bootstrap.sh"
            ))
            .arg("--target")
            .arg(&project)
            .args(["--init-uat", "test"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(if code == 7 { 1 } else { code }));
        assert_eq!(output.stdout, b"receipt");
        assert!(output.stderr.starts_with(b"diagnostic"));
    }
}

#[test]
fn diagnostic_events_never_echo_arguments_or_mix_with_receipts() {
    let home = tempfile::tempdir().unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_hmh"))
        .env("USERPROFILE", home.path())
        .env("HOME", home.path())
        .current_dir(home.path())
        .args([
            "--json",
            "--diagnostics",
            "uat",
            "edit",
            "--key",
            "bad-arg-probe",
        ])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(child.status.code(), Some(2));
    let result: Value = serde_json::from_slice(&child.stdout).unwrap();
    let event: Value = serde_json::from_slice(&child.stderr).unwrap();
    assert_eq!(result["code"], "ERR_TTY_REQUIRED");
    assert_eq!(event["channel"], "system");
    assert_eq!(event["result"], result["code"]);
    assert!(event["trace_id"].is_string());
    for data in [result, event] {
        assert!(!data.to_string().contains("bad-arg-probe"));
    }
}

#[test]
fn json_project_and_uat_round_trip() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("sample project");
    let home = temp.path().join("home");
    fs::create_dir(&repo).unwrap();
    fs::create_dir_all(home.join(".hello-my-harness")).unwrap();
    fs::write(
        home.join(".hello-my-harness/config.json"),
        r#"{"active_source":"isolation-check"}"#,
    )
    .unwrap();
    let call = |args: &[&str], code| run(&home, &repo, args, code);
    assert_eq!(
        call(&["source", "list"], 0)["active_source"],
        "isolation-check"
    );
    fs::write(home.join(".hello-my-harness/config.json"), "{}").unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let seed = temp.path().join("local seed");
    fn copy(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for f in fs::read_dir(src).unwrap() {
            let f = f.unwrap();
            let target = dst.join(f.file_name());
            if f.file_type().unwrap().is_dir() {
                copy(&f.path(), &target);
            } else {
                fs::copy(f.path(), target).unwrap();
            }
        }
    }
    for dir in ["global", "skills", "templates", "presets"] {
        copy(&src.join(dir), &seed.join(dir));
    }
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["init", "-q", "--template="])
            .status()
            .unwrap()
            .success()
    );
    call(&["source", "add", "local", seed.to_str().unwrap()], 0);
    for cmd in ["test", "use", "sync"] {
        call(&["source", cmd, "local"], 0);
    }
    call(&["global", "sync", "--copy-global"], 0);
    fs::write(home.join(".codex/AGENTS.md"), "human").unwrap();
    call(&["global", "sync", "--copy-global"], 3);
    call(&["global", "sync", "--copy-global", "--replace-global"], 0);
    call(&["global", "status", "--copy-global"], 0);
    call(&["global", "rollback"], 0);
    assert_eq!(
        fs::read_to_string(home.join(".codex/AGENTS.md")).unwrap(),
        "human"
    );
    call(&["project", "init", "--guest"], 0);
    call(&["uat", "init"], 4);
    call(
        &[
            "project",
            "init",
            "--stage",
            "mvp",
            "--public",
            "--with-openspec",
        ],
        0,
    );
    for cmd in ["status", "list", "diff", "upgrade"] {
        call(&["project", cmd], 0);
    }
    call(&["source", "remove", "local"], 3);
    call(&["uat", "init", "--journey", "check"], 0);
    call(
        &[
            "uat", "request", "--key", "ACCOUNT", "--desc", "fixture", "--type", "text",
        ],
        0,
    );
    assert!(repo.join("uat-report/uat-secrets.schema.json").is_file());
    assert!(!repo.join("uat-secrets.schema.json").exists());
    let missing = call(&["uat", "status"], 2);
    assert_eq!(missing["params"]["keys"][0]["status"], "missing");
    let restore = [
        "uat",
        "inject",
        "--journey",
        "check",
        "--cdp",
        "http://127.0.0.1:9222",
        "--restore-storage",
    ];
    assert_eq!(call(&restore, 2)["code"], "ERR_MANUAL_REQUIRED");
    for invalid in ["--key", "--selector", "--header"] {
        let mut args = restore.to_vec();
        args.extend([invalid, "probe"]);
        assert_eq!(call(&args, 1)["code"], "ERR_ARGUMENTS");
    }
    call(
        &[
            "uat",
            "inject",
            "--cdp",
            "http://127.0.0.1:9222",
            "--key",
            "ACCOUNT",
            "--selector",
            "#example",
        ],
        2,
    );
    let report = "uat-report/active/check/report.md";
    fs::write(repo.join(report), "clean evidence").unwrap();
    call(&["uat", "redact", report], 0);
    call(&["uat", "archive", "--keyword", "check"], 0);
    call(&["doctor"], 0);
    call(&["preflight"], 0);
    let note = repo.join("tracked.md");
    fs::write(&note, "local seed").unwrap();
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "--", "tracked.md"])
            .status()
            .unwrap()
            .success()
    );
    fs::write(&note, "public").unwrap();
    assert_eq!(call(&["preflight"], 4)["code"], "ERR_PREFLIGHT");
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "--", "tracked.md"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(call(&["preflight"], 0)["scanned"], 1);
    call(&["flywheel"], 0);
    call(&["project", "eject"], 0);
    call(&["source", "remove", "local"], 0);
    assert!(repo.join("uat-report/archive").exists());
    assert_eq!(fs::read_to_string(&note).unwrap(), "public");
    assert!(!repo.join("AGENTS.md").exists());
    assert!(seed.join("templates/AGENTS.md").exists());
}
