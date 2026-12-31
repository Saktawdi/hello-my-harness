//! Explicit CLI updates. Only a checked release can be passed to the installer.
use crate::{Code, Result, registry};
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::Path,
    time::Duration,
};
use tempfile::NamedTempFile;
use url::{Host, Url};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::cleanup_old_binary;
#[cfg(not(windows))]
pub fn cleanup_old_binary(_: &Path) {}

const API: &str = "https://api.github.com/repos/Saktawdi/hello-my-harness/releases";
const DOWNLOADS: &str = "https://github.com/Saktawdi/hello-my-harness/releases/download";
const SUMS: &str = "SHA256SUMS";
const SIGNATURE: &str = "SHA256SUMS.minisig";
// Trust is established by the builder, never by release metadata or runtime input.
const PUBLIC_KEY: Option<&str> = option_env!("HMH_RELEASE_PUBLIC_KEY");

fn signature_error(reason: &str) -> crate::Error {
    Code::ErrSignature.with(serde_json::json!({"reason":reason}))
}

fn public_key(value: Option<&str>) -> Result<PublicKey> {
    let value = value
        .filter(|v| !v.is_empty())
        .ok_or_else(|| signature_error("PUBLIC_KEY_MISSING"))?;
    let raw = data_encoding::BASE64
        .decode(value.as_bytes())
        .map_err(|_| signature_error("PUBLIC_KEY_INVALID"))?;
    if raw.len() != 42 || &raw[..2] != b"Ed" {
        return Err(signature_error("PUBLIC_KEY_INVALID"));
    }
    PublicKey::from_base64(value).map_err(|_| signature_error("PUBLIC_KEY_INVALID"))
}

fn verify_manifest(key: &PublicKey, bytes: &[u8], signature: &str, release: &str) -> Result<()> {
    let signature =
        Signature::decode(signature).map_err(|_| signature_error("SIGNATURE_INVALID"))?;
    key.verify(bytes, &signature, false)
        .map_err(|_| signature_error("SIGNATURE_INVALID"))?;
    if signature.trusted_comment() != format!("hmh-release:{release}") {
        return Err(signature_error("RELEASE_MISMATCH"));
    }
    Ok(())
}

pub fn platform_asset() -> Result<&'static str> {
    asset_for(std::env::consts::OS, std::env::consts::ARCH)
}

fn asset_for(os: &str, arch: &str) -> Result<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Ok("hmh-x86_64-pc-windows-msvc.exe"),
        ("macos", "aarch64") => Ok("hmh-aarch64-apple-darwin"),
        ("linux", "x86_64") => Ok("hmh-x86_64-unknown-linux-gnu"),
        _ => Err(Code::ErrUnsupported.into()),
    }
}

fn version(value: &str) -> Result<[u64; 3]> {
    let mut parts = value.strip_prefix('v').unwrap_or(value).split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let s = parts.next().ok_or(Code::ErrArguments)?;
        if (s.len() > 1 && s.starts_with('0')) || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Code::ErrArguments.into());
        }
        *number = s.parse().map_err(|_| Code::ErrArguments)?;
    }
    if parts.next().is_some() {
        return Err(Code::ErrArguments.into());
    }
    Ok(numbers)
}

fn tag([major, minor, patch]: [u64; 3]) -> String {
    format!("v{major}.{minor}.{patch}")
}

/// The URLs come only from one release. Do not deserialize an install plan from a UI.
#[derive(Debug, Serialize)]
pub struct UpdateCheck {
    pub current: String,
    pub latest: String,
    pub update_available: bool,
    asset: &'static str,
    download_url: String,
    checksum_url: String,
    signature_url: Option<String>,
    pub trusted_key_configured: bool,
    #[serde(skip)]
    local: bool,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

impl Release {
    fn asset_url(&self, base: &str, name: &str) -> Result<String> {
        let mut matches = self.assets.iter().filter(|a| a.name == name);
        let missing = if name == SUMS {
            Code::ErrChecksum
        } else {
            Code::ErrConfig
        };
        let asset = matches.next().ok_or(missing)?;
        if matches.next().is_some() {
            return Err(missing.into());
        }
        // Exact origin, repository, tag and filename. Never echo redirected signed URLs.
        let expected = format!("{base}/{}/{name}", self.tag_name);
        if asset.browser_download_url != expected {
            return Err(Code::ErrOrigin.into());
        }
        Ok(expected)
    }
}

fn agent(local: bool) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .user_agent(concat!("hmh/", env!("CARGO_PKG_VERSION")));
    if local {
        config.proxy(None).max_redirects(0).build().into()
    } else {
        // GitHub redirects release downloads to its CDN. Enforce TLS on every hop.
        config.https_only(true).max_redirects(5).build().into()
    }
}

fn get(client: &ureq::Agent, url: &str) -> Result<ureq::Body> {
    let response = client.get(url).call().map_err(|e| match e {
        ureq::Error::Timeout(_) => Code::ErrTimeout,
        ureq::Error::RequireHttpsOnly(_) => Code::ErrOrigin,
        _ => Code::ErrNetwork,
    })?;
    if response.status() != 200 {
        return Err(Code::ErrNetwork.into());
    }
    Ok(response.into_body())
}

