use super::{Kind, Repo};
use crate::{
    Code, Result,
    registry::{Change, guard, present, transaction},
};
use aes_gcm::{
    AeadInPlace, Aes256Gcm, KeyInit, Nonce,
    aead::{OsRng, rand_core::RngCore},
};
use data_encoding::{BASE32_NOPAD, BASE64};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::Sha256;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use zeroize::{Zeroize, Zeroizing};

pub(super) fn random_error(_: aes_gcm::aead::rand_core::Error) -> crate::Error {
    Code::ErrKeyring.with(serde_json::json!({"reason":"RANDOM_UNAVAILABLE"}))
}

#[derive(Serialize, Deserialize)]
pub(super) struct Sealed {
    #[serde(default = "legacy_version")]
    version: u8,
    nonce: String,
    ciphertext: String,
    pub kind: Kind,
    pub origin: Option<String>,
}

fn legacy_version() -> u8 {
    1
}

fn aad(version: u8, repo: &str, key: &str, kind: Kind, origin: Option<&str>) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&(version, repo, key, kind, origin))?)
}

fn encryption_key(master: &[u8], repo: &str, key: &str, version: u8) -> Result<Zeroizing<Vec<u8>>> {
    if master.len() != 32 {
        return Err(Code::ErrVaultIntegrity.into());
    }
    if version == 1 {
        return Ok(Zeroizing::new(master.to_vec()));
    }
    if version != 2 {
        return Err(Code::ErrVaultIntegrity.into());
    }
    let purpose = if key.starts_with("@permission/") {
        "authorization"
    } else if key.starts_with("@storage/") {
        "browser-storage"
    } else {
        "credential"
    };
    let info = serde_json::to_vec(&("hello-my-harness.uat", version, purpose, key))?;
    let mut derived = Zeroizing::new(vec![0; 32]);
    Hkdf::<Sha256>::new(Some(repo.as_bytes()), master)
        .expand(&info, &mut derived)
        .map_err(|_| Code::ErrVaultIntegrity)?;
    Ok(derived)
}

impl Sealed {
    fn seal(
        master: &[u8],
        repo: &str,
        key: &str,
        kind: Kind,
        origin: Option<String>,
        bytes: &[u8],
    ) -> Result<Self> {
        let version = 2;
        let derived = encryption_key(master, repo, key, version)?;
        let cipher = Aes256Gcm::new_from_slice(&derived).map_err(|_| Code::ErrVaultIntegrity)?;
        let mut nonce = [0; 12];
        OsRng.try_fill_bytes(&mut nonce).map_err(random_error)?;
        let mut buf = Zeroizing::new(Vec::with_capacity(bytes.len() + 16));
        buf.extend_from_slice(bytes);
        cipher
            .encrypt_in_place(
                Nonce::from_slice(&nonce),
                &aad(version, repo, key, kind, origin.as_deref())?,
                &mut *buf,
            )
            .map_err(|_| Code::ErrVaultIntegrity)?;
        Ok(Self {
            version,
            nonce: BASE64.encode(&nonce),
            ciphertext: BASE64.encode(&buf),
            kind,
            origin,
        })
    }

    fn open(&self, master: &[u8], repo: &str, key: &str) -> Result<Zeroizing<Vec<u8>>> {
        let derived = encryption_key(master, repo, key, self.version)?;
        let cipher = Aes256Gcm::new_from_slice(&derived).map_err(|_| Code::ErrVaultIntegrity)?;
        let nonce = BASE64
            .decode(self.nonce.as_bytes())
            .map_err(|_| Code::ErrVaultIntegrity)?;
        if nonce.len() != 12 {
            return Err(Code::ErrVaultIntegrity.into());
        }
        let mut buf = Zeroizing::new(
            BASE64
                .decode(self.ciphertext.as_bytes())
                .map_err(|_| Code::ErrVaultIntegrity)?,
        );
        cipher
            .decrypt_in_place(
                Nonce::from_slice(&nonce),
                &aad(self.version, repo, key, self.kind, self.origin.as_deref())?,
                &mut *buf,
            )
            .map_err(|_| Code::ErrVaultIntegrity)?;
        Ok(buf)
    }
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    version: u8,
    records: BTreeMap<String, Sealed>,
}

impl Default for Envelope {
    fn default() -> Self {
        Self {
            version: 2,
            records: BTreeMap::new(),
        }
    }
}

/// Only private UAT operations can unseal a record. No public read API.
pub(super) struct Vault {
    id: String,
    path: PathBuf,
    master: Zeroizing<Vec<u8>>,
    data: Envelope,
    before: Option<Vec<u8>>,
}

