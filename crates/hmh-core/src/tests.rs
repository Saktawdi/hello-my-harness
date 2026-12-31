use super::*;
use crate::{
    project::{Init, Level, Mode, Stage},
    registry::{Change, atomic, canonical},
    source::git,
};
use std::{fs, path::Path, process::Command};
use tempfile::TempDir;

struct Lab {
    _base: TempDir,
    engine: Engine,
    repo: PathBuf,
    seed: PathBuf,
}

fn native(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git command failed: {:?}",
        args.first()
    );
}

impl Lab {
    fn new() -> Self {
        let base = tempfile::tempdir().unwrap();
        let root = canonical(base.path()).unwrap();
        let repo = root.join("repo");
        let seed = root.join("private-harness-fixture");
        fs::create_dir(&repo).unwrap();
        native(&repo, &["init", "-q", "--template="]);
        let engine = Engine::new(root.join("profile"));
        Self {
            _base: base,
            engine,
            repo,
            seed,
        }
    }

    fn source(&self) {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let copy = |file: &str| {
            let path = self.seed.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(src.join(file), path).unwrap();
        };
        for file in [
            "global/AGENTS.global.md",
            "templates/AGENTS.md",
            "templates/project.defaults",
            "templates/LESSONS.seed.md",
            "templates/ARCHITECTURE.seed.md",
            "templates/CHANGELOG.seed.md",
            "presets/openspec/config.yaml",
        ] {
            copy(file);
        }
        for item in source::SKILLS {
            copy(&format!("skills/{item}/SKILL.md"));
            copy(&format!("skills/{item}/agents/openai.yaml"));
        }
        let s = source::Source::new(
            "fixture".into(),
            self.seed.to_string_lossy().into_owned(),
            None,
            None,
        )
        .unwrap();
        self.engine.source_add(s, None).unwrap();
    }
}

#[cfg(any(unix, windows))]
#[test]
fn symlinked_home_resolves_once_and_children_are_still_guarded() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir as symlink;
    let l = Lab::new();
    fs::create_dir(&l.engine.home).unwrap();
    let alias = l.repo.with_file_name("home-link");
    symlink(&l.engine.home, &alias).unwrap();
    let engine = Engine::new(alias);
    assert_eq!(engine.home, l.engine.home);
    engine
        .update_config(|c| {
            c.active_source = Some("sample".into());
            Ok(())
        })
        .unwrap();
    assert_eq!(
        l.engine.config().unwrap().active_source.as_deref(),
        Some("sample")
    );
    symlink(&l.repo, engine.data.join("nested")).unwrap();
    assert_eq!(
        atomic(&engine.data.join("nested/probe"), b"x", false)
            .unwrap_err()
            .code,
        Code::ErrUnsafePath
    );
    assert!(!l.repo.join("probe").exists());
}

#[test]
fn four_slots_reuse_and_guest_has_no_side_effects() {
    let l = Lab::new();
    for d in ["doc/spec", "docs/lessons", "docs/architecture-v2"] {
        fs::create_dir_all(l.repo.join(d)).unwrap();
    }
    fs::write(l.repo.join("CHANGES.md"), "existing").unwrap();
    let slots = project::probe(&l.repo).unwrap();
    assert_eq!(slots.spec.as_deref(), Some("doc/spec/"));
    assert_eq!(slots.architecture.as_deref(), Some("docs/architecture-v2/"));
    assert_eq!(slots.lessons.as_deref(), Some("docs/lessons/"));
    assert_eq!(slots.changelog.as_deref(), Some("CHANGES.md"));
    l.engine
        .project_init(
            &l.repo,
            Init {
                mode: Mode::Guest,
                ..Init::default()
            },
        )
        .unwrap();
    assert!(!l.engine.data.exists());
    assert!(!l.repo.join("AGENTS.md").exists());
    l.source();
    l.engine
        .project_init(
            &l.repo,
            Init {
                mode: Mode::Existing,
                stage: Stage::Mvp,
                with_openspec: true,
                version_ssot: Some("Cargo.toml [workspace.package].version".into()),
                ..Init::default()
            },
        )
        .unwrap();
    let text = fs::read_to_string(l.repo.join("AGENTS.md")).unwrap();
    for needle in [
        "doc/spec/",
        "docs/architecture-v2/",
        "docs/lessons/",
        "CHANGES.md",
        "Cargo.toml",
    ] {
        assert!(text.contains(needle));
    }
    for path in ["openspec", "LESSONS.md", "ARCHITECTURE.md", "CHANGELOG.md"] {
        assert!(!l.repo.join(path).exists());
    }
    l.engine.project_eject(&l.repo).unwrap();
    assert_eq!(
        fs::read_to_string(l.repo.join("CHANGES.md")).unwrap(),
        "existing"
    );
    fs::create_dir(l.repo.join("specs")).unwrap();
    assert_eq!(
        project::probe(&l.repo).unwrap_err().code,
        Code::ErrAmbiguousSlot
    );
}

#[test]
fn byte_budget_uses_one_document_per_level_and_two_separators() {
    let l = Lab::new();
    let sub = l.repo.join("src");
    fs::create_dir(&sub).unwrap();
    fs::write(l.repo.join("AGENTS.md"), "€".repeat(2731)).unwrap();
    let measure = || project::instruction_budget(&l.repo, &sub, 32768, &[]).unwrap();
    assert_eq!(measure().level, Level::Warn);
    fs::write(sub.join("AGENTS.md"), "a".repeat(32768)).unwrap();
    assert_eq!(measure().level, Level::Limit);
    fs::write(sub.join("AGENTS.override.md"), "b".repeat(32768 - 8193 - 2)).unwrap();
    assert_eq!(measure().bytes, 32768);
    assert_eq!(measure().level, Level::Warn);
    assert_eq!(
        project::instruction_budget(&l.repo, &sub, 0, &[])
            .unwrap()
            .level,
        Level::Disabled
    );
}

#[test]
fn project_status_reports_the_effective_chain_even_over_budget() {
    let l = Lab::new();
    l.source();
    let child = l.repo.join("nested");
    l.engine.project_init(&child, Init::default()).unwrap();
    let config = l.engine.home.join(".codex/config.toml");
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    fs::write(
        &config,
        "project_doc_max_bytes = 40\nproject_doc_fallback_filenames = ['RULES.md']\n",
    )
    .unwrap();
    fs::write(l.repo.join("RULES.md"), "€").unwrap();
    let leaf = child.join("AGENTS.override.md");
    fs::write(&leaf, "ok").unwrap();
    let status = l.engine.project_status(&child, false).unwrap();
    for key in [
        "baseline_commit",
        "latest_commit",
        "slots",
        "mode",
        "version_ssot",
        "files",
    ] {
        assert!(status.get(key).is_some());
    }
    assert_eq!(
        status["budget"],
        serde_json::json!({
            "level":"OK", "bytes":7, "limit":40, "warning":10,
            "files":[["RULES.md",3],["nested/AGENTS.override.md",2]]
        })
    );
    fs::write(&leaf, "x".repeat(35)).unwrap();
    assert_eq!(
        l.engine.project_status(&child, true).unwrap()["budget"]["level"],
        "WARN"
    );
    fs::write(&leaf, "x".repeat(36)).unwrap();
    let status = l.engine.project_status(&child, false).unwrap();
    assert_eq!(status["budget"]["bytes"], 41);
    assert_eq!(status["budget"]["level"], "OVER");
    let budget: project::Budget = serde_json::from_value(status["budget"].clone()).unwrap();
    assert_eq!(budget.level, Level::Limit);
    let gate = l.engine.doctor(&child).unwrap_err();
    assert_eq!(gate.code, Code::ErrBudget);
    assert_eq!(gate.params["instructions"]["level"], "LIMIT");
    fs::write(config, "project_doc_max_bytes = 0\n").unwrap();
    assert_eq!(
        l.engine.project_status(&child, false).unwrap()["budget"]["level"],
        "DISABLED"
    );
}