/// Read release metadata only. A test server must be a literal loopback HTTP origin.
/// The CLI always uses `None` for `test_origin` in normal builds.
pub fn check_self_update(
    current: &str,
    requested: Option<&str>,
    test_origin: Option<&str>,
) -> Result<UpdateCheck> {
    let asset = platform_asset()?;
    let current = version(current)?;
    let target = requested.map(version).transpose()?.map(tag);
    let (api, downloads) = match test_origin {
        None => (API.to_owned(), DOWNLOADS.to_owned()),
        Some(origin) => {
            let url = Url::parse(origin).map_err(|_| Code::ErrOrigin)?;
            if url.scheme() != "http"
                || url.origin().ascii_serialization() != origin
                || !matches!(url.host(), Some(Host::Ipv4(ip)) if ip.is_loopback())
            {
                return Err(Code::ErrOrigin.into());
            }
            (
                format!("{origin}/releases"),
                format!("{origin}/releases/download"),
            )
        }
    };
    let endpoint = match &target {
        Some(tag) => format!("{api}/tags/{tag}"),
        None => format!("{api}/latest"),
    };
    let data = get(&agent(test_origin.is_some()), &endpoint)?
        .with_config()
        .limit(1 << 20)
        .read_to_vec()
        .map_err(|_| Code::ErrNetwork)?;
    let release: Release = serde_json::from_slice(&data)?;
    let latest = version(&release.tag_name).map_err(|_| Code::ErrConfig)?;
    if target.is_some_and(|t| t != release.tag_name) {
        return Err(Code::ErrOrigin.into());
    }
    Ok(UpdateCheck {
        current: tag(current),
        latest: tag(latest),
        update_available: latest > current,
        asset,
        download_url: release.asset_url(&downloads, asset)?,
        checksum_url: release.asset_url(&downloads, SUMS)?,
        signature_url: if release.assets.iter().any(|a| a.name == SIGNATURE) {
            Some(release.asset_url(&downloads, SIGNATURE)?)
        } else {
            None
        },
        trusted_key_configured: PUBLIC_KEY.is_some_and(|key| !key.is_empty()),
        local: test_origin.is_some(),
    })
}

fn checksum<'a>(sums: &'a str, asset: &str) -> Result<&'a str> {
    let mut found = None;
    for line in sums.lines() {
        let (hash, rest) = line.split_once(' ').ok_or(Code::ErrChecksum)?;
        let name = rest.strip_prefix([' ', '*']).ok_or(Code::ErrChecksum)?;
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err(Code::ErrChecksum.into());
        }
        if name == asset && found.replace(hash).is_some() {
            return Err(Code::ErrChecksum.into());
        }
    }
    found.ok_or(Code::ErrChecksum.into())
}

fn download(client: &ureq::Agent, url: &str, dir: &Path, limit: usize) -> Result<NamedTempFile> {
    let mut reader = get(client, url)?.into_reader();
    registry::guard(dir)?;
    let mut file = NamedTempFile::new_in(dir)?;
    let mut buf = [0; 32 * 1024];
    let mut remaining = limit;
    loop {
        let n = reader.read(&mut buf).map_err(|_| Code::ErrNetwork)?;
        if n == 0 {
            break;
        }
        remaining = remaining.checked_sub(n).ok_or(Code::ErrBudget)?;
        file.write_all(&buf[..n])?;
    }
    file.rewind()?;
    Ok(file)
}

fn guard_target(exe: &Path) -> Result<()> {
    registry::guard(exe)?;
    if !fs::symlink_metadata(exe)?.is_file() {
        return Err(Code::ErrUnsafePath.into());
    }
    Ok(())
}

/// Install exactly the release that the caller presented for confirmation.
/// Both temporary files live beside the executable and are dropped on any failure.
pub fn apply_self_update(check: &UpdateCheck, exe: &Path) -> Result<()> {
    apply_with_key(check, exe, &public_key(PUBLIC_KEY)?)
}

fn apply_with_key(check: &UpdateCheck, exe: &Path, key: &PublicKey) -> Result<()> {
    guard_target(exe)?;
    let signature_url = check
        .signature_url
        .as_deref()
        .ok_or_else(|| signature_error("SIGNATURE_MISSING"))?;
    let dir = exe.parent().ok_or(Code::ErrUnsafePath)?;
    let client = agent(check.local);
    let mut sums = download(&client, &check.checksum_url, dir, 64 << 10)?;
    let mut bytes = Vec::new();
    sums.read_to_end(&mut bytes)?;
    let mut signature = String::new();
    download(&client, signature_url, dir, 16 << 10)?
        .read_to_string(&mut signature)
        .map_err(|_| signature_error("SIGNATURE_INVALID"))?;
    verify_manifest(key, &bytes, &signature, &check.latest)?;
    let expected = checksum(
        std::str::from_utf8(&bytes).map_err(|_| Code::ErrChecksum)?,
        check.asset,
    )?;
    let mut file = download(&client, &check.download_url, dir, 128 << 20)?;
    file.as_file().sync_all()?;
    let mut hash = Sha256::new();
    let size = io::copy(&mut file, &mut hash)?;
    if size == 0 || !expected.eq_ignore_ascii_case(&format!("{:x}", hash.finalize())) {
        return Err(Code::ErrChecksum.into());
    }
    guard_target(exe)?;
    registry::guard(file.path())?;
    replace(file, exe)
}

#[cfg(unix)]
fn replace(file: NamedTempFile, exe: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    file.persist(exe).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(windows)]
use windows::replace;

#[cfg(not(any(windows, unix)))]
fn replace(_: NamedTempFile, _: &Path) -> Result<()> {
    Err(Code::ErrUnsupported.into())
}

#[cfg(test)]
mod tests;