impl Vault {
    fn read(path: &Path) -> Result<(Envelope, Option<Vec<u8>>)> {
        guard(path)?;
        if !present(path)? {
            return Ok((Envelope::default(), None));
        }
        let bytes = fs::read(path)?;
        let data: Envelope = serde_json::from_slice(&bytes).map_err(|_| Code::ErrVaultIntegrity)?;
        if !matches!(data.version, 1 | 2)
            || data.records.values().any(|r| r.version != data.version)
        {
            return Err(Code::ErrVaultIntegrity.into());
        }
        Ok((data, Some(bytes)))
    }

    // Deleting a single opaque record never needs to expose plaintext, rotate
    // the master key, or touch a different worktree's grants.
    pub fn removal(repo: &Repo, key: &str) -> Result<Option<Change>> {
        Self::removals(repo, [key.to_owned()])
    }

    pub fn removals(repo: &Repo, keys: impl IntoIterator<Item = String>) -> Result<Option<Change>> {
        let path = repo.vault.join("secrets.enc.json");
        let (mut data, before) = Self::read(&path)?;
        let mut removed = false;
        for key in keys {
            removed |= data.records.remove(&key).is_some();
        }
        if !removed {
            return Ok(None);
        }
        let after = if data.records.is_empty() {
            None
        } else {
            Some(serde_json::to_vec_pretty(&data)?)
        };
        Ok(Some(Change {
            path,
            before,
            after,
        }))
    }

    pub fn load(repo: &Repo, create: bool) -> Result<Self> {
        let path = repo.vault.join("secrets.enc.json");
        let (data, bytes) = Self::read(&path)?;
        let exists = bytes.is_some();
        let mut master = Zeroizing::new(Vec::new());
        if create || exists {
            let entry = keyring::Entry::new("hello-my-harness.uat", &repo.id)
                .map_err(crate::keyring_error)?;
            master = match entry.get_secret() {
                Ok(bytes) => Zeroizing::new(bytes),
                Err(keyring::Error::NoEntry) if !exists && create => {
                    let mut key = Zeroizing::new(vec![0; 32]);
                    OsRng.try_fill_bytes(&mut key).map_err(random_error)?;
                    entry.set_secret(&key).map_err(crate::keyring_error)?;
                    key
                }
                Err(keyring::Error::NoEntry) => {
                    return Err(
                        Code::SecretMissing.with(serde_json::json!({"reason":"KEYRING_MISSING"}))
                    );
                }
                Err(e) => return Err(crate::keyring_error(e)),
            };
            if master.len() != 32 {
                return Err(Code::ErrVaultIntegrity.into());
            }
        }
        Ok(Self {
            id: repo.id.clone(),
            path,
            master,
            data,
            before: bytes,
        })
    }
    pub fn store(
        &mut self,
        key: &str,
        kind: Kind,
        origin: Option<String>,
        value: &[u8],
    ) -> Result<()> {
        self.insert(key, kind, origin, value)?;
        self.persist()
    }

    pub fn insert(
        &mut self,
        key: &str,
        kind: Kind,
        origin: Option<String>,
        value: &[u8],
    ) -> Result<()> {
        if self.data.version == 1 {
            let mut upgraded = BTreeMap::new();
            for (name, record) in &self.data.records {
                let bytes = record.open(&self.master, &self.id, name)?;
                upgraded.insert(
                    name.clone(),
                    Sealed::seal(
                        &self.master,
                        &self.id,
                        name,
                        record.kind,
                        record.origin.clone(),
                        &bytes,
                    )?,
                );
            }
            self.data = Envelope {
                version: 2,
                records: upgraded,
            };
        }
        let record = Sealed::seal(&self.master, &self.id, key, kind, origin, value)?;
        self.data.records.insert(key.into(), record);
        Ok(())
    }

    pub fn change(&self) -> Result<Change> {
        Ok(Change {
            path: self.path.clone(),
            before: self.before.clone(),
            after: Some(serde_json::to_vec_pretty(&self.data)?),
        })
    }

    pub fn persist(&mut self) -> Result<()> {
        let change = self.change()?;
        transaction(std::slice::from_ref(&change), || Ok(()))?;
        self.before = change.after;
        Ok(())
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.data.records.keys().map(String::as_str)
    }

    pub fn import_target(repo: &Repo, master: Zeroizing<Vec<u8>>, reset: bool) -> Result<Self> {
        let path = repo.vault.join("secrets.enc.json");
        let (data, before) = Self::read(&path)?;
        Ok(Self {
            id: repo.id.clone(),
            path,
            master,
            data: if reset { Envelope::default() } else { data },
            before,
        })
    }

