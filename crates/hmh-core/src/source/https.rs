//! Smart HTTP for the explicit PAT path. Only Git objects reach native Git.
//! No token in a URL, helper command, environment, file or child process.
use super::git;
use crate::{Code, Result};
use data_encoding::BASE64;
use std::{
    collections::BTreeMap,
    io::{Read, Seek, Write},
    path::Path,
    time::Duration,
};
use zeroize::Zeroizing;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(60)))
        .build()
        .into()
}

fn endpoint(url: &str) -> String {
    format!(
        "{}/info/refs?service=git-upload-pack",
        url.trim_end_matches('/')
    )
}

fn http_error(error: ureq::Error) -> Code {
    match error {
        ureq::Error::StatusCode(401 | 403) => Code::ErrManualRequired,
        ureq::Error::Timeout(_) => Code::ErrTimeout,
        _ => Code::ErrNetwork,
    }
}

fn probe(
    response: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<bool> {
    let mut response = match response {
        Err(ureq::Error::StatusCode(401 | 403)) => return Ok(false),
        other => other.map_err(http_error)?,
    };
    if response.status() != 200 {
        return Err(Code::ErrNetwork.into());
    }
    let mut reader = response.body_mut().as_reader();
    let mut header = [0; 4];
    reader
        .read_exact(&mut header)
        .map_err(|_| Code::ErrNetwork)?;
    let n = packet_len(&header)?;
    if !matches!(n, 29 | 30) {
        return Err(Code::ErrGit.into());
    }
    let mut service = vec![0; n - 4];
    reader
        .read_exact(&mut service)
        .map_err(|_| Code::ErrNetwork)?;
    if service.strip_suffix(b"\n").unwrap_or(&service) != b"# service=git-upload-pack" {
        return Err(Code::ErrGit.into());
    }
    Ok(true)
}

pub(super) fn anonymous(url: &str) -> Result<bool> {
    probe(agent().get(endpoint(url)).call())
}

fn packet_len(header: &[u8]) -> Result<usize> {
    if header.len() != 4 || !header.iter().all(u8::is_ascii_hexdigit) {
        return Err(Code::ErrGit.into());
    }
    let hex = std::str::from_utf8(header).map_err(|_| Code::ErrGit)?;
    match usize::from_str_radix(hex, 16) {
        Ok(n @ (0 | 4..=65520)) => Ok(n),
        _ => Err(Code::ErrGit.into()),
    }
}

fn is_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug)]
struct Want {
    oid: String,
    sideband: bool,
    object_format: bool,
}

impl Want {
    fn init(&self, dir: &Path) -> Result<()> {
        let format = if self.oid.len() == 64 {
            "sha256"
        } else {
            "sha1"
        };
        git::run(
            dir,
            &[
                "init",
                "-q",
                "--template=",
                &format!("--object-format={format}"),
            ],
        )?;
        Ok(())
    }

    fn request(&self) -> String {
        let mut line = format!("want {}", self.oid);
        if self.sideband {
            line.push_str(" side-band-64k");
        }
        if self.object_format {
            line.push_str(if self.oid.len() == 64 {
                " object-format=sha256"
            } else {
                " object-format=sha1"
            });
        }
        line.push('\n');
        format!("{:04x}{line}00000009done\n", line.len() + 4)
    }
}