#[test]
fn init_and_upgrade_check_the_proposed_path_chain_before_writing() {
    let l = Lab::new();
    l.source();
    let child = l.repo.join("nested");
    fs::create_dir(&child).unwrap();
    let parent = l.repo.join("AGENTS.md");
    fs::write(&parent, "p".repeat(32000)).unwrap();
    assert_eq!(
        l.engine
            .project_init(&child, Init::default())
            .unwrap_err()
            .code,
        Code::ErrBudget
    );
    assert_eq!(fs::read_dir(&child).unwrap().count(), 0);
    assert!(l.engine.projects().unwrap().projects.is_empty());
    fs::write(&parent, "p".repeat(8192)).unwrap();
    let init = l.engine.project_init(&child, Init::default()).unwrap();
    assert_eq!(init["instructions"]["level"], "WARN");
    let original = fs::read(child.join("AGENTS.md")).unwrap();
    fs::write(l.seed.join("templates/AGENTS.md"), "q".repeat(26000)).unwrap();
    assert_eq!(
        l.engine.project_upgrade(&child).unwrap_err().code,
        Code::ErrBudget
    );
    assert_eq!(fs::read(child.join("AGENTS.md")).unwrap(), original);
}

#[test]
fn local_only_drift_upgrade_and_eject_restore_exclude_exactly() {
    let l = Lab::new();
    l.source();
    let exclude = git::excludes(&l.repo).unwrap();
    let initial = b"# human entry\n/build/";
    atomic(&exclude, initial, true).unwrap();
    fs::write(l.repo.join("service.rs"), "business").unwrap();
    let init = || {
        l.engine.project_init(
            &l.repo,
            Init {
                mode: Mode::LocalOnly,
                stage: Stage::Production,
                with_openspec: true,
                ..Init::default()
            },
        )
    };
    init().unwrap();
    assert!(git::ignored(&l.repo, "AGENTS.md").unwrap());
    assert_eq!(init().unwrap()["written"], serde_json::json!([]));
    assert!(!l.repo.join(".gitignore").exists());
    let seed = l.seed.join("templates/AGENTS.md");
    fs::write(
        &seed,
        format!("{}\nchanged\n", fs::read_to_string(&seed).unwrap()),
    )
    .unwrap();
    let diff = l.engine.project_status(&l.repo, true).unwrap();
    assert_eq!(diff["files"][0]["state"], "DRIFT_BEHIND");
    assert!(diff.to_string().contains("+changed"));
    l.engine.project_upgrade(&l.repo).unwrap();
    let managed = l.repo.join("AGENTS.md");
    let updated = fs::read_to_string(&managed).unwrap();
    assert!(updated.ends_with("changed\n"));
    fs::write(&managed, "human revision").unwrap();
    fs::write(&seed, "upstream revision").unwrap();
    assert_eq!(
        l.engine.project_upgrade(&l.repo).unwrap_err().code,
        Code::ErrDriftConflict
    );
    assert_eq!(
        l.engine.project_eject(&l.repo).unwrap_err().code,
        Code::ErrDriftConflict
    );
    assert_eq!(fs::read_to_string(&managed).unwrap(), "human revision");
    fs::write(&managed, updated).unwrap();
    l.engine.project_eject(&l.repo).unwrap();
    assert!(!managed.exists());
    assert!(!l.repo.join("openspec").exists());
    assert_eq!(fs::read(exclude).unwrap(), initial);
    assert_eq!(
        fs::read_to_string(l.repo.join("service.rs")).unwrap(),
        "business"
    );
    assert!(l.engine.projects().unwrap().projects.is_empty());
}

#[test]
fn uat_requires_git_and_normalizes_subdirectories_to_the_worktree_root() {
    let l = Lab::new();
    let plain = l.repo.with_file_name("plain");
    fs::create_dir(&plain).unwrap();
    assert_eq!(
        uat::repo_id(&plain).unwrap_err().code,
        Code::ErrNotRepository
    );
    assert_eq!(
        l.engine.uat_init(&plain, Some("demo")).unwrap_err().code,
        Code::ErrNotRepository
    );
    assert!(!plain.join("uat-report").exists());
    fs::write(plain.join(".git"), "gitdir: absent\n").unwrap();
    assert_eq!(
        l.engine.uat_init(&plain, None).unwrap_err().code,
        Code::ErrNotRepository
    );
    let nested = l.repo.join("nested");
    fs::create_dir(&nested).unwrap();
    assert_eq!(
        uat::repo_id(&nested).unwrap(),
        registry::path_id(&l.repo.join(".git")).unwrap()
    );
    assert_eq!(
        l.engine.uat_init(&nested, None).unwrap_err().code,
        Code::ErrUatNotGitignored
    );
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    l.engine.uat_init(&nested, Some("nested")).unwrap();
    assert!(l.repo.join("uat-report/active/nested").is_dir());
    assert!(!nested.join("uat-report").exists());
}