    pub fn stored_keys(repo: &Repo) -> Result<Vec<String>> {
        Ok(Self::read(&repo.vault.join("secrets.enc.json"))?
            .0
            .records
            .into_keys()
            .collect())
    }
    pub fn record(&self, key: &str) -> Result<&Sealed> {
        self.data.records.get(key).ok_or(Code::SecretMissing.into())
    }
    pub fn open(&self, key: &str) -> Result<Zeroizing<Vec<u8>>> {
        self.record(key)?.open(&self.master, &self.id, key)
    }
    pub fn secrets(&self) -> Result<Vec<(String, Zeroizing<Vec<u8>>)>> {
        let mut result = Vec::new();
        for (key, record) in &self.data.records {
            if key.starts_with('@') {
                continue;
            }
            let bytes = self.open(key)?;
            if bytes.is_empty() {
                return Err(Code::ErrVaultIntegrity.into());
            }
            if record.kind == Kind::Totp {
                let now = chrono::Utc::now().timestamp().max(0) as u64;
                for t in [now.saturating_sub(30), now, now.saturating_add(30)] {
                    result.push((
                        key.clone(),
                        Zeroizing::new(totp(&bytes, t)?.as_bytes().to_vec()),
                    ));
                }
            }
            result.push((key.clone(), bytes));
        }
        result.sort_by_key(|r| std::cmp::Reverse(r.1.len()));
        Ok(result)
    }
}

