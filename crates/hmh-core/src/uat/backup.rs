//! Password-encrypted portability boundary. Browser grants and storage never leave the vault.
use super::{
    Engine, Kind, Request, Vault, check_key, validate_request, value_in_metadata,
    vault::random_error,
};
use crate::{
    Code, Result,
    registry::{Change, atomic, guard, transaction},
};
use aes_gcm::{
    AeadInPlace, Aes256Gcm, KeyInit, Nonce,
    aead::{OsRng, rand_core::RngCore},
};
use argon2::{Algorithm, Argon2, Params, Version};
use data_encoding::BASE64;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, io::Read, path::Path};
use zeroize::{Zeroize, Zeroizing};

const LIMIT: u64 = 16 << 20;

#[derive(Serialize, Deserialize)]
struct Header {
    version: u8,
    kdf: String,
    memory_kib: u32,
    iterations: u32,
    parallelism: u32,
    source_repo: String,
    salt: String,
    nonce: String,
}

#[derive(Serialize, Deserialize)]
struct Backup {
    header: Header,
    ciphertext: String,
}

#[derive(Serialize, Deserialize)]
struct Record {
    request: Request,
    value: String,
}

impl Drop for Record {
    fn drop(&mut self) {
        self.value.zeroize();
    }
}

fn password_key(header: &Header, passphrase: &str) -> Result<Zeroizing<Vec<u8>>> {
    if !(12..=1024).contains(&passphrase.len()) {
        return Err(Code::ErrSecretFormat.into());
    }
    // Only the supported bounded profile is accepted before allocating KDF memory.
    if header.version != 1
        || header.kdf != "argon2id-v19"
        || header.memory_kib != 65536
        || header.iterations != 3
        || header.parallelism != 1
        || header.source_repo.len() != 64
    {
        return Err(Code::ErrVaultIntegrity.into());
    }
    let salt = BASE64
        .decode(header.salt.as_bytes())
        .map_err(|_| Code::ErrVaultIntegrity)?;
    if salt.len() != 16 {
        return Err(Code::ErrVaultIntegrity.into());
    }
    let params = Params::new(65536, 3, 1, Some(32)).map_err(|_| Code::ErrVaultIntegrity)?;
    let mut key = Zeroizing::new(vec![0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
        .map_err(|_| Code::ErrVaultIntegrity)?;
    Ok(key)
}

fn encrypt(
    source_repo: &str,
    records: &BTreeMap<String, Record>,
    passphrase: &str,
) -> Result<Vec<u8>> {
    let mut salt = [0; 16];
    let mut nonce = [0; 12];
    OsRng.try_fill_bytes(&mut salt).map_err(random_error)?;
    OsRng.try_fill_bytes(&mut nonce).map_err(random_error)?;
    let header = Header {
        version: 1,
        kdf: "argon2id-v19".into(),
        memory_kib: 65536,
        iterations: 3,
        parallelism: 1,
        source_repo: source_repo.into(),
        salt: BASE64.encode(&salt),
        nonce: BASE64.encode(&nonce),
    };
    let key = password_key(&header, passphrase)?;
    let mut plaintext = Zeroizing::new(serde_json::to_vec(records)?);
    Aes256Gcm::new_from_slice(&key)
        .map_err(|_| Code::ErrVaultIntegrity)?
        .encrypt_in_place(
            Nonce::from_slice(&nonce),
            &serde_json::to_vec(&header)?,
            &mut *plaintext,
        )
        .map_err(|_| Code::ErrVaultIntegrity)?;
    let bytes = serde_json::to_vec_pretty(&Backup {
        header,
        ciphertext: BASE64.encode(&plaintext),
    })?;
    if bytes.len() as u64 > LIMIT {
        return Err(Code::ErrBudget.into());
    }
    Ok(bytes)
}

fn decrypt(bytes: &[u8], passphrase: &str) -> Result<BTreeMap<String, Record>> {
    let backup: Backup = serde_json::from_slice(bytes).map_err(|_| Code::ErrVaultIntegrity)?;
    let key = password_key(&backup.header, passphrase)?;
    let nonce = BASE64
        .decode(backup.header.nonce.as_bytes())
        .map_err(|_| Code::ErrVaultIntegrity)?;
    if nonce.len() != 12 {
        return Err(Code::ErrVaultIntegrity.into());
    }
    let mut plaintext = Zeroizing::new(
        BASE64
            .decode(backup.ciphertext.as_bytes())
            .map_err(|_| Code::ErrVaultIntegrity)?,
    );
    Aes256Gcm::new_from_slice(&key)
        .map_err(|_| Code::ErrVaultIntegrity)?
        .decrypt_in_place(
            Nonce::from_slice(&nonce),
            &serde_json::to_vec(&backup.header)?,
            &mut *plaintext,
        )
        .map_err(|_| Code::ErrVaultIntegrity)?;
    serde_json::from_slice(&plaintext).map_err(|_| Code::ErrVaultIntegrity.into())
}

impl Engine {
    /// Write only a password-encrypted backup. Callers supply a hidden-input password.
    pub fn uat_export(
        &self,
        cwd: &Path,
        output: &Path,
        passphrase: Zeroizing<String>,
    ) -> Result<Value> {
        let repo = self.uat_repo(cwd)?;
        let _lock = self.lock()?;
        let vault = Vault::load(&repo, false)?;
        let schema = repo.schema()?;
        let mut records = BTreeMap::new();
        for key in vault.keys().filter(|key| !key.starts_with('@')) {
            let record = vault.record(key)?;
            let mut request = schema.get(key).cloned().unwrap_or_else(|| Request {
                desc: key.into(),
                kind: record.kind,
                origin: record.origin.clone(),
            });
            request.kind = record.kind;
            request.origin = record.origin.clone();
            records.insert(
                key.to_owned(),
                Record {
                    request,
                    value: BASE64.encode(&vault.open(key)?),
                },
            );
        }
        let bytes = encrypt(&repo.id, &records, &passphrase)?;
        atomic(&std::path::absolute(output)?, &bytes, false)?;
        Ok(json!({"exported":records.len(),"encrypted":true}))
    }

    /// Restore credentials into this repository. `replace` requires the caller's human approval.
    /// A missing keyring can be recovered only with a backup covering every existing credential.
    pub fn uat_import(
        &self,
        cwd: &Path,
        input: &Path,
        passphrase: Zeroizing<String>,
        replace: bool,
    ) -> Result<Value> {
        let repo = self.uat_repo(cwd)?;
        guard(input)?;
        let mut bytes = Vec::new();
        fs::File::open(input)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err(Code::ErrBudget.into());
        }
        let records = decrypt(&bytes, &passphrase)?;
        for (key, record) in &records {
            check_key(key)?;
            validate_request(key, &record.request)?;
            let value = Zeroizing::new(
                BASE64
                    .decode(record.value.as_bytes())
                    .map_err(|_| Code::ErrVaultIntegrity)?,
            );
            let text = std::str::from_utf8(&value).map_err(|_| Code::ErrSecretFormat)?;
            if value.is_empty()
                || value.len() > 65536
                || value_in_metadata(key, &record.request.desc, text)
            {
                return Err(Code::ErrSecretFormat.into());
            }
            if record.request.kind == Kind::Totp {
                super::vault::totp(&value, 0)?;
            }
        }
        let _lock = self.lock()?;
        let existing = Vault::stored_keys(&repo)?;
        let (mut schema, before) = repo.read_schema()?;
        if !replace
            && records
                .keys()
                .any(|key| existing.contains(key) || schema.contains_key(key))
        {
            return Err(Code::ErrConflict.with(json!({"reason":"IMPORT_KEY_EXISTS"})));
        }
        let entry =
            keyring::Entry::new("hello-my-harness.uat", &repo.id).map_err(crate::keyring_error)?;
        let (master, created) = match entry.get_secret() {
            Ok(key) => (Zeroizing::new(key), false),
            Err(keyring::Error::NoEntry) => {
                let mut key = Zeroizing::new(vec![0; 32]);
                OsRng.try_fill_bytes(&mut key).map_err(random_error)?;
                (key, true)
            }
            Err(e) => return Err(crate::keyring_error(e)),
        };
        if master.len() != 32 {
            return Err(Code::ErrVaultIntegrity.into());
        }
        let recovery = created && !existing.is_empty();
        if recovery
            && existing
                .iter()
                .filter(|key| !key.starts_with('@'))
                .any(|key| !records.contains_key(key))
        {
            return Err(Code::ErrConflict.with(json!({"reason":"INCOMPLETE_RECOVERY"})));
        }
        let mut vault = Vault::import_target(&repo, master.clone(), recovery)?;
        // Do not merge fresh records into a vault whose current master or ciphertext is invalid.
        if !recovery {
            for key in vault.keys() {
                vault.open(key)?;
            }
        }
        for (key, record) in &records {
            let value = Zeroizing::new(
                BASE64
                    .decode(record.value.as_bytes())
                    .map_err(|_| Code::ErrVaultIntegrity)?,
            );
            let mut request = record.request.clone();
            request.origin = request
                .origin
                .as_deref()
                .map(super::cdp::origin)
                .transpose()?;
            vault.insert(key, request.kind, request.origin.clone(), &value)?;
            schema.insert(key.clone(), request);
        }
        let mut changes = vec![
            vault.change()?,
            Change {
                path: repo.schema_path(),
                before,
                after: Some(serde_json::to_vec_pretty(&schema)?),
            },
        ];
        if recovery {
            changes.push(super::authorization::recovery_change(&repo)?);
        }
        transaction(&changes, || {
            if created {
                entry.set_secret(&master).map_err(crate::keyring_error)?;
            }
            Ok(())
        })?;
        Ok(json!({"imported":records.len(),"recovered_keyring":recovery}))
    }
}
