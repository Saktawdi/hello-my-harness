use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

fn uat_repository(dir: &Path) {
    assert!(
        Command::new("git")
            .args(["init", "-q", "--template="])
            .current_dir(dir)
            .status()
            .unwrap()
            .success()
    );
    fs::write(dir.join(".gitignore"), "/uat-report/\n").unwrap();
}

fn run(home: &Path, dir: &Path, args: &[&str], code: i32) -> Value {
    run_with_format(home, dir, args, code, true)
}

fn run_with_format(home: &Path, dir: &Path, args: &[&str], code: i32, compact: bool) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_hmh"))
        .env("USERPROFILE", home)
        .env("HOME", home)
        .env("LOCALAPPDATA", home.join("local"))
        .current_dir(dir)
        .args(args)
        .args(compact.then_some("--json"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(output.stderr.is_empty());
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(text.lines().count() == 1, compact);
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
fn explain_is_case_insensitive_read_only_and_separates_command_and_error_status() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    for (code, exit) in [
        ("err_CHECKsum", 4),
        ("SECRET_MISSING", 2),
        ("err_conflict", 3),
        ("ERR_IO", 1),
    ] {
        let receipt = run(dir, dir, &["explain", code], 0);
        assert_eq!(receipt["code"], code.to_ascii_uppercase());
        assert_eq!(receipt["exit_code"], exit);
        assert!(receipt["meaning"].is_string() && receipt["suggestions"].is_array());
        assert_eq!(
            receipt,
            run_with_format(dir, dir, &["explain", code], 0, false)
        );
    }
    assert_eq!(
        run(dir, dir, &["explain", "bad-arg-probe"], 1)["code"],
        "ERR_ARGUMENTS"
    );
    assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
}

#[test]
fn non_tty_and_cli_guardrails() {
    let temp = tempfile::tempdir().unwrap();
    uat_repository(temp.path());
    let call = |args: &[&str], code| run(temp.path(), temp.path(), args, code);
    assert_eq!(call(&["uat", "edit"], 2)["code"], "ERR_TTY_REQUIRED");
    let remote = "http://192.168.1.2:9222";
    for args in [
        [
            "uat",
            "edit",
            "--origin",
            "https://example.invalid",
            "--cdp",
            remote,
        ],
        [
            "uat",
            "wait-login",
            "--success-url",
            "/done",
            "--cdp",
            remote,
        ],
    ] {
        assert_eq!(call(&args, 4)["code"], "ERR_ORIGIN");
    }
    assert_eq!(
        call(&["uat", "inject", "--restore-storage", "--cdp", remote], 4)["code"],
        "ERR_ORIGIN"
    );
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

#[test]
fn edit_and_request_reject_the_same_invalid_keys_before_prompting() {
    let temp = tempfile::tempdir().unwrap();
    uat_repository(temp.path());
    let call = |args: &[&str], code| run(temp.path(), temp.path(), args, code);
    for key in ["", "bad/key", "@internal", &"x".repeat(81)] {
        for args in [
            vec!["uat", "edit", "--key", key],
            vec!["uat", "request", "--key", key, "--desc", "fixture"],
        ] {
            assert_eq!(call(&args, 4)["code"], "ERR_SECRET_FORMAT");
        }
    }
    assert_eq!(
        call(&["uat", "edit", "--key", &"x".repeat(80)], 2)["code"],
        "ERR_TTY_REQUIRED"
    );
}

#[test]
fn status_has_stable_keys_on_success_missing_and_corrupt() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("profile");
    let dir = tmp.path().join("project");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&dir).unwrap();
    uat_repository(&dir);
    let call = |args: &[&str], code| run(&home, &dir, args, code);
    assert_eq!(call(&["uat", "status"], 0)["keys"], serde_json::json!([]));
    call(&["uat", "request", "--key", "A", "--desc", "fixture"], 0);
    let missing = call(&["uat", "status"], 2);
    assert_eq!(missing["keys"], missing["params"]["keys"]);
    assert_eq!(missing["keys"][0]["status"], "missing");
    let vault = home
        .join(".hello-my-harness/vault")
        .join(hmh_core::uat::repo_id(&dir).unwrap());
    fs::create_dir_all(&vault).unwrap();
    fs::write(vault.join("secrets.enc.json"), "bad-arg-probe").unwrap();
    let corrupt = call(&["uat", "status"], 4);
    assert_eq!(corrupt["code"], "ERR_VAULT_INTEGRITY");
    assert_eq!(corrupt["keys"], corrupt["params"]["keys"]);
    assert_eq!(corrupt["keys"][0]["status"], "corrupt");
}