fn select(mut bytes: &[u8], pin: Option<&str>) -> Result<Want> {
    let mut refs = BTreeMap::new();
    let mut capabilities = "";
    let mut width = None;
    while !bytes.is_empty() {
        let n = packet_len(bytes.get(..4).ok_or(Code::ErrGit)?)?;
        if n == 0 {
            bytes = &bytes[4..];
            continue;
        }
        let record = bytes.get(4..n).ok_or(Code::ErrGit)?;
        bytes = &bytes[n..];
        if record.starts_with(b"ERR ") {
            return Err(Code::ErrGit.into());
        }
        let Ok(line) = std::str::from_utf8(record) else {
            continue;
        };
        let mut parts = line.trim_end().splitn(2, '\0');
        if let Some((oid, name)) = parts.next().and_then(|s| s.split_once(' '))
            && is_oid(oid)
            && !oid.bytes().all(|b| b == b'0')
        {
            if *width.get_or_insert(oid.len()) != oid.len() {
                return Err(Code::ErrGit.into());
            }
            if let Some(caps) = parts.next() {
                capabilities = caps;
            }
            refs.insert(name, oid);
        }
    }
    let has = |cap| capabilities.split_ascii_whitespace().any(|s| s == cap);
    let r = pin.unwrap_or("HEAD");
    let oid = if is_oid(r) {
        if width != Some(r.len())
            || r.bytes().all(|b| b == b'0')
            || !(refs.values().any(|oid| oid.eq_ignore_ascii_case(r))
                || has("allow-reachable-sha1-in-want")
                || has("allow-tip-sha1-in-want"))
        {
            return Err(Code::ErrSourceRef.into());
        }
        r
    } else {
        [
            r.to_owned(),
            format!("refs/heads/{r}"),
            format!("refs/tags/{r}^{{}}"),
            format!("refs/tags/{r}"),
        ]
        .iter()
        .find_map(|key| refs.get(key.as_str()).copied())
        .ok_or(Code::ErrSourceRef)?
    };
    if has(if oid.len() == 64 {
        "object-format=sha1"
    } else {
        "object-format=sha256"
    }) {
        return Err(Code::ErrGit.into());
    }
    Ok(Want {
        oid: oid.to_ascii_lowercase(),
        sideband: has("side-band-64k"),
        object_format: has("object-format=sha256") || has("object-format=sha1"),
    })
}

// v0/v1, a single want and no haves. Never forward server text or progress.
fn receive_pack(mut stream: impl Read, mut out: impl Write, pinned: bool) -> Result<()> {
    const LIMIT: u64 = 256 << 20;
    let mut acknowledged = false;
    let mut received = 0u64;
    let mut packet = Vec::new();
    let mut stream = (&mut stream).take(LIMIT + (16 << 20));
    loop {
        let mut header = [0; 4];
        stream.read_exact(&mut header).map_err(|_| Code::ErrGit)?;
        if &header == b"PACK" && acknowledged && received == 0 {
            out.write_all(&header)?;
            if std::io::copy(&mut stream.take(LIMIT - 4 + 1), &mut out)? > LIMIT - 4 {
                return Err(Code::ErrBudget.into());
            }
            return Ok(());
        }
        let n = packet_len(&header)?;
        if n == 0 {
            if received > 0 {
                return Ok(());
            }
            continue;
        }
        packet.resize(n - 4, 0);
        stream.read_exact(&mut packet).map_err(|_| Code::ErrGit)?;
        let line = packet.strip_suffix(b"\n").unwrap_or(&packet);
        if let Some(err) = line
            .strip_prefix(b"ERR ")
            .or_else(|| line.strip_prefix(&[3]))
        {
            if pinned
                && [
                    b"not our ref".as_slice(),
                    b"unadvertised object",
                    b"not a valid object",
                ]
                .iter()
                .any(|msg| err.windows(msg.len()).any(|part| part == *msg))
            {
                return Err(Code::ErrSourceRef.into());
            }
            return Err(Code::ErrGit.into());
        }
        if !acknowledged {
            if line != b"NAK" {
                return Err(Code::ErrGit.into());
            }
            acknowledged = true;
            continue;
        }
        match packet.split_first() {
            Some((1, bytes)) => {
                received += bytes.len() as u64;
                if received > LIMIT {
                    return Err(Code::ErrBudget.into());
                }
                out.write_all(bytes)?;
            }
            Some((2, _)) => (),
            _ => return Err(Code::ErrGit.into()),
        }
    }
}