pub(super) fn totp(seed: &[u8], seconds: u64) -> Result<Zeroizing<String>> {
    let mut base32 = Zeroizing::new(seed.to_vec());
    base32.retain(|&x| x != b' ' && x != b'-');
    base32.make_ascii_uppercase();
    while base32.last() == Some(&b'=') {
        base32.pop();
    }
    let bytes = Zeroizing::new(
        BASE32_NOPAD
            .decode(&base32)
            .map_err(|_| Code::ErrSecretFormat)?,
    );
    if bytes.is_empty() {
        return Err(Code::ErrSecretFormat.into());
    }
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(&bytes).map_err(|_| Code::ErrSecretFormat)?;
    mac.update(&(seconds / 30).to_be_bytes());
    let mut digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[19] & 0x0f);
    let mut n = u32::from_be_bytes(
        digest[offset..offset + 4]
            .try_into()
            .map_err(|_| Code::ErrSecretFormat)?,
    ) & 0x7fff_ffff;
    digest.as_mut_slice().zeroize();
    let code = Zeroizing::new(format!("{:06}", n % 1_000_000));
    n.zeroize();
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn test_vault(dir: &std::path::Path) -> Vault {
        Vault {
            id: "fixture".into(),
            path: dir.join("secrets.enc.json"),
            master: Zeroizing::new(vec![7; 32]),
            data: Envelope::default(),
            before: None,
        }
    }

    #[test]
    fn legacy_ciphertext_migrates_on_a_successful_write_and_retains_all_bindings() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vault = test_vault(&crate::registry::canonical(tmp.path()).unwrap());
        let nonce = [3; 12];
        let origin = Some("https://uat.example.invalid".to_owned());
        let mut bytes = b"synthetic-legacy".to_vec();
        Aes256Gcm::new_from_slice(&vault.master)
            .unwrap()
            .encrypt_in_place(
                Nonce::from_slice(&nonce),
                &aad(1, &vault.id, "OLD", Kind::Text, origin.as_deref()).unwrap(),
                &mut bytes,
            )
            .unwrap();
        vault.data.version = 1;
        vault.data.records.insert(
            "OLD".into(),
            Sealed {
                version: 1,
                nonce: BASE64.encode(&nonce),
                ciphertext: BASE64.encode(&bytes),
                kind: Kind::Text,
                origin,
            },
        );
        vault.persist().unwrap();
        let before = fs::read(&vault.path).unwrap();
        assert_eq!(&**vault.open("OLD").unwrap(), b"synthetic-legacy");
        assert_eq!(fs::read(&vault.path).unwrap(), before);
        vault
            .store("NEW", Kind::Password, None, b"synthetic-new")
            .unwrap();
        assert_eq!(vault.data.version, 2);
        assert!(
            vault
                .data
                .records
                .values()
                .all(|record| record.version == 2)
        );
        assert_eq!(&**vault.open("OLD").unwrap(), b"synthetic-legacy");
        assert_ne!(
            encryption_key(&vault.master, &vault.id, "OLD", 2).unwrap(),
            encryption_key(&vault.master, &vault.id, "@storage/OLD", 2).unwrap()
        );
        let record = vault.data.records.get_mut("OLD").unwrap();
        record.version = 1;
        assert!(vault.open("OLD").is_err());
    }

    #[test]
    fn failed_migration_preserves_the_original_and_random_nonces_do_not_repeat() {
        let tmp = tempfile::tempdir().unwrap();
        let mut vault = test_vault(&crate::registry::canonical(tmp.path()).unwrap());
        vault.data.version = 1;
        vault.data.records.insert(
            "OLD".into(),
            Sealed {
                version: 1,
                nonce: BASE64.encode(&[0; 12]),
                ciphertext: String::new(),
                kind: Kind::Text,
                origin: None,
            },
        );
        vault.persist().unwrap();
        let before = fs::read(&vault.path).unwrap();
        assert_eq!(
            vault
                .store("NEW", Kind::Text, None, b"synthetic")
                .unwrap_err()
                .code,
            Code::ErrVaultIntegrity
        );
        assert_eq!(fs::read(&vault.path).unwrap(), before);
        let mut nonces = std::collections::BTreeSet::new();
        for _ in 0..128 {
            assert!(
                nonces.insert(
                    Sealed::seal(&[7; 32], "repo", "key", Kind::Text, None, b"synthetic")
                        .unwrap()
                        .nonce
                )
            );
        }
    }

    #[test]
    fn corrupt_item_does_not_hide_other_statuses() {
        use super::super::{Readiness, Request, readiness};
        let tmp = tempfile::tempdir().unwrap();
        let mut vault = test_vault(&crate::registry::canonical(tmp.path()).unwrap());
        for key in ["A", "B"] {
            vault
                .store(key, Kind::Text, None, b"synthetic-probe")
                .unwrap();
        }
        vault.data.records.get_mut("A").unwrap().ciphertext.clear();
        let schema = ["A", "B", "C"]
            .into_iter()
            .map(|k| {
                (
                    k.to_owned(),
                    Request {
                        kind: Kind::Text,
                        desc: "fixture".to_owned(),
                        origin: None,
                    },
                )
            })
            .collect();
        let report = readiness(schema, &vault);
        assert!(report[0].status == Readiness::Corrupt);
        assert!(report[1].status == Readiness::Ready);
        assert!(report[2].status == Readiness::Missing);
        assert!(
            !serde_json::to_string(&report)
                .unwrap()
                .contains("synthetic-probe")
        );
    }

    #[test]
    fn vault_redaction_is_durable_even_when_a_path_blocks_review() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = crate::registry::canonical(tmp.path()).unwrap();
        let mut vault = test_vault(&dir);
        vault
            .store("PASS", Kind::Password, None, b"synthetic-probe")
            .unwrap();
        let file = dir.join("report.md");
        std::fs::write(&file, "synthetic-probe /home/example/file").unwrap();
        let secrets = vault.secrets().unwrap();
        let error = super::super::redact_file(&file, &secrets).unwrap_err();
        assert_eq!(error.code, Code::ErrRedaction);
        assert_eq!(
            std::fs::read_to_string(file).unwrap(),
            "[REDACTED:PASS] /home/example/file"
        );
    }

    #[test]
    fn aead_nonce_tamper_and_binding() {
        let key = [7; 32];
        let seal =
            || Sealed::seal(&key, "repo", "USER", Kind::Text, None, b"synthetic-uat").unwrap();
        let mut a = seal();
        assert_ne!(a.nonce, seal().nonce);
        assert_eq!(&**a.open(&key, "repo", "USER").unwrap(), b"synthetic-uat");
        assert!(a.open(&key, "other", "USER").is_err());
        assert!(a.open(&key, "repo", "OTHER").is_err());
        a.origin = Some("https://example.invalid".into());
        assert!(a.open(&key, "repo", "USER").is_err());
        a.nonce.clear();
        assert!(a.open(&key, "repo", "USER").is_err());
    }
    #[test]
    fn rfc6238_six_digits() {
        let seed = BASE32_NOPAD.encode(b"12345678901234567890");
        for (time, expected) in [
            (59, "287082"),
            (1111111109, "081804"),
            (1111111111, "050471"),
            (1234567890, "005924"),
            (2000000000, "279037"),
            (20000000000, "353130"),
        ] {
            assert_eq!(totp(seed.as_bytes(), time).unwrap().as_str(), expected);
        }
        assert!(totp(b"!", 59).is_err());
    }
}