#[test]
fn uat_queue_root_normalization_and_new_manual_commands_have_stable_receipts() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("profile");
    fs::create_dir(&home).unwrap();
    let repo = tmp.path().join("repo");
    let child = repo.join("temporary");
    fs::create_dir_all(&child).unwrap();
    uat_repository(&repo);
    let call = |args: &[&str], code| run(&home, &child, args, code);
    call(&["uat", "init", "--journey", "login"], 0);
    assert!(repo.join("uat-report/active/login").is_dir());
    assert!(!child.join("uat-report").exists());
    call(
        &[
            "uat",
            "request",
            "--key",
            "API_KEY",
            "--desc",
            "test form key",
            "--origin",
            "https://uat.example.invalid",
        ],
        0,
    );
    let pending = call(
        &[
            "uat",
            "authorization",
            "request",
            "--journey",
            "login",
            "--origin",
            "https://uat.example.invalid/path?probe=bad-arg-probe",
            "--cdp",
            "http://127.0.0.1:9222",
        ],
        0,
    );
    assert_eq!(pending["request"]["origin"], "https://uat.example.invalid");
    let id = pending["request"]["id"].as_str().unwrap();
    assert_eq!(
        call(&["uat", "authorization", "list", "--pending"], 0)["authorizations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for args in [
        vec!["uat", "authorization", "approve", id],
        vec![
            "uat",
            "key-update",
            "--key",
            "API_KEY",
            "--type",
            "password",
        ],
        vec!["uat", "export", "backup.hmh"],
        vec!["uat", "import", "backup.hmh", "--replace"],
    ] {
        assert_eq!(call(&args, 2)["code"], "ERR_TTY_REQUIRED");
    }
    assert_eq!(
        call(&["uat", "authorization", "revoke", "--id", id], 0)["revoked"],
        1
    );
    assert_eq!(
        call(&["uat", "authorization", "list", "--active"], 0)["authorizations"],
        serde_json::json!([])
    );
    let plain = tmp.path().join("plain");
    fs::create_dir(&plain).unwrap();
    let error = run(&home, &plain, &["uat", "status"], 1);
    assert_eq!(error["code"], "ERR_NOT_REPOSITORY");
    assert_eq!(error["keys"], serde_json::json!([]));
    assert!(!repo.join("backup.hmh").exists());
}