#[test]
fn project_update_preserves_files_extensions_and_rejects_stale_edits() {
    let l = Lab::new();
    l.source();
    l.engine.project_init(&l.repo, Init::default()).unwrap();
    let before = l.engine.projects().unwrap().projects[0].clone();
    let agents = fs::read(l.repo.join("AGENTS.md")).unwrap();
    let updated = l
        .engine
        .project_update(
            &l.repo,
            project::Update {
                stage: Some(Stage::Production),
                mode: Some(Mode::Existing),
                version_ssot: Some("Cargo.toml workspace.package.version".into()),
                expected: Some(before.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(updated.stage, Stage::Production);
    assert_eq!(updated.mode, Mode::Existing);
    assert_eq!(updated.managed, before.managed);
    assert_eq!(fs::read(l.repo.join("AGENTS.md")).unwrap(), agents);
    assert_eq!(
        l.engine
            .project_update(
                &l.repo,
                project::Update {
                    stage: Some(Stage::Mvp),
                    expected: Some(before),
                    ..Default::default()
                }
            )
            .unwrap_err()
            .code,
        Code::ErrDriftConflict
    );
    let cleared = l
        .engine
        .project_update(
            &l.repo,
            project::Update {
                clear_version_ssot: true,
                expected: Some(updated),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(cleared.version_ssot, None);
}

#[test]
fn shared_git_common_dir_and_worktree_local_reports() {
    let l = Lab::new();
    let other = l.repo.with_file_name("other");
    let upstream = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    if upstream.join(".git").exists() {
        native(
            &l.repo,
            &[
                "fetch",
                "--quiet",
                "--update-shallow",
                "--no-tags",
                upstream.to_str().unwrap(),
                "HEAD",
            ],
        );
        native(
            &l.repo,
            &[
                "worktree",
                "add",
                "--quiet",
                "--detach",
                "--no-checkout",
                other.to_str().unwrap(),
                "FETCH_HEAD",
            ],
        );
    } else {
        // An unpacked source distribution has no commit to check out.
        let common = l.repo.join(".git");
        let wt = common.join("worktrees/wt");
        fs::create_dir_all(&wt).unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(wt.join("commondir"), "../..\n").unwrap();
        fs::write(wt.join("HEAD"), "ref: refs/heads/test\n").unwrap();
        fs::write(other.join(".git"), format!("gitdir: {}\n", wt.display())).unwrap();
    }
    assert_eq!(
        uat::repo_id(&l.repo).unwrap(),
        uat::repo_id(&other).unwrap()
    );
    assert_ne!(
        uat::repo_id(&l.repo).unwrap(),
        uat::repo_id(&Lab::new().repo).unwrap()
    );
    for root in [&l.repo, &other] {
        fs::write(root.join(".gitignore"), "/uat-report/\n").unwrap();
    }
    l.engine.uat_init(&l.repo, Some("alpha")).unwrap();
    l.engine.uat_init(&other, Some("beta")).unwrap();
    assert!(!l.repo.join("uat-report/active/beta").exists());
    assert!(!other.join("uat-report/active/alpha").exists());
}

#[test]
fn uat_gate_schema_launchers_redaction_and_archive() {
    let l = Lab::new();
    let init = || l.engine.uat_init(&l.repo, Some("shop-demo"));
    for pattern in ["", "/uat-report/*\n", "/uat-report/\n!/uat-report/\n"] {
        fs::write(l.repo.join(".gitignore"), pattern).unwrap();
        let error = init().unwrap_err();
        assert_eq!(error.code, Code::ErrUatNotGitignored);
        assert!(matches!(
            error.params["reason"].as_str(),
            Some("NO_MATCH" | "PATTERN_TOO_NARROW")
        ));
        assert!(!l.repo.join("uat-report").exists());
    }
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    init().unwrap();
    let active = l.repo.join("uat-report/active");
    for file in ["uat-vault.cmd", "uat-vault.sh"] {
        let body = fs::read_to_string(l.repo.join("uat-report").join(file)).unwrap();
        assert!(body.contains(if file.ends_with(".sh") {
            "command -v hmh"
        } else {
            "where.exe\" hmh"
        }));
        assert!(body.contains(".hello-my-harness"));
        assert!(body.contains("uat edit --cwd"));
    }
    l.engine
        .uat_request(
            &l.repo,
            "ACCOUNT",
            uat::Request {
                kind: uat::Kind::Text,
                desc: "test user".into(),
                origin: None,
            },
        )
        .unwrap();
    assert!(l.engine.uat_status(&l.repo).unwrap()[0].status == uat::Readiness::Missing);
    let data = vec![(
        "ACCOUNT".into(),
        zeroize::Zeroizing::new(b"synthetic123".to_vec()),
    )];
    assert_eq!(
        &*uat::redact_text("v=synthetic123 synthetic123", &data).unwrap(),
        "v=[REDACTED:ACCOUNT] [REDACTED:ACCOUNT]"
    );
    let report = active.join("shop-demo/report.md");
    fs::write(&report, "token=canary123").unwrap();
    assert_eq!(
        l.engine
            .uat_archive(&l.repo, None, "café")
            .unwrap_err()
            .code,
        Code::ErrRedaction
    );
    assert!(report.exists());
    fs::write(&report, "report").unwrap();
    let output = l.engine.uat_archive(&l.repo, None, "café").unwrap();
    assert!(
        l.repo
            .join(output["archive"].as_str().unwrap())
            .join("report.md")
            .exists()
    );
    assert_eq!(fs::read_dir(active).unwrap().count(), 0);
}

#[test]
fn only_actual_journey_directories_block_init_and_archive() {
    let l = Lab::new();
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    l.engine.uat_init(&l.repo, None).unwrap();
    let active = l.repo.join("uat-report/active");
    for file in [".DS_Store", "Thumbs.db", ".gitkeep", "notes.txt"] {
        fs::write(active.join(file), "keep").unwrap();
    }
    l.engine.uat_init(&l.repo, Some("alpha")).unwrap();
    l.engine.uat_init(&l.repo, Some("alpha")).unwrap();
    let err = l.engine.uat_init(&l.repo, Some("beta")).unwrap_err();
    assert_eq!(err.code, Code::ErrActiveJourney);
    assert_eq!(err.params["journeys"], serde_json::json!(["alpha"]));
    fs::create_dir(active.join("beta")).unwrap();
    let err = l
        .engine
        .uat_archive(&l.repo, Some("alpha"), "done")
        .unwrap_err();
    assert_eq!(err.params["journeys"], serde_json::json!(["beta"]));
    let err = l.engine.uat_archive(&l.repo, None, "done").unwrap_err();
    assert_eq!(err.params["journeys"], serde_json::json!(["alpha", "beta"]));
    fs::remove_dir(active.join("beta")).unwrap();
    l.engine.uat_archive(&l.repo, None, "done").unwrap();
    assert_eq!(fs::read_dir(active).unwrap().count(), 4);
}

#[test]
fn tampered_launchers_are_never_replaced_or_executed() {
    for file in ["uat-vault.cmd", "uat-vault.sh"] {
        let l = Lab::new();
        fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
        l.engine.uat_init(&l.repo, None).unwrap();
        let path = l.repo.join("uat-report").join(file);
        fs::write(&path, "retain").unwrap();
        let err = l.engine.uat_init(&l.repo, Some("alpha")).unwrap_err();
        assert_eq!(err.code, Code::ErrConflict);
        assert_eq!(err.params["item"], file);
        assert_eq!(fs::read(path).unwrap(), b"retain");
        assert!(!l.repo.join("uat-report/active/alpha").exists());
    }
}

#[test]
fn desk_value_contracts_round_trip_and_error_display_is_safe() {
    fn traits<
        T: std::fmt::Debug + Clone + PartialEq + Eq + serde::Serialize + serde::de::DeserializeOwned,
    >() {
    }
    traits::<registry::Config>();
    traits::<registry::Registry>();
    traits::<registry::Theme>();
    traits::<registry::Language>();
    traits::<host::Host>();
    traits::<source::Source>();
    traits::<project::Project>();
    traits::<project::Init>();
    traits::<flywheel::Options>();
    traits::<uat::Request>();
    traits::<uat::Status>();
    traits::<Error>();
    traits::<Code>();
    let err = Code::ErrKeyring.with(serde_json::json!({"reason":"synthetic-probe"}));
    let obj: &dyn std::error::Error = &err;
    assert_eq!(obj.to_string(), "ERR_KEYRING");
    let encoded = serde_json::to_value(&err).unwrap();
    assert_eq!(encoded["code"], "ERR_KEYRING");
    assert_eq!(serde_json::from_value::<Error>(encoded).unwrap(), err);
    let data = serde_json::json!({"language":"en-US","theme":"Light","future":42});
    let config: registry::Config = serde_json::from_value(data).unwrap();
    let json = serde_json::to_value(&config).unwrap();
    assert_eq!(json["language"], "en-US");
    assert_eq!(json["future"], 42);
    assert_eq!(
        serde_json::from_value::<registry::Config>(json).unwrap(),
        config
    );
    assert_eq!(serde_json::to_value(Stage::Mvp).unwrap(), "MVP");
}

#[test]
fn keyring_classifications_never_forward_provider_payloads() {
    for (error, expected) in [
        (keyring::Error::NoEntry, "KEYRING_MISSING"),
        (
            keyring::Error::BadEncoding(b"private-probe".to_vec()),
            "KEYRING_ENCODING",
        ),
        (
            keyring::Error::NoStorageAccess(std::io::Error::other("private-probe").into()),
            "KEYRING_ACCESS",
        ),
        (
            keyring::Error::PlatformFailure(std::io::Error::other("private-probe").into()),
            "KEYRING_PLATFORM",
        ),
    ] {
        let err = keyring_error(error);
        assert_eq!(err.code, Code::ErrKeyring);
        assert_eq!(err.params, serde_json::json!({"reason":expected}));
    }
}

#[test]
fn preflight_reads_index_even_when_worktree_is_clean() {
    let l = Lab::new();
    l.source();
    let readme = l.repo.join("README.md");
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    fs::write(&readme, "https://example.invalid/reference").unwrap();
    native(&l.repo, &["add", "--", "README.md"]);
    l.engine.preflight(&l.repo).unwrap();
    for (probe, code) in [
        ("token=synthetic-only", "PLAINTEXT_CREDENTIAL"),
        ("C:\\Users\\Someone", "ABSOLUTE_PATH"),
        ("/Users/demo/x", "ABSOLUTE_PATH"),
        ("private-harness-fixture", "PRIVATE_SOURCE"),
    ] {
        fs::write(&readme, probe).unwrap();
        native(&l.repo, &["add", "--", "README.md"]);
        fs::write(&readme, "clean").unwrap();
        let err = l.engine.preflight(&l.repo).unwrap_err();
        assert_eq!(err.code, Code::ErrPreflight);
        assert!(err.params.to_string().contains(code));
        assert!(!err.params.to_string().contains(probe));
    }
}

#[test]
fn preflight_reports_lines_and_safe_summaries_across_index_and_worktree() {
    let l = Lab::new();
    l.source();
    let gate = l.engine.preflight(&l.repo).unwrap_err();
    let issue = &gate.params["issues"][0];
    assert_eq!(issue["code"], "ERR_UAT_NOT_GITIGNORED");
    assert_eq!(issue["path"], "uat-report/");
    assert_eq!(issue["line"], 1);

    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    let note = l.repo.join("notes.md");
    let base = "标题\r\npassword =\r\n \"canary phrase\"\r\n/home/example/demo private-harness-fixture\r\n";
    fs::write(&note, base).unwrap();
    let private_name = "token=hidden-filename.md";
    fs::write(l.repo.join(private_name), "clean").unwrap();
    native(&l.repo, &["add", "--", "notes.md", private_name]);
    fs::write(note, format!("{base}token=worktree-probe\n")).unwrap();
    let err = l.engine.preflight(&l.repo).unwrap_err();
    assert_eq!(err.code, Code::ErrPreflight);
    let issues = err.params["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 5);
    for (issue, (path, line, rule)) in issues.iter().zip([
        ("notes.md", 2, "PLAINTEXT_CREDENTIAL"),
        ("notes.md", 4, "ABSOLUTE_PATH"),
        ("notes.md", 4, "PRIVATE_SOURCE"),
        ("notes.md", 5, "PLAINTEXT_CREDENTIAL"),
        ("[REDACTED]", 1, "PLAINTEXT_CREDENTIAL"),
    ]) {
        assert_eq!(issue["file"], path);
        assert_eq!(issue["path"], path);
        assert_eq!(issue["line"], line);
        assert_eq!(issue["code"], rule);
        assert_eq!(issue["rule"], rule);
        let summary = issue["summary"].as_str().unwrap();
        assert!(summary.contains("[REDACTED:") && summary.len() < 100);
    }
    for probe in [
        "canary",
        "worktree-probe",
        "hidden-filename",
        "/home/example",
        "private-harness-fixture",
    ] {
        assert!(!err.params.to_string().contains(probe));
    }
}

#[test]
fn preflight_blocks_private_remote_metadata_without_using_the_network() {
    let l = Lab::new();
    l.source();
    let url = "git@example.invalid:team/internal-guidelines.git";
    let source = source::Source::new("example".into(), url.into(), None, None).unwrap();
    let mirror = source.path(&l.engine).unwrap();
    l.engine
        .update_config(|cfg| {
            assert_ne!(cfg.active_source.as_ref(), Some(&source.id));
            cfg.sources.push(source);
            Ok(())
        })
        .unwrap();
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    let note = l.repo.join("note.txt");
    fs::write(&note, "public").unwrap();
    native(&l.repo, &["add", "--", "note.txt"]);
    for private in [url, "INTERNAL-GUIDELINES", mirror.to_str().unwrap()] {
        fs::write(&note, private).unwrap();
        let err = l.engine.preflight(&l.repo).unwrap_err();
        assert_eq!(err.code, Code::ErrPreflight);
        assert!(err.params.to_string().contains("PRIVATE_SOURCE"));
        assert!(!err.params.to_string().contains(private));
    }
    l.engine
        .update_config(|cfg| {
            cfg.active_source = None;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        l.engine.preflight(&l.repo).unwrap_err().code,
        Code::ErrPreflight
    );
}

#[test]
fn first_sync_and_rapid_replacements_have_independent_rollback_points() {
    let l = Lab::new();
    l.source();
    let first = l.engine.global_sync("codex", true, false).unwrap();
    let rule = l.engine.home.join(".codex/AGENTS.md");
    let original = fs::read(&rule).unwrap();
    assert!(first["backup"].is_string());
    assert!(l.engine.global_sync("codex", true, false).unwrap()["backup"].is_null());
    for version in ["second", "third"] {
        fs::write(l.seed.join("global/AGENTS.global.md"), version).unwrap();
        l.engine.global_sync("codex", true, true).unwrap();
    }
    let dir = l.engine.data.join("backups/codex");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    files.sort();
    assert_eq!(files.len(), 3);
    fs::create_dir(dir.join("z.bak")).unwrap();
    fs::write(dir.join("notes.txt"), "ignore").unwrap();
    fs::write(dir.join("empty.bak"), "").unwrap();
    let available = l.engine.global_backups("codex").unwrap();
    assert_eq!(available.len(), 3);
    assert_eq!(available[0], files[2].to_str().unwrap());
    assert_eq!(
        l.engine.global_status("codex", true).unwrap()["backup"],
        available[0]
    );
    assert_eq!(
        l.engine.global_backups("unknown").unwrap_err().code,
        Code::ErrHostUnknown
    );
    l.engine.global_rollback("codex", None).unwrap();
    assert_eq!(fs::read(&rule).unwrap(), b"second");
    l.engine
        .global_rollback("codex", files[1].to_str())
        .unwrap();
    assert_eq!(fs::read(&rule).unwrap(), original);
    let result = l
        .engine
        .global_rollback("codex", first["backup"].as_str())
        .unwrap();
    assert_eq!(result["restored"], 7);
    assert!(!rule.exists());
    assert!(!l.engine.home.join(".agents").exists());
    assert!(!l.engine.home.join(".codex").exists());
}

#[test]
fn latest_backup_survives_local_to_utc_filename_transition() {
    let l = Lab::new();
    l.source();
    let first = l.engine.global_sync("codex", true, false).unwrap();
    let dir = l.engine.data.join("backups/codex");
    let legacy = dir.join("20990101-120000-000-000.bak");
    fs::rename(dir.join(first["backup"].as_str().unwrap()), &legacy).unwrap();
    fs::File::options()
        .write(true)
        .open(&legacy)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000))
        .unwrap();
    fs::write(l.seed.join("global/AGENTS.global.md"), "new").unwrap();
    let latest = l.engine.global_sync("codex", true, true).unwrap();
    assert_eq!(
        l.engine.global_backups("codex").unwrap()[0],
        latest["backup"]
    );
    assert_eq!(
        l.engine.global_rollback("codex", None).unwrap()["backup"],
        latest["backup"]
    );
}

#[cfg(any(unix, windows))]
#[test]
fn global_sync_link_mode_is_idempotent_and_rolls_back_only_links() {
    let l = Lab::new();
    l.source();
    l.engine.global_sync("codex", false, false).unwrap();
    let rule = l.engine.home.join(".codex/AGENTS.md");
    let skill = l.engine.home.join(".agents/skills/tailor");
    assert!(rule.is_symlink() && skill.is_symlink());
    assert_eq!(
        canonical(&rule).unwrap(),
        l.seed.join("global/AGENTS.global.md")
    );
    assert_eq!(canonical(&skill).unwrap(), l.seed.join("skills/tailor"));
    assert!(l.engine.global_sync("codex", false, false).unwrap()["backup"].is_null());
    assert_eq!(
        l.engine.global_rollback("codex", None).unwrap()["restored"],
        7
    );
    assert!(!registry::present(&rule).unwrap() && !registry::present(&skill).unwrap());
    assert!(l.seed.join("skills/tailor/SKILL.md").is_file());
}

#[cfg(any(unix, windows))]
#[test]
fn dry_run_reports_the_whole_plan_without_writing_or_relinking() {
    let l = Lab::new();
    l.source();
    let lock = l.engine.data.join(".lock");
    fs::remove_file(&lock).unwrap();
    let preview = |copy, replace| {
        l.engine
            .global_sync_dry_run("codex", copy, replace)
            .unwrap()
    };
    let first = preview(false, false);
    let plan = first["plan"].as_array().unwrap();
    assert_eq!(plan.len(), source::SKILLS.len() + 1);
    assert!(plan.iter().all(|row| row["action"] == "create"));
    assert_eq!(first["blocked"], false);
    assert!(!lock.exists());
    assert!(!l.engine.data.join("backups").exists());
    assert!(!l.engine.home.join(".codex").exists());
    assert!(!l.engine.home.join(".agents").exists());

    let installed = l.engine.global_sync("codex", false, false).unwrap();
    let backup = l
        .engine
        .data
        .join("backups/codex")
        .join(installed["backup"].as_str().unwrap());
    let before = fs::read(&backup).unwrap();
    let skill = l.engine.home.join(".agents/skills/tailor");
    let target = fs::read_link(&skill).unwrap();
    let rule = l.engine.home.join(".codex/AGENTS.md");
    fs::remove_file(&rule).unwrap();
    fs::write(&rule, "keep my changes").unwrap();
    let _held = l.engine.lock().unwrap();
    let blocked = preview(false, false);
    assert_eq!(blocked["blocked"], true);
    assert_eq!(
        blocked["plan"][0],
        serde_json::json!({"item":"rule", "action":"conflict"})
    );
    assert!(
        blocked["plan"].as_array().unwrap()[1..]
            .iter()
            .all(|row| row["action"] == "keep")
    );
    let replace = preview(true, true);
    assert_eq!(replace["blocked"], false);
    assert!(
        replace["plan"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["action"] == "backup_and_replace")
    );
    assert_eq!(fs::read(&rule).unwrap(), b"keep my changes");
    assert_eq!(fs::read_link(&skill).unwrap(), target);
    assert_eq!(fs::read(&backup).unwrap(), before);
    assert_eq!(l.engine.global_backups("codex").unwrap().len(), 1);

    fs::remove_file(&rule).unwrap();
    fs::create_dir(&rule).unwrap();
    let impossible = preview(false, true);
    assert_eq!(impossible["blocked"], true);
    assert_eq!(impossible["plan"][0]["action"], "conflict");
    assert!(rule.is_dir());
}

#[test]
fn host_backup_rollback_and_manual_changes() {
    let l = Lab::new();
    l.source();
    let rule = l.engine.home.join(".codex/AGENTS.md");
    atomic(&rule, b"retain", false).unwrap();
    assert_eq!(
        l.engine.global_sync("codex", true, false).unwrap_err().code,
        Code::ErrConflict
    );
    assert!(!l.engine.home.join(".agents").exists());
    let output = l.engine.global_sync("codex", true, true).unwrap();
    assert!(output["backup"].as_str().unwrap().ends_with(".bak"));
    assert!(l.engine.global_sync("codex", true, false).is_ok());
    let projected = fs::read(&rule).unwrap();
    fs::write(&rule, "manual").unwrap();
    let err = l.engine.global_rollback("codex", None).unwrap_err();
    assert_eq!(err.code, Code::ErrDriftConflict);
    assert_eq!(err.params["item"], "rule");
    fs::write(&rule, &projected).unwrap();
    l.engine.global_rollback("codex", None).unwrap();
    assert_eq!(fs::read(&rule).unwrap(), b"retain");
    l.engine.global_sync("claude", true, false).unwrap();
    assert!(
        fs::read_to_string(l.engine.home.join(".claude/skills/tailor/SKILL.md"))
            .unwrap()
            .contains("disable-model-invocation: true")
    );
}

#[cfg(windows)]
#[test]
fn junction_is_a_conflict_and_rollback_restores_only_the_junction() {
    let l = Lab::new();
    l.source();
    let dest = l.engine.home.join(".agents/skills/tailor");
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    let target = l.seed.join("skills/tailor");
    let marker = target.join("untouched.txt");
    fs::write(&marker, "keep").unwrap();
    junction::create(&target, &dest).unwrap();
    for copy in [true, false] {
        let status = l.engine.global_status("codex", copy).unwrap();
        assert_eq!(status["items"]["tailor"], "CONFLICT");
        assert_eq!(
            l.engine.global_sync("codex", copy, false).unwrap_err().code,
            Code::ErrConflict
        );
    }
    let receipt = l.engine.global_sync("codex", true, true).unwrap();
    assert!(!registry::is_link(&fs::symlink_metadata(&dest).unwrap()));
    assert_eq!(fs::read(&marker).unwrap(), b"keep");
    fs::write(&marker, "changed only at target").unwrap();
    l.engine
        .global_rollback("codex", receipt["backup"].as_str())
        .unwrap();
    assert_eq!(junction::get_target(&dest).unwrap(), target);
    assert_eq!(fs::read(&marker).unwrap(), b"changed only at target");
}

#[cfg(any(unix, windows))]
#[test]
fn parent_alias_is_named_and_dangling_skill_remains_a_directory_link() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir as symlink;
    let l = Lab::new();
    l.source();
    let parent = l.engine.home.join(".codex");
    symlink(&l.repo, &parent).unwrap();
    let err = l.engine.global_sync("codex", true, true).unwrap_err();
    assert_eq!(err.code, Code::ErrUnsafePath);
    assert_eq!(err.params["path"], parent.to_str().unwrap());
    assert_eq!(err.params["reason"], "SYMLINK");
    assert!(!l.repo.join("AGENTS.md").exists());
    #[cfg(windows)]
    fs::remove_dir(&parent).unwrap();
    #[cfg(unix)]
    fs::remove_file(&parent).unwrap();
    let link = l.engine.home.join(".agents/skills/tailor");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    let absent = l.repo.join("absent");
    symlink(&absent, &link).unwrap();
    let sync = l.engine.global_sync("codex", true, true).unwrap();
    let file = l
        .engine
        .data
        .join("backups/codex")
        .join(sync["backup"].as_str().unwrap());
    let saved: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert!(
        saved
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["item"] == "tailor" && r["previous"]["Link"]["directory"] == true)
    );
    l.engine.global_rollback("codex", None).unwrap();
    assert_eq!(fs::read_link(link).unwrap(), absent);
}

#[test]
fn copied_skills_keep_safe_nested_assets_and_rewrite_links() {
    let l = Lab::new();
    l.source();
    let src = l.seed.join("skills/tailor");
    fs::create_dir_all(src.join("examples/deep")).unwrap();
    fs::write(src.join("examples/deep/guide.md"), "guide").unwrap();
    fs::write(src.join(".env.local"), "private").unwrap();
    fs::write(src.join("examples/secret.txt"), "private").unwrap();
    fs::write(
        src.join("examples/file.txt"),
        ["token", "=synthetic123"].concat(),
    )
    .unwrap();
    for (id, copy) in [("codex", true), ("claude", false)] {
        assert!(l.engine.global_backups(id).unwrap().is_empty());
        l.engine.global_sync(id, copy, false).unwrap();
        let out = l.engine.hosts().unwrap()[id].skills.join("tailor");
        assert_eq!(
            fs::read(out.join("examples/deep/guide.md")).unwrap(),
            b"guide"
        );
        assert!(out.join("agents/openai.yaml").is_file());
        for excluded in [".env.local", "examples/secret.txt", "examples/file.txt"] {
            assert!(!out.join(excluded).exists());
        }
        let body = fs::read_to_string(out.join("SKILL.md")).unwrap();
        assert!(body.contains("file:///"));
        assert_eq!(
            body.contains("disable-model-invocation: true"),
            id == "claude"
        );
        assert!(l.engine.global_sync(id, copy, false).unwrap()["backup"].is_null());
    }
}

#[cfg(any(unix, windows))]
#[test]
fn copy_rejects_linked_auxiliary_trees_before_any_installation() {
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir as symlink;
    let l = Lab::new();
    l.source();
    symlink(&l.repo, l.seed.join("skills/tailor/examples")).unwrap();
    for (id, copy) in [("codex", true), ("claude", false)] {
        let err = l.engine.global_sync(id, copy, true).unwrap_err();
        assert_eq!(err.code, Code::ErrUnsafePath);
        assert!(!l.engine.hosts().unwrap()[id].rule.exists());
        assert!(l.engine.global_backups(id).unwrap().is_empty());
    }
}

#[test]
fn short_lock_contention_recovers_and_failed_undo_does_not_abort_the_rest() {
    let l = Lab::new();
    let lock = l.engine.lock().unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(35));
        drop(lock);
    });
    let _acquired = l.engine.lock().unwrap();
    release.join().unwrap();
    let changes = ["first", "last"].map(|file| Change {
        path: l.repo.join(file),
        before: None,
        after: Some(b"initial".to_vec()),
    });
    let error = registry::transaction(&changes, || {
        fs::write(&changes[1].path, "manual")?;
        Err(Code::ErrConfig.with(serde_json::json!({"reason":"original"})))
    })
    .unwrap_err();
    assert_eq!(error.code, Code::ErrConfig);
    assert_eq!(error.params["reason"], "original");
    assert!(!changes[0].path.exists());
    assert_eq!(fs::read(&changes[1].path).unwrap(), b"manual");
}

