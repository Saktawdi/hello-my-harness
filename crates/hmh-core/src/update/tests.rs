use super::*;

#[test]
fn assets_match_the_release_matrix() {
    for (os, arch, asset) in [
        ("windows", "x86_64", "hmh-x86_64-pc-windows-msvc.exe"),
        ("linux", "x86_64", "hmh-x86_64-unknown-linux-gnu"),
        ("macos", "aarch64", "hmh-aarch64-apple-darwin"),
    ] {
        assert_eq!(asset_for(os, arch).unwrap(), asset);
    }
    for (os, arch) in [
        ("macos", "x86_64"),
        ("linux", "aarch64"),
        ("freebsd", "x86_64"),
    ] {
        assert_eq!(asset_for(os, arch).unwrap_err().code, Code::ErrUnsupported);
    }
}

#[test]
fn versions_are_strict_numeric_triples() {
    assert_eq!(version("v0.1.9").unwrap(), version("0.1.9").unwrap());
    assert!(version("0.1.10").unwrap() > version("v0.1.9").unwrap());
    assert!(version("0.10.0").unwrap() > version("0.9.99").unwrap());
    assert!(version("1.0.0").unwrap() > version("0.99.99").unwrap());
    for invalid in [
        "",
        "v",
        "0.1",
        "0.1.",
        "0..1",
        "v1.2.3.4",
        "00.1.2",
        "1.02.3",
        "1.2.03",
        "1.2.3-rc1",
        "1.2.3+build",
        "1.2.3\n",
        " 1.2.3",
        "v+1.2.3",
        "1.2.-3",
        "vv1.2.3",
        "v1.2.3/x",
        "18446744073709551616.1.2",
    ] {
        assert_eq!(
            version(invalid).unwrap_err().code,
            Code::ErrArguments,
            "{invalid:?}"
        );
    }
}

#[test]
fn checksum_requires_one_exact_original_name_and_a_well_formed_manifest() {
    let hash = "aF".repeat(32);
    let line = format!("{hash}  hmh.exe\n");
    let sums = format!("{hash}  other\r\n{hash} *hmh.exe\r\n");
    assert_eq!(checksum(&sums, "hmh.exe").unwrap(), hash);
    assert_eq!(checksum(&line, "hmh.exe").unwrap(), hash);
    for invalid in [
        String::new(),
        line.repeat(2),
        line.replace("hmh", "HMH"),
        line.replace(".exe", ".exe.old"),
        format!("{hash}  ./hmh.exe"),
        format!("{hash} hmh.exe"),
        format!("{hash}  hmh.exe extra"),
        format!("{}  hmh.exe", &hash[1..]),
        format!("{hash}0  hmh.exe"),
        format!("{}  hmh.exe", "z".repeat(64)),
        format!("{line}bad\n"),
    ] {
        assert_eq!(
            checksum(&invalid, "hmh.exe").unwrap_err().code,
            Code::ErrChecksum
        );
    }
    let code = serde_json::to_string(&Code::ErrChecksum).unwrap();
    assert_eq!(code, r#""ERR_CHECKSUM""#);
    assert_eq!(
        serde_json::from_str::<Code>(&code).unwrap(),
        Code::ErrChecksum
    );
}

#[test]
fn release_assets_must_belong_to_the_same_https_release() {
    let mut release = Release {
        tag_name: "v1.2.3".into(),
        assets: vec![],
    };
    assert_eq!(
        release.asset_url(DOWNLOADS, SUMS).unwrap_err().code,
        Code::ErrChecksum
    );
    let url = format!("{DOWNLOADS}/v1.2.3/{SUMS}");
    release.assets.push(Asset {
        name: SUMS.into(),
        browser_download_url: url.clone(),
    });
    assert_eq!(release.asset_url(DOWNLOADS, SUMS).unwrap(), url);
    for bad in [
        url.replace("https:", "http:"),
        url.replace("github.com", "github.com.invalid"),
        url.replace("v1.2.3", "v1.2.4"),
        format!("{url}?secret=probe"),
        format!("{url}.bak"),
    ] {
        release.assets[0].browser_download_url = bad;
        assert_eq!(
            release.asset_url(DOWNLOADS, SUMS).unwrap_err().code,
            Code::ErrOrigin
        );
    }
    release.assets.push(Asset {
        name: SUMS.into(),
        browser_download_url: url,
    });
    assert_eq!(
        release.asset_url(DOWNLOADS, SUMS).unwrap_err().code,
        Code::ErrChecksum
    );
}

#[test]
fn test_origin_is_limited_to_loopback() {
    if platform_asset().is_err() {
        return;
    }
    for origin in [
        "http://example.invalid",
        "file:///tmp",
        "http://127.0.0.1@host.invalid",
        "http://127.0.0.1/path",
    ] {
        let error = check_self_update("0.1.2", None, Some(origin)).unwrap_err();
        assert_eq!(error.code, Code::ErrOrigin);
    }
}

#[cfg(any(unix, windows))]
#[test]
fn linked_parent_and_target_are_rejected_before_installation_or_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let root = registry::canonical(dir.path()).unwrap();
    let bin = root.join("bin");
    let alias = root.join("alias");
    fs::create_dir(&bin).unwrap();
    fs::write(bin.join("hmh"), "current").unwrap();
    fs::write(bin.join("hmh.old"), "backup").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&bin, &alias).unwrap();
    #[cfg(windows)]
    junction::create(&bin, &alias).unwrap();
    assert_eq!(
        guard_target(&alias.join("hmh")).unwrap_err().code,
        Code::ErrUnsafePath
    );
    assert_eq!(guard_target(&alias).unwrap_err().code, Code::ErrUnsafePath);
    cleanup_old_binary(&alias.join("hmh"));
    assert_eq!(fs::read(bin.join("hmh.old")).unwrap(), b"backup");
    #[cfg(unix)]
    {
        let link = root.join("hmh");
        std::os::unix::fs::symlink(bin.join("hmh"), &link).unwrap();
        assert_eq!(guard_target(&link).unwrap_err().code, Code::ErrUnsafePath);
    }
}