#[cfg(any(unix, windows))]
#[test]
fn launcher_prefers_path_falls_back_and_ignores_project_shadow() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("home with spaces");
    let bin = home.join(".hello-my-harness/bin");
    let dir = tmp.path().join("test project");
    let tools = tmp.path().join("test tools");
    for folder in [&bin, &dir, &tools] {
        fs::create_dir_all(folder).unwrap();
    }
    uat_repository(&dir);
    run(&home, &dir, &["uat", "init"], 0);
    #[cfg(windows)]
    let (name, mut launcher, system) = (
        "hmh.exe",
        {
            let mut c = Command::new("cmd.exe");
            c.args(["/d", "/c", "uat-report\\uat-vault.cmd"]);
            c
        },
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32"),
    );
    #[cfg(unix)]
    let (name, mut launcher, system) = (
        "hmh",
        Command::new(dir.join("uat-report/uat-vault.sh")),
        std::path::PathBuf::from("/usr/bin"),
    );
    let binary = env!("CARGO_BIN_EXE_hmh");
    let git_name = format!("git{}", std::env::consts::EXE_SUFFIX);
    let git_bin = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .find(|dir| dir.join(&git_name).is_file())
        .unwrap();
    fs::write(dir.join(name), "never execute from cwd").unwrap();
    fs::copy(binary, tools.join(name)).unwrap();
    launcher
        .env(
            "PATH",
            std::env::join_paths([&tools, &system, &git_bin]).unwrap(),
        )
        .env("USERPROFILE", &home)
        .env("HOME", &home)
        .current_dir(&dir)
        .stdin(Stdio::null());
    for pass in 0..2 {
        if pass == 1 {
            fs::remove_file(tools.join(name)).unwrap();
            fs::copy(binary, bin.join(name)).unwrap();
        }
        let out = launcher.output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{:?}", out.stderr);
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["code"],
            "ERR_TTY_REQUIRED"
        );
    }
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
    uat_repository(home.path());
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
    let preview = [
        "global",
        "sync",
        "--host",
        "codex",
        "--dry-run",
        "--copy-global",
    ];
    let first = call(&preview, 0);
    assert_eq!(first["host"], "codex");
    assert_eq!(first["dry_run"], true);
    assert_eq!(first["blocked"], false);
    assert!(
        first["plan"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["action"] == "create")
    );
    assert!(!home.join(".agents").exists() && !home.join(".codex").exists());
    assert!(!home.join(".hello-my-harness/backups").exists());
    call(&["global", "sync", "--copy-global"], 0);
    fs::write(home.join(".codex/AGENTS.md"), "human").unwrap();
    let blocked = call(&preview, 0);
    assert_eq!(blocked["blocked"], true);
    assert_eq!(blocked["plan"][0]["action"], "conflict");
    let mut replace = preview.to_vec();
    replace.push("--replace-global");
    let allowed = call(&replace, 0);
    assert_eq!(allowed["blocked"], false);
    assert_eq!(allowed["plan"][0]["action"], "backup_and_replace");
    assert_eq!(allowed["plan"][1]["action"], "keep");
    assert_eq!(fs::read(home.join(".codex/AGENTS.md")).unwrap(), b"human");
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
    let status = call(&["project", "status"], 0);
    assert_eq!(status["budget"]["level"], "OK");
    assert_eq!(
        status["budget"]["bytes"],
        fs::metadata(repo.join("AGENTS.md")).unwrap().len()
    );
    assert_eq!(status["budget"]["files"][0][0], "AGENTS.md");
    assert_eq!(
        run_with_format(&home, &repo, &["project", "status"], 0, false),
        status
    );
    for cmd in ["list", "diff", "upgrade"] {
        call(&["project", cmd], 0);
    }
    assert_eq!(
        call(&["project", "update", "--stage", "mvp"], 0)["project"]["stage"],
        "MVP"
    );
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
    let blocked = call(&["preflight"], 4);
    assert_eq!(blocked["code"], "ERR_PREFLIGHT");
    let issue = &blocked["params"]["issues"][0];
    assert_eq!(issue["path"], "tracked.md");
    assert_eq!(issue["line"], 1);
    assert_eq!(issue["rule"], "PRIVATE_SOURCE");
    assert!(issue["summary"].as_str().unwrap().contains("[REDACTED:"));
    assert!(!blocked.to_string().contains("local seed"));
    assert!(
        Command::new("git")
            .current_dir(&repo)
            .args(["add", "--", "tracked.md"])
            .status()
            .unwrap()
            .success()
    );
    assert_eq!(call(&["preflight"], 0)["scanned"], 1);
    let lessons = repo.join("LESSONS.md");
    let original = fs::read(&lessons).unwrap();
    fs::write(&lessons, "- first\n- second\n- third\n").unwrap();
    let batch = call(&["flywheel"], 0);
    assert_eq!(batch["entries"], 3);
    let first = batch["candidates"][0]["id"].as_str().unwrap();
    let third = batch["candidates"][2]["id"].as_str().unwrap();
    let args = ["flywheel", "--selected", first, "--selected", third];
    let selected = call(&args, 0);
    assert_eq!(selected["entries"], 2);
    assert!(!selected["diff"].as_str().unwrap().contains("second"));
    let mut export = args.to_vec();
    export.extend(["--export", "selection.md"]);
    call(&export, 0);
    assert_eq!(
        fs::read_to_string(repo.join("selection.md")).unwrap(),
        "- first\n- third\n"
    );
    assert_eq!(call(&["flywheel"], 0)["candidates"][0]["text"], "second");
    assert_eq!(call(&args, 3)["code"], "ERR_DRIFT_CONFLICT");
    fs::write(lessons, original).unwrap();
    call(&["project", "eject"], 0);
    call(&["source", "remove", "local"], 0);
    assert!(repo.join("uat-report/archive").exists());
    assert_eq!(fs::read_to_string(&note).unwrap(), "public");
    assert!(!repo.join("AGENTS.md").exists());
    assert!(seed.join("templates/AGENTS.md").exists());
}