pub(super) fn fetch(dir: &Path, url: &str, pin: Option<&str>, pat: &str) -> Result<()> {
    let raw = Zeroizing::new(format!("x-access-token:{pat}"));
    let mut auth = Zeroizing::new(String::with_capacity(6 + BASE64.encode_len(raw.len())));
    auth.push_str("Basic ");
    BASE64.encode_append(raw.as_bytes(), &mut auth);
    drop(raw);
    let client = agent();
    let mut response = client
        .get(endpoint(url))
        .header("Authorization", auth.as_str())
        .call()
        .map_err(http_error)?;
    if response.status() != 200 {
        return Err(Code::ErrNetwork.into());
    }
    let mut refs = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take((8 << 20) + 1)
        .read_to_end(&mut refs)
        .map_err(|_| Code::ErrNetwork)?;
    if refs.len() > 8 << 20 {
        return Err(Code::ErrBudget.into());
    }
    let want = select(&refs, pin)?;
    want.init(dir)?;
    let request = want.request();
    let mut pack = client
        .post(format!("{}/git-upload-pack", url.trim_end_matches('/')))
        .header("Authorization", auth.as_str())
        .header("Content-Type", "application/x-git-upload-pack-request")
        .header("Accept", "application/x-git-upload-pack-result")
        .send(request.as_bytes())
        .map_err(http_error)?;
    drop(auth);
    if pack.status() != 200 {
        return Err(Code::ErrNetwork.into());
    }
    let mut objects = tempfile::tempfile_in(dir)?;
    receive_pack(pack.body_mut().as_reader(), &mut objects, pin.is_some())?;
    objects.flush()?;
    objects.rewind()?;
    git::invoke(dir, &["index-pack", "--stdin", "--strict"], Some(objects))?;
    git::run(dir, &["checkout", "--quiet", "--detach", &want.oid])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_only_treats_auth_challenges_as_private() {
        for status in [401, 403] {
            assert!(!probe(Err(ureq::Error::StatusCode(status))).unwrap());
        }
        for err in [
            ureq::Error::HostNotFound,
            ureq::Error::StatusCode(404),
            ureq::Error::StatusCode(502),
            ureq::Error::Tls("fixture"),
        ] {
            assert_eq!(probe(Err(err)).unwrap_err().code, Code::ErrNetwork);
        }
        assert_eq!(
            probe(Err(ureq::Error::Timeout(ureq::Timeout::Global)))
                .unwrap_err()
                .code,
            Code::ErrTimeout
        );
        let public = ureq::http::Response::new(
            ureq::Body::builder().data("001e# service=git-upload-pack\n0000"),
        );
        assert!(probe(Ok(public)).unwrap());
        let invalid = ureq::http::Response::new(ureq::Body::builder().data("html"));
        assert_eq!(probe(Ok(invalid)).unwrap_err().code, Code::ErrGit);
        let mut source = super::super::Source::new(
            "fixture".into(),
            "https://example.invalid/sample.git".into(),
            Some(super::super::Auth::Pat),
            None,
        )
        .unwrap();
        assert_eq!(
            source.apply_visibility(true).unwrap_err().code,
            Code::ErrPublicPat
        );
        source.apply_visibility(false).unwrap();
    }

    #[test]
    fn advertised_head_branch_peeled_tag_and_commit() {
        let head = "1".repeat(40);
        let branch = "2".repeat(40);
        let tag = "3".repeat(40);
        let mut input = String::from("001e# service=git-upload-pack\n0000");
        for (oid, reference) in [
            (&head, "HEAD\0multi_ack"),
            (&branch, "refs/heads/dev"),
            (&tag, "refs/tags/v1"),
            (&branch, "refs/tags/v1^{}"),
        ] {
            let record = format!("{oid} {reference}\n");
            input.push_str(&format!("{:04x}{record}", record.len() + 4));
        }
        input.push_str("0000");
        let resolve = |pin| select(input.as_bytes(), pin).map(|want| want.oid);
        assert_eq!(resolve(None).unwrap(), head);
        assert_eq!(resolve(Some("dev")).unwrap(), branch);
        assert_eq!(resolve(Some("v1")).unwrap(), branch);
        assert_eq!(resolve(Some(&head)).unwrap(), head);
        assert_eq!(resolve(Some("other")).unwrap_err().code, Code::ErrSourceRef);
        assert_eq!(select(b"ff00bad", None).unwrap_err().code, Code::ErrGit);
    }

    #[test]
    fn sha256_negotiates_format_and_rejects_unadvertised_pins() {
        let oid = "a".repeat(64);
        let line = format!("{oid} HEAD\0side-band-64k object-format=sha256\n");
        let refs = format!("{:04x}{line}0000", line.len() + 4);
        let want = select(refs.as_bytes(), Some(&oid)).unwrap();
        assert_eq!(want.oid, oid);
        assert!(
            want.request()
                .contains(" side-band-64k object-format=sha256\n")
        );
        for missing in ["b".repeat(64), "a".repeat(40)] {
            assert_eq!(
                select(refs.as_bytes(), Some(&missing)).unwrap_err().code,
                Code::ErrSourceRef
            );
        }
    }

    #[test]
    fn native_upload_pack_round_trip_for_both_object_formats() {
        for format in ["sha1", "sha256"] {
            let source = tempfile::tempdir().unwrap();
            let dir = source.path();
            git::run(
                dir,
                &[
                    "init",
                    "-q",
                    "--template=",
                    &format!("--object-format={format}"),
                ],
            )
            .unwrap();
            std::fs::write(dir.join("fixture"), b"sample").unwrap();
            let oid = git::text(dir, &["hash-object", "-w", "fixture"]).unwrap();
            git::run(dir, &["update-ref", "refs/fixtures/example", &oid]).unwrap();
            let advertisement = git::run(
                dir,
                &["upload-pack", "--stateless-rpc", "--advertise-refs", "."],
            )
            .unwrap();
            let want = select(&advertisement, Some("refs/fixtures/example")).unwrap();
            assert!(want.sideband);
            let mut request = tempfile::tempfile().unwrap();
            request.write_all(want.request().as_bytes()).unwrap();
            request.rewind().unwrap();
            let stream =
                git::invoke(dir, &["upload-pack", "--stateless-rpc", "."], Some(request)).unwrap();
            let checkout = tempfile::tempdir().unwrap();
            want.init(checkout.path()).unwrap();
            let mut pack = tempfile::tempfile().unwrap();
            receive_pack(stream.as_slice(), &mut pack, true).unwrap();
            pack.rewind().unwrap();
            git::invoke(
                checkout.path(),
                &["index-pack", "--stdin", "--strict"],
                Some(pack),
            )
            .unwrap();
            assert_eq!(
                git::text(checkout.path(), &["cat-file", "blob", &oid]).unwrap(),
                "sample"
            );
        }
    }

    #[test]
    fn raw_and_sideband_preserve_binary_data_and_drop_progress() {
        for data in [
            &b"0007NAKPACK\x00\xff\n"[..],
            b"0008NAK\n00000009\x02log\n0007\x01PA000a\x01CK\x00\xff\n0000",
        ] {
            let mut out = Vec::new();
            receive_pack(data, &mut out, false).unwrap();
            assert_eq!(out, b"PACK\x00\xff\n");
        }
    }

    #[test]
    fn remote_errors_and_truncated_frames_fail_without_echoing_server_text() {
        for data in [
            &b"000eERR probe\n"[..],
            b"0007NAK000a\x03probe",
            b"0007NAK0009\x01PACK",
            b"0007NAK0006\x04x",
            b"0003",
            b"ffff",
            b"0000",
            b"0007NAK0009\x01P",
        ] {
            let error = receive_pack(data, Vec::new(), false).unwrap_err();
            assert_eq!(error.code, Code::ErrGit);
            assert_eq!(error.params, serde_json::json!({}));
        }
        let line = "ERR upload-pack: not our ref\n";
        let data = format!("{:04x}{line}", line.len() + 4);
        assert_eq!(
            receive_pack(data.as_bytes(), Vec::new(), true)
                .unwrap_err()
                .code,
            Code::ErrSourceRef
        );
    }
}