#[test]
fn registry_lock_rollback_and_forward_compatible_config() {
    let l = Lab::new();
    let lock = l.engine.lock().unwrap();
    assert_eq!(l.engine.lock().unwrap_err().code, Code::ErrConflict);
    drop(lock);
    let config = l.engine.data.join("config.json");
    fs::write(&config, r#"{"theme":"Dark","future":{"a":1}}"#).unwrap();
    l.engine
        .update_config(|c| {
            c.language = registry::Language::English;
            Ok(())
        })
        .unwrap();
    assert_eq!(l.engine.config().unwrap().extensions["future"]["a"], 1);
    let path = l.repo.join("file");
    let change = Change {
        path: path.clone(),
        before: None,
        after: Some(vec![1]),
    };
    assert!(registry::transaction(&[change], || Err(Code::ErrConflict.into())).is_err());
    assert!(!path.exists());
}

#[test]
fn flywheel_requires_review_and_deduplicates() {
    let l = Lab::new();
    l.source();
    l.engine.project_init(&l.repo, Init::default()).unwrap();
    let lesson = l.repo.join("LESSONS.md");
    fs::write(
        lesson,
        "| 2026-10-20 | failed at /Users/private/test | avoid token=canary123 |\n",
    )
    .unwrap();
    let first = l.engine.flywheel(Default::default()).unwrap();
    let body = first["diff"].as_str().unwrap();
    assert!(!body.contains("canary123") && !body.contains("private/test"));
    assert_eq!(first["entries"], 1);
    let update = |id: &str| {
        l.engine.flywheel(flywheel::Options {
            apply: Some(id.into()),
            ..Default::default()
        })
    };
    assert_eq!(update("obsolete").unwrap_err().code, Code::ErrDriftConflict);
    update(first["preview"].as_str().unwrap()).unwrap();
    assert_eq!(l.engine.flywheel(Default::default()).unwrap()["entries"], 0);
}

#[test]
fn flywheel_selection_binds_review_and_only_consumes_successful_items() {
    let l = Lab::new();
    l.source();
    l.engine.project_init(&l.repo, Init::default()).unwrap();
    let lessons = l.repo.join("LESSONS.md");
    let upstream = l.seed.join("LESSONS.md");
    let registry = l.engine.data.join("projects.json");
    let before = fs::read(&registry).unwrap();
    fs::write(
        &lessons,
        "- beta\n- alpha token=canary-one\n- alpha token=<canary-two>\n- private-harness-fixture\n",
    )
    .unwrap();
    let legacy: flywheel::Options =
        serde_json::from_str(r#"{"export":null,"apply":null,"checkout":null}"#).unwrap();
    let batch = l.engine.flywheel(legacy).unwrap();
    assert_eq!(batch["entries"], 2);
    assert_eq!(batch["candidates"][0]["text"], "alpha [REDACTED:SECRET]");
    assert_eq!(batch["candidates"][1]["text"], "beta");
    assert!(!batch.to_string().contains("canary"));
    assert!(!batch.to_string().contains("private-harness-fixture"));
    let alpha = batch["candidates"][0]["id"].as_str().unwrap().to_owned();
    let beta = batch["candidates"][1]["id"].as_str().unwrap().to_owned();
    let select = |ids: Vec<String>| flywheel::Options {
        selected: Some(ids),
        ..Default::default()
    };
    let none = l.engine.flywheel(select(vec![])).unwrap();
    assert_eq!(none["entries"], 0);
    assert_eq!(none["diff"], "");
    let one = select(vec![alpha.clone(), alpha.clone()]);
    let preview = l.engine.flywheel(one.clone()).unwrap();
    assert_eq!(preview["entries"], 1);
    assert!(!preview.to_string().contains("beta"));
    assert_ne!(preview["preview"], batch["preview"]);
    let apply = |review: &Value| flywheel::Options {
        apply: Some(review["preview"].as_str().unwrap().into()),
        ..one.clone()
    };
    assert_eq!(
        l.engine.flywheel(apply(&batch)).unwrap_err().code,
        Code::ErrDriftConflict
    );
    assert_eq!(fs::read(&registry).unwrap(), before);
    assert!(!upstream.exists());
    l.engine.flywheel(apply(&preview)).unwrap();
    assert_eq!(
        fs::read_to_string(&upstream).unwrap(),
        "# LESSONS\n- alpha [REDACTED:SECRET]\n"
    );
    let pending = l.engine.flywheel(Default::default()).unwrap();
    assert_eq!(pending["entries"], 1);
    assert_eq!(pending["candidates"][0]["id"], beta);
    let out = l.repo.join("picked.md");
    let export = |ids| flywheel::Options {
        export: Some(out.clone()),
        ..select(ids)
    };
    assert_eq!(
        l.engine.flywheel(export(vec![])).unwrap_err().code,
        Code::ErrArguments
    );
    assert_eq!(
        l.engine
            .flywheel(export(vec![alpha, beta.clone()]))
            .unwrap_err()
            .code,
        Code::ErrDriftConflict
    );
    assert!(!out.exists());
    fs::write(&lessons, "- gamma\n- beta\n").unwrap();
    l.engine.flywheel(export(vec![beta])).unwrap();
    assert_eq!(fs::read_to_string(out).unwrap(), "- beta\n");
    let pending = l.engine.flywheel(Default::default()).unwrap();
    assert_eq!(pending["entries"], 1);
    assert_eq!(pending["candidates"][0]["text"], "gamma");
}

#[test]
fn read_only_exports_only_new_scrubbed_lessons() {
    let l = Lab::new();
    l.source();
    l.engine
        .update_config(|cfg| {
            cfg.sources[0].writable = false;
            Ok(())
        })
        .unwrap();
    let lessons = l.repo.join("LESSONS.md");
    let upstream = l.seed.join("LESSONS.md");
    fs::write(&upstream, "old upstream line").unwrap();
    fs::write(&lessons, "- old project history\n").unwrap();
    l.engine.project_init(&l.repo, Init::default()).unwrap();
    assert_eq!(l.engine.flywheel(Default::default()).unwrap()["entries"], 0);
    fs::write(&lessons, "- old project history\n- check password=\"synthetic secret phrase\"\n- private-harness-fixture\n").unwrap();
    let preview = l.engine.flywheel(Default::default()).unwrap();
    assert_eq!(preview["entries"], 1);
    assert!(!preview.to_string().contains("old"));
    let apply = flywheel::Options {
        apply: Some(preview["preview"].as_str().unwrap().to_owned()),
        ..Default::default()
    };
    assert_eq!(
        l.engine.flywheel(apply).unwrap_err().code,
        Code::ErrReadOnly
    );
    let export = l.repo.join("lessons-export.md");
    l.engine
        .flywheel(flywheel::Options {
            export: Some(export.clone()),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        fs::read_to_string(export).unwrap(),
        "- check [REDACTED:SECRET]\n"
    );
    assert_eq!(fs::read_to_string(upstream).unwrap(), "old upstream line");
    assert_eq!(l.engine.flywheel(Default::default()).unwrap()["entries"], 0);
}

#[test]
fn custom_host_mcp_validation_backup_and_rollback() {
    let l = Lab::new();
    l.source();
    l.engine
        .update_config(|cfg| {
            cfg.custom_hosts.insert(
                "test".into(),
                host::Host {
                    rule: "~/app/RULES.md".into(),
                    skills: "~/app/tools".into(),
                    mcp: Some("~/app/config.json".into()),
                },
            );
            Ok(())
        })
        .unwrap();
    let plan = l.engine.global_sync_dry_run("test", true, false).unwrap();
    assert_eq!(plan["dry_run"], true);
    assert_eq!(plan["plan"][0]["action"], "create");
    assert!(!l.engine.home.join("app/RULES.md").exists());
    l.engine.global_sync("test", true, false).unwrap();
    assert!(l.engine.home.join("app/RULES.md").is_file());
    for skill in source::SKILLS {
        assert!(
            l.engine
                .home
                .join("app/tools")
                .join(skill)
                .join("SKILL.md")
                .is_file()
        );
    }
    l.engine.global_sync("antigravity", true, false).unwrap();
    assert!(l.engine.home.join(".gemini/GEMINI.md").is_file());
    let mcp = l.engine.home.join("app/config.json");
    let original = r#"{"mcpServers":{}}"#;
    l.engine.write_mcp("test", original, false).unwrap();
    assert_eq!(
        l.engine
            .write_mcp("test", r#"{"mcpServers":[]}"#, true)
            .unwrap_err()
            .code,
        Code::ErrMcpInvalid
    );
    assert_eq!(
        l.engine.write_mcp("test", "{}", false).unwrap_err().code,
        Code::ErrConflict
    );
    let saved = l.engine.write_mcp("test", "{}", true).unwrap().unwrap();
    l.engine.global_rollback("test", Some(&saved)).unwrap();
    assert_eq!(fs::read_to_string(&mcp).unwrap(), original);
    l.engine
        .write_mcp("codex", "project_doc_max_bytes = 100\n[mcp_servers]", false)
        .unwrap();
    let report = l.engine.doctor(&l.repo).unwrap();
    assert_eq!(report["instructions"]["limit"], 100);
    assert!(report["caches"].as_array().unwrap().len() >= 6);
    fs::write(mcp, "broken").unwrap();
    assert_eq!(
        l.engine.doctor(&l.repo).unwrap_err().code,
        Code::ErrMcpInvalid
    );
}

#[test]
fn doctor_reports_runtime_shadow_warnings_without_blocking() {
    let l = Lab::new();
    let codex = l.engine.home.join(".codex");
    let custom = l.engine.home.join("custom-codex");
    let cli = l.engine.home.join(".gemini/skills/demo");
    let shared = l.engine.home.join(".gemini/config/skills/demo");
    let claude = l.engine.home.join(".claude/CLAUDE.md");
    let nested = l.repo.join("nested");
    for dir in [
        &codex,
        &custom,
        &cli,
        &shared,
        claude.parent().unwrap(),
        &nested,
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(cli.join("SKILL.md"), "cli").unwrap();
    fs::write(&claude, "line\r\n".repeat(200)).unwrap();
    fs::write(l.repo.join("AGENTS.md"), "base").unwrap();
    assert!(l.engine.runtime_warnings(&nested, &codex).is_empty());

    fs::write(codex.join("AGENTS.override.md"), "").unwrap();
    fs::write(custom.join("AGENTS.override.md"), "").unwrap();
    for dir in [&l.repo, &nested] {
        fs::write(dir.join("AGENTS.override.md"), "override").unwrap();
    }
    fs::write(shared.join("SKILL.md"), "shared").unwrap();
    fs::write(&claude, "line\r\n".repeat(200) + "last").unwrap();
    let budget = l.engine.current_instruction_budget(&nested).unwrap();
    let warnings = l.engine.runtime_warnings(&nested, &codex);
    assert_eq!(warnings.len(), 5);
    assert!(warnings.iter().all(|v| v["level"] == "warning"));
    for (scope, file) in [
        ("global", "~/.codex/AGENTS.override.md"),
        ("project", "AGENTS.override.md"),
        ("project", "nested/AGENTS.override.md"),
    ] {
        assert!(warnings.iter().any(|w| w["code"] == "CODEX_AGENTS_OVERRIDE"
            && w["scope"] == scope
            && w["path"] == file));
    }
    let custom_warnings = l.engine.runtime_warnings(&nested, &custom);
    assert!(
        custom_warnings
            .iter()
            .any(|w| w["code"] == "CODEX_HOME_NON_DEFAULT")
    );
    assert!(
        custom_warnings
            .iter()
            .any(|w| w["path"] == "$CODEX_HOME/AGENTS.override.md")
    );
    let report = l.engine.doctor(&nested).unwrap();
    let warnings = report["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w["code"] == "ANTIGRAVITY_SKILL_SHADOWED" && w["skill"] == "demo")
    );
    assert!(warnings.iter().any(|w| w["code"] == "CLAUDE_MD_LONG"));
    assert!(report["mcp"].is_array() && report["caches"].is_array());
    assert_eq!(report["instructions"]["bytes"], budget.bytes);
    assert!(!l.engine.data.exists());
}

#[cfg(any(unix, windows))]
#[test]
fn uat_redact_rejects_symlinks_in_the_file_or_parent() {
    #[cfg(unix)]
    use std::os::unix::fs::{symlink as symlink_dir, symlink as symlink_file};
    #[cfg(windows)]
    use std::os::windows::fs::{symlink_dir, symlink_file};

    let l = Lab::new();
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    l.engine.uat_init(&l.repo, Some("shadow")).unwrap();
    let active = l.repo.join("uat-report/active/shadow");
    let external = l.repo.join("outside");
    fs::create_dir(&external).unwrap();
    let real = external.join("real.md");
    fs::write(&real, "unchanged").unwrap();
    symlink_file(&real, active.join("link.md")).unwrap();
    symlink_dir(&external, active.join("linked")).unwrap();
    for relative in ["link.md", "linked/real.md"] {
        let file = Path::new("uat-report/active/shadow").join(relative);
        assert_eq!(
            l.engine.uat_redact(&l.repo, &file).unwrap_err().code,
            Code::ErrUnsafePath
        );
    }
    assert!(active.join("link.md").is_symlink() && active.join("linked").is_symlink());
    assert_eq!(fs::read_to_string(real).unwrap(), "unchanged");
}

#[test]
fn batch_preflight_scans_utf16_index_and_unstaged_changes_without_a_live_source() {
    let l = Lab::new();
    l.source();
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    let mut wide = vec![0xff, 0xfe];
    wide.extend(
        "标题\r\n\r\npassword=\"canary phrase\""
            .encode_utf16()
            .flat_map(u16::to_le_bytes),
    );
    fs::write(l.repo.join("wide.txt"), wide).unwrap();
    fs::write(l.repo.join("file with spaces.md"), "ok").unwrap();
    fs::write(l.repo.join("local.txt"), "ok").unwrap();
    fs::write(l.repo.join("empty"), []).unwrap();
    native(
        &l.repo,
        &[
            "add",
            "--",
            "wide.txt",
            "file with spaces.md",
            "local.txt",
            "empty",
        ],
    );
    fs::write(l.repo.join("wide.txt"), "clean").unwrap();
    fs::write(
        l.repo.join("file with spaces.md"),
        "private-harness-fixture",
    )
    .unwrap();
    fs::write(l.repo.join("local.txt"), "/home/user/test").unwrap();
    fs::rename(&l.seed, l.seed.with_file_name("moved-source")).unwrap();
    let err = l.engine.preflight(&l.repo).unwrap_err();
    assert_eq!(err.code, Code::ErrPreflight);
    assert_eq!(err.params["scanned"], 4);
    assert!(
        err.params["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|issue| issue["path"] == "wide.txt"
                && issue["line"] == 3
                && issue["rule"] == "PLAINTEXT_CREDENTIAL")
    );
    for code in ["PLAINTEXT_CREDENTIAL", "ABSOLUTE_PATH", "PRIVATE_SOURCE"] {
        assert!(err.params.to_string().contains(code));
    }
    for raw in ["canary", "/home/user/test", "private-harness-fixture"] {
        assert!(!err.params.to_string().contains(raw));
    }
}

#[test]
fn unsafe_paths_and_simultaneous_journeys_leave_existing_files_intact() {
    let l = Lab::new();
    for id in [
        "../disk",
        "NUL",
        "COM7.txt",
        "LPT2",
        "fake:path",
        "trailing.",
    ] {
        assert!(registry::name(id).is_err());
    }
    for rel in [
        "../outside",
        "docs/../../outside",
        ".git/info/exclude",
        "/absolute",
    ] {
        assert!(registry::under(&l.repo, rel).is_err());
    }
    fs::write(l.repo.join(".gitignore"), "/uat-report/\n").unwrap();
    l.engine.uat_init(&l.repo, Some("alpha")).unwrap();
    assert_eq!(
        l.engine.uat_init(&l.repo, Some("beta")).unwrap_err().code,
        Code::ErrActiveJourney
    );
    let outside = l.repo.join("business.md");
    fs::write(&outside, "retain").unwrap();
    assert_eq!(
        l.engine.uat_redact(&l.repo, &outside).unwrap_err().code,
        Code::ErrUnsafePath
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "retain");
    native(&l.repo, &["add", "-f", "--", "uat-report/uat-vault.sh"]);
    assert_eq!(
        l.engine.uat_init(&l.repo, None).unwrap_err().code,
        Code::ErrUatTracked
    );
}
