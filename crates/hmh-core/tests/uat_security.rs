//! Stateful in-memory keyring and disposable CDP peer; never touches native user credentials.
#![forbid(unsafe_code)]
use hmh_core::{
    Code, Engine,
    uat::{self, AuthorizationState, Destination, Injection, KeyUpdate, Kind, Readiness, Request},
};
use keyring::credential::{Credential, CredentialApi, CredentialBuilderApi};
use serde_json::{Value, json};
use std::{
    any::Any,
    collections::BTreeMap,
    fs,
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, Mutex, Once,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use tungstenite::Message;
use zeroize::Zeroizing;

type Secrets = Arc<Mutex<BTreeMap<String, Zeroizing<Vec<u8>>>>>;
struct MemoryBuilder(Secrets);
struct MemoryCredential {
    id: String,
    secrets: Secrets,
}
impl CredentialBuilderApi for MemoryBuilder {
    fn build(
        &self,
        _: Option<&str>,
        service: &str,
        user: &str,
    ) -> keyring::Result<Box<Credential>> {
        Ok(Box::new(MemoryCredential {
            id: format!("{service}/{user}"),
            secrets: self.0.clone(),
        }))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}
impl CredentialApi for MemoryCredential {
    fn set_secret(&self, value: &[u8]) -> keyring::Result<()> {
        self.secrets
            .lock()
            .unwrap()
            .insert(self.id.clone(), Zeroizing::new(value.to_vec()));
        Ok(())
    }
    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        self.secrets
            .lock()
            .unwrap()
            .get(&self.id)
            .map(|v| v.to_vec())
            .ok_or(keyring::Error::NoEntry)
    }
    fn delete_credential(&self) -> keyring::Result<()> {
        self.secrets
            .lock()
            .unwrap()
            .remove(&self.id)
            .map(|_| ())
            .ok_or(keyring::Error::NoEntry)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
fn repository(root: &Path) {
    fs::create_dir_all(root).unwrap();
    git(root, &["init", "-q", "--template="]);
    fs::write(root.join(".gitignore"), "/uat-report/\n").unwrap();
}
fn fixture() -> (tempfile::TempDir, Engine, PathBuf) {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        keyring::set_default_credential_builder(Box::new(MemoryBuilder(Arc::default())))
    });
    let tmp = tempfile::tempdir().unwrap();
    // Reuse the engine's trusted-path normalization, including macOS /var and Windows prefixes.
    let root = Engine::new(tmp.path().to_path_buf()).home.join("repo");
    repository(&root);
    let engine = Engine::new(root.with_file_name("profile"));
    engine.uat_init(&root, Some("login")).unwrap();
    (tmp, engine, root)
}
fn request(kind: Kind, origin: Option<&str>) -> Request {
    Request {
        desc: "test account".into(),
        kind,
        origin: origin.map(Into::into),
    }
}
fn store(engine: &Engine, root: &Path) {
    engine
        .uat_edit(
            root,
            "LOGIN",
            Some(request(Kind::Token, Some("https://uat.example.invalid"))),
            Zeroizing::new("synthetic-probe".into()),
            None,
        )
        .unwrap();
}
fn encrypted(engine: &Engine, root: &Path) -> PathBuf {
    engine
        .data
        .join("vault")
        .join(uat::repo_id(root).unwrap())
        .join("secrets.enc.json")
}
fn password() -> Zeroizing<String> {
    Zeroizing::new("synthetic backup passphrase".into())
}

#[test]
fn proposal_mismatch_and_rebinding_never_require_reentering_plaintext() {
    let (_tmp, engine, root) = fixture();
    store(&engine, &root);
    let before = fs::read(encrypted(&engine, &root)).unwrap();
    engine
        .uat_request(
            &root,
            "LOGIN",
            request(Kind::Password, Some("https://uat.example.invalid")),
        )
        .unwrap();
    assert_eq!(
        engine.uat_status(&root).unwrap()[0].status,
        Readiness::TypeMismatch
    );
    engine
        .uat_key_update(
            &root,
            "LOGIN",
            KeyUpdate {
                kind: Some(Kind::Password),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        engine.uat_status(&root).unwrap()[0].status,
        Readiness::Ready
    );
    engine
        .uat_request(
            &root,
            "LOGIN",
            request(Kind::Password, Some("https://second.example.invalid")),
        )
        .unwrap();
    assert_eq!(
        engine.uat_status(&root).unwrap()[0].status,
        Readiness::OriginMismatch
    );
    engine
        .uat_key_update(
            &root,
            "LOGIN",
            KeyUpdate {
                origin: Some("https://second.example.invalid/path".into()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        engine.uat_status(&root).unwrap()[0].status,
        Readiness::Ready
    );
    let after = fs::read(encrypted(&engine, &root)).unwrap();
    assert_ne!(before, after);
    assert!(
        !String::from_utf8(after)
            .unwrap()
            .contains("synthetic-probe")
    );
    engine
        .uat_key_update(
            &root,
            "LOGIN",
            KeyUpdate {
                clear_origin: true,
                ..Default::default()
            },
        )
        .unwrap();
    let error = engine
        .uat_inject(
            &root,
            Injection {
                journey: "login",
                cdp: "http://127.0.0.1:9222",
                key: "LOGIN",
                destination: Destination::Field("input"),
                submit: false,
                mask_after: false,
            },
        )
        .unwrap_err();
    assert_eq!(error.params["reason"], "KEY_ORIGIN_UNBOUND");
}

#[test]
fn encrypted_backup_restores_after_keyring_reset_and_rebinds_on_a_new_machine() {
    let (_tmp, engine, root) = fixture();
    store(&engine, &root);
    let backup = root.with_file_name("backup.hmh");
    engine.uat_export(&root, &backup, password()).unwrap();
    let ciphertext = fs::read(&backup).unwrap();
    assert!(!String::from_utf8_lossy(&ciphertext).contains("synthetic-probe"));
    let original = fs::read(encrypted(&engine, &root)).unwrap();
    assert_eq!(
        engine
            .uat_import(&root, &backup, password(), false)
            .unwrap_err()
            .code,
        Code::ErrConflict
    );
    assert_eq!(
        engine
            .uat_import(
                &root,
                &backup,
                Zeroizing::new("incorrect long password".into()),
                true
            )
            .unwrap_err()
            .code,
        Code::ErrVaultIntegrity
    );
    assert_eq!(fs::read(encrypted(&engine, &root)).unwrap(), original);
    let entry = keyring::Entry::new("hello-my-harness.uat", &uat::repo_id(&root).unwrap()).unwrap();
    entry.delete_credential().unwrap();
    assert_eq!(
        engine.uat_status(&root).unwrap_err().code,
        Code::SecretMissing
    );
    assert_eq!(
        engine.uat_import(&root, &backup, password(), true).unwrap()["recovered_keyring"],
        true
    );
    assert_eq!(
        engine.uat_status(&root).unwrap()[0].status,
        Readiness::Ready
    );
    let destination = root.with_file_name("new-machine");
    repository(&destination);
    engine
        .uat_import(&destination, &backup, password(), false)
        .unwrap();
    assert_ne!(
        uat::repo_id(&root).unwrap(),
        uat::repo_id(&destination).unwrap()
    );
    assert_eq!(
        engine.uat_status(&destination).unwrap()[0].status,
        Readiness::Ready
    );
    let restored = fs::read(encrypted(&engine, &destination)).unwrap();
    assert_ne!(restored, original);
    let schema = fs::read(destination.join("uat-report/uat-secrets.schema.json")).unwrap();
    fs::write(encrypted(&engine, &destination), original).unwrap();
    assert_eq!(
        engine.uat_status(&destination).unwrap()[0].status,
        Readiness::Corrupt
    );
    assert_eq!(
        fs::read(destination.join("uat-report/uat-secrets.schema.json")).unwrap(),
        schema
    );
    engine
        .uat_edit(
            &root,
            "EXTRA",
            Some(Request {
                desc: "extra account".into(),
                kind: Kind::Password,
                origin: None,
            }),
            Zeroizing::new("different-synthetic-value".into()),
            None,
        )
        .unwrap();
    let before_recovery = fs::read(encrypted(&engine, &root)).unwrap();
    entry.delete_credential().unwrap();
    assert_eq!(
        engine
            .uat_import(&root, &backup, password(), true)
            .unwrap_err()
            .params["reason"],
        "INCOMPLETE_RECOVERY"
    );
    assert_eq!(
        fs::read(encrypted(&engine, &root)).unwrap(),
        before_recovery
    );
}

#[test]
fn backup_header_tampering_and_unbounded_kdf_profiles_are_rejected_without_writes() {
    let (_tmp, engine, root) = fixture();
    store(&engine, &root);
    let backup = root.with_file_name("backup.hmh");
    engine.uat_export(&root, &backup, password()).unwrap();
    let before = fs::read(encrypted(&engine, &root)).unwrap();
    let bytes = fs::read(&backup).unwrap();
    for (field, value) in [
        ("source_repo", json!("0".repeat(64))),
        ("memory_kib", json!(u32::MAX)),
        ("version", json!(2)),
    ] {
        let mut data: Value = serde_json::from_slice(&bytes).unwrap();
        data["header"][field] = value;
        fs::write(&backup, serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(
            engine
                .uat_import(&root, &backup, password(), true)
                .unwrap_err()
                .code,
            Code::ErrVaultIntegrity
        );
        assert_eq!(fs::read(encrypted(&engine, &root)).unwrap(), before);
    }
}

struct Browser {
    endpoint: String,
    stop: Arc<AtomicBool>,
    fills: Arc<AtomicUsize>,
    origin: Arc<Mutex<String>>,
    methods: Arc<Mutex<Vec<String>>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Browser {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!(
            "ws://{}/devtools/browser/fixture",
            listener.local_addr().unwrap()
        );
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let fills = Arc::new(AtomicUsize::new(0));
        let origin = Arc::new(Mutex::new(String::from("https://uat.example.invalid")));
        let methods = Arc::new(Mutex::new(Vec::new()));
        let seen = methods.clone();
        let (shutdown, filled, site) = (stop.clone(), fills.clone(), origin.clone());
        let worker = thread::spawn(move || {
            while !shutdown.load(Ordering::SeqCst) {
                let (stream, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(_) => break,
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut ws = tungstenite::accept(stream).unwrap();
                while let Ok(Message::Text(text)) = ws.read() {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    seen.lock()
                        .unwrap()
                        .push(request["method"].as_str().unwrap().to_owned());
                    let url = site.lock().unwrap().clone();
                    let result = match request["method"].as_str().unwrap() {
                        "Target.createBrowserContext" => json!({"browserContextId":"isolated"}),
                        "Target.createTarget" => json!({"targetId":"page"}),
                        "Target.getTargetInfo" => {
                            json!({"targetInfo":{"browserContextId":"isolated","type":"page","targetId":"page","url":url}})
                        }
                        "Target.attachToTarget" => json!({"sessionId":"session"}),
                        "Page.getFrameTree" => {
                            json!({"frameTree":{"frame":{"id":"main","url":url}}})
                        }
                        "Page.createIsolatedWorld" => json!({"executionContextId":1}),
                        "Runtime.callFunctionOn" => {
                            filled.fetch_add(1, Ordering::SeqCst);
                            json!({"result":{"value":true}})
                        }
                        "Target.disposeBrowserContext" => json!({}),
                        _ => panic!("unexpected CDP method"),
                    };
                    ws.send(Message::text(
                        json!({"id":request["id"],"result":result}).to_string(),
                    ))
                    .unwrap();
                }
            }
        });
        Self {
            endpoint,
            stop,
            fills,
            origin,
            methods,
            worker: Some(worker),
        }
    }
}
impl Drop for Browser {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let joined = self.worker.take().unwrap().join();
        if !thread::panicking() {
            joined.unwrap();
        }
    }
}

#[test]
fn injection_queues_once_approval_allows_reuse_and_revocation_blocks_it() {
    let (_tmp, engine, root) = fixture();
    store(&engine, &root);
    let browser = Browser::new();
    let inject = || {
        engine.uat_inject(
            &root,
            Injection {
                journey: "login",
                cdp: &browser.endpoint,
                key: "LOGIN",
                destination: Destination::LocalStorage("access"),
                submit: false,
                mask_after: false,
            },
        )
    };
    let first = inject().unwrap_err();
    assert_eq!(first.code, Code::ErrManualRequired);
    assert_eq!(
        first.params["request_id"],
        inject().unwrap_err().params["request_id"]
    );
    let pending = engine.uat_authorizations(&root, None).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].state, AuthorizationState::Pending);
    let result = engine.uat_authorization_approve(&root, &pending[0], None);
    assert!(
        result.is_ok(),
        "{result:?}; methods: {:?}",
        browser.methods.lock().unwrap()
    );
    let approved = result.unwrap();
    assert_eq!(
        approved.expires_at.unwrap() - approved.approved_at.unwrap(),
        3600
    );
    for _ in 0..2 {
        assert_eq!(inject().unwrap()["action"], "local-storage");
    }
    assert_eq!(browser.fills.load(Ordering::SeqCst), 2);
    *browser.origin.lock().unwrap() = "https://other.example.invalid".into();
    assert_eq!(
        inject().unwrap_err().params["reason"],
        "PAGE_ORIGIN_CHANGED"
    );
    *browser.origin.lock().unwrap() = "https://uat.example.invalid".into();
    assert_eq!(
        engine
            .uat_authorization_revoke(&root, Some(&approved.id), None)
            .unwrap(),
        1
    );
    assert_eq!(inject().unwrap_err().code, Code::ErrManualRequired);
    let history = engine.uat_authorizations(&root, Some("login")).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].state, AuthorizationState::Revoked);
    assert_eq!(history[1].state, AuthorizationState::Pending);
    assert_eq!(browser.fills.load(Ordering::SeqCst), 2);
    engine.uat_archive(&root, Some("login"), "done").unwrap();
    assert!(
        engine
            .uat_authorizations(&root, None)
            .unwrap()
            .iter()
            .all(|item| item.state == AuthorizationState::Revoked)
    );
    assert_eq!(
        engine
            .uat_authorization_revoke(&root, Some(&approved.id), None)
            .unwrap(),
        0
    );
}

#[test]
fn submodules_and_rebuilt_worktrees_use_a_canonical_shared_vault_identity() {
    let (_tmp, engine, root) = fixture();
    let common = root.join(".git/modules/sub");
    fs::create_dir_all(common.parent().unwrap()).unwrap();
    let submodule = root.join("sub");
    git(
        &root,
        &[
            "init",
            "-q",
            "--template=",
            "--separate-git-dir",
            common.to_str().unwrap(),
            submodule.to_str().unwrap(),
        ],
    );
    assert_ne!(
        uat::repo_id(&root).unwrap(),
        uat::repo_id(&submodule).unwrap()
    );
    assert_eq!(uat::repo_id(&submodule).unwrap(), hmh_repo_path_id(&common));
    let other = root.with_file_name("worktree");
    let upstream = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    git(
        &root,
        &[
            "fetch",
            "--quiet",
            "--update-shallow",
            "--no-tags",
            upstream.to_str().unwrap(),
            "HEAD",
        ],
    );
    for _ in 0..2 {
        git(
            &root,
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
        fs::write(other.join(".gitignore"), "/uat-report/\n").unwrap();
        assert_eq!(uat::repo_id(&root).unwrap(), uat::repo_id(&other).unwrap());
        engine
            .uat_request(&other, "OTHER", request(Kind::Text, None))
            .unwrap();
        git(
            &root,
            &["worktree", "remove", "--force", other.to_str().unwrap()],
        );
    }
}

fn hmh_repo_path_id(path: &Path) -> String {
    use sha2::{Digest, Sha256};
    let path = fs::canonicalize(path).unwrap();
    let text = path.to_str().unwrap();
    #[cfg(windows)]
    let text = text
        .strip_prefix(r"\\?\")
        .unwrap_or(text)
        .replace('\\', "/")
        .to_lowercase();
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

#[test]
fn authorization_child_process() {
    let Some(root) = std::env::var_os("HMH_LOCK_TEST_ROOT") else {
        return;
    };
    let profile = std::env::var_os("HMH_LOCK_TEST_PROFILE").unwrap();
    let engine = Engine::new(profile.into());
    for index in 0..8 {
        let started = Instant::now();
        loop {
            match engine.uat_authorization_request(
                Path::new(&root),
                "login",
                &format!("https://site-{index}.example.invalid"),
                "http://127.0.0.1:9222",
            ) {
                Ok(_) => break,
                // Each API call bounds its lock wait; retry contention, never drift or data errors.
                Err(error)
                    if error.code == Code::ErrConflict
                        && started.elapsed() < Duration::from_secs(10) =>
                {
                    thread::sleep(Duration::from_millis(20));
                }
                Err(error) => panic!("authorization request failed: {error:?}"),
            }
        }
    }
}

#[test]
fn separate_processes_and_worktrees_do_not_lose_shared_queue_writes() {
    use std::process::Stdio;
    let (_tmp, engine, root) = fixture();
    let other = root.with_file_name("other");
    let upstream = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    git(
        &root,
        &[
            "fetch",
            "--quiet",
            "--update-shallow",
            "--no-tags",
            upstream.to_str().unwrap(),
            "HEAD",
        ],
    );
    git(
        &root,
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
    fs::write(other.join(".gitignore"), "/uat-report/\n").unwrap();
    engine.uat_init(&other, Some("login")).unwrap();
    let workers: Vec<_> = [&root, &other]
        .into_iter()
        .map(|repo| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "authorization_child_process", "--nocapture"])
                .env("HMH_LOCK_TEST_ROOT", repo)
                .env("HMH_LOCK_TEST_PROFILE", &engine.home)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for worker in workers {
        let output = worker.wait_with_output().unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    assert_eq!(engine.uat_authorizations(&root, None).unwrap().len(), 8);
    assert_eq!(engine.uat_authorizations(&other, None).unwrap().len(), 8);
    let history: Value = serde_json::from_slice(
        &fs::read(encrypted(&engine, &root).with_file_name("authorizations.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(history["items"].as_array().unwrap().len(), 16);
}
