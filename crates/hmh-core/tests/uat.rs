//! The mock keyring has no persistence between entries. Keep it in this test
//! executable so no other tests or native credential stores are affected.
use hmh_core::{
    Code, Engine,
    uat::{Kind, Request, repo_id},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Once};
use zeroize::Zeroizing;

fn fixture() -> (tempfile::TempDir, Engine, PathBuf, PathBuf) {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        keyring::set_default_credential_builder(keyring::mock::default_credential_builder())
    });
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("plain");
    fs::create_dir(&root).unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q", "--template="])
            .current_dir(&root)
            .status()
            .unwrap()
            .success()
    );
    fs::write(root.join(".gitignore"), "/uat-report/\n").unwrap();
    fs::create_dir(dir.path().join("profile")).unwrap();
    let engine = Engine::new(dir.path().join("profile"));
    let vault = engine
        .data
        .join("vault")
        .join(repo_id(&root).unwrap())
        .join("secrets.enc.json");
    (dir, engine, root, vault)
}

fn request(desc: &str) -> Request {
    Request {
        kind: Kind::Text,
        desc: desc.to_owned(),
        origin: None,
    }
}

#[test]
fn short_values_may_overlap_labels_but_cannot_be_disclosed_as_assignments() {
    for value in ["test", "a", "1"] {
        let (_dir, engine, root, vault) = fixture();
        engine
            .uat_edit(
                &root,
                "test-a1",
                Some(request("test account 1")),
                Zeroizing::new(value.to_owned()),
                None,
            )
            .unwrap();
        assert!(vault.is_file());
    }
    let token_label = ["token", "=admin"].concat();
    for (value, desc) in [
        ("admin", token_label.as_str()),
        ("test", "test"),
        ("long-probe", "login long-probe example"),
    ] {
        let (_dir, engine, root, vault) = fixture();
        let err = engine
            .uat_edit(
                &root,
                "LOGIN",
                Some(request(desc)),
                Zeroizing::new(value.to_owned()),
                None,
            )
            .unwrap_err();
        assert_eq!(err.code, Code::ErrSecretInput);
        assert!(!vault.exists());
    }
}

#[test]
fn descriptions_allow_field_roles_but_reject_credential_patterns() {
    let (_dir, engine, root, _) = fixture();
    for label in [
        ["password", ": login form"].concat(),
        ["token", "=admin"].concat(),
    ] {
        engine.uat_request(&root, "LOGIN", request(&label)).unwrap();
    }
    for input in [
        ["password", "=synthetic123"].concat(),
        ["token", "=admin-extra"].concat(),
        ["Bearer ", "synthetic123"].concat(),
        ["ghp_", "synthetic123"].concat(),
        ["password", ": login form ", "token", "=abc"].concat(),
    ] {
        assert_eq!(
            engine
                .uat_request(&root, "LOGIN", request(&input))
                .unwrap_err()
                .code,
            Code::ErrSecretInput
        );
    }
}

#[test]
fn existing_vault_without_keyring_preserves_all_declared_statuses() {
    let (_dir, engine, root, path) = fixture();
    engine.uat_request(&root, "B", request("other")).unwrap();
    engine
        .uat_edit(
            &root,
            "A",
            Some(request("account")),
            Zeroizing::new("synthetic-probe".into()),
            None,
        )
        .unwrap();
    let bytes = fs::read(&path).unwrap();
    let err = engine.uat_status(&root).unwrap_err();
    assert_eq!(err.code, Code::SecretMissing);
    assert_eq!(
        err.params,
        json!({"reason":"KEYRING_MISSING","keys":[
            {"key":"A","desc":"account","status":"missing"},
            {"key":"B","desc":"other","status":"missing"}
        ]})
    );
    let edit = engine
        .uat_edit(
            &root,
            "B",
            None,
            Zeroizing::new("different-probe".into()),
            None,
        )
        .unwrap_err();
    assert_eq!(edit.params["reason"], "KEYRING_MISSING");
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn removing_a_key_preserves_unrelated_ciphertext_and_internal_grants() {
    let (_dir, engine, root, path) = fixture();
    engine.uat_request(&root, "B", request("other")).unwrap();
    engine
        .uat_edit(
            &root,
            "A",
            Some(request("account")),
            Zeroizing::new("synthetic-probe".into()),
            None,
        )
        .unwrap();
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let record = data["records"]["A"].clone();
    data["records"]["B"] = record.clone();
    data["records"]["@permission/test"] = record.clone();
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(
        engine
            .uat_remove(&root, "@permission/test")
            .unwrap_err()
            .code,
        Code::ErrSecretFormat
    );
    for _ in 0..2 {
        engine.uat_remove(&root, "A").unwrap();
    }
    let after: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(after["records"].get("A").is_none());
    assert_eq!(after["records"]["B"], record);
    assert_eq!(after["records"]["@permission/test"], record);
    let schema: Value =
        serde_json::from_slice(&fs::read(root.join("uat-report/uat-secrets.schema.json")).unwrap())
            .unwrap();
    assert_eq!(schema, json!({"B":{"desc":"other","type":"text"}}));
}

#[test]
fn corrupt_envelope_does_not_erase_the_schema_on_remove() {
    let (_dir, engine, root, path) = fixture();
    engine.uat_request(&root, "A", request("account")).unwrap();
    let schema = root.join("uat-report/uat-secrets.schema.json");
    let before = fs::read(&schema).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "{").unwrap();
    assert_eq!(
        engine.uat_remove(&root, "A").unwrap_err().code,
        Code::ErrVaultIntegrity
    );
    let err = engine.uat_status(&root).unwrap_err();
    assert_eq!(err.code, Code::ErrVaultIntegrity);
    assert_eq!(err.params["keys"][0]["status"], "corrupt");
    assert_eq!(fs::read(&schema).unwrap(), before);
    assert_eq!(fs::read(&path).unwrap(), b"{");
    fs::remove_file(&path).unwrap();
    engine.uat_remove(&root, "A").unwrap();
    assert!(engine.uat_status(&root).unwrap().is_empty());
    assert!(!path.exists());
}

#[test]
fn removing_the_last_encrypted_key_leaves_no_stale_vault() {
    let (_dir, engine, root, path) = fixture();
    engine
        .uat_edit(
            &root,
            "ONLY",
            Some(request("fixture")),
            Zeroizing::new("synthetic-probe".into()),
            None,
        )
        .unwrap();
    assert!(path.is_file());
    engine.uat_remove(&root, "ONLY").unwrap();
    assert!(!path.exists());
    assert!(engine.uat_status(&root).unwrap().is_empty());
}
