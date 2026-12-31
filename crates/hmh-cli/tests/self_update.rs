//! Run the real argument parser, confirmation and installer in a disposable process.
//! Only this test driver accepts a mock origin. The installed CLI has no such switch.
#![forbid(unsafe_code)]

#[path = "../src/main.rs"]
mod cli;

use hmh_core::update::platform_asset;
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::{Command, ExitCode, Stdio},
    thread,
};

const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn invoke(
    exe: &Path,
    options: &[&str],
    tag: &str,
    sums: &str,
    exit: i32,
    requests: usize,
) -> Value {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let origin = format!("http://{addr}");
    let asset = platform_asset().unwrap();
    let downloads = format!("/releases/download/{tag}");
    let release = json!({"tag_name":tag, "assets":[
        {"name":asset, "browser_download_url":format!("{origin}{downloads}/{asset}")},
        {"name":"SHA256SUMS", "browser_download_url":format!("{origin}{downloads}/SHA256SUMS")}
    ]})
    .to_string();
    let endpoint = if options.contains(&"--version") {
        format!("/releases/tags/{tag}")
    } else {
        "/releases/latest".to_owned()
    };
    let routes = [
        (endpoint, release),
        (format!("{downloads}/SHA256SUMS"), sums.to_owned()),
        (format!("{downloads}/{asset}"), "abc".to_owned()),
    ];
    let server = thread::spawn(move || {
        let mut count = 0;
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(&stream).lines();
            let Some(line) = lines.next() else { break };
            let (route, body) = &routes[count];
            assert_eq!(line.unwrap(), format!("GET {route} HTTP/1.1"));
            for line in lines {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            count += 1;
        }
        count
    });
    let output = Command::new(exe)
        .env("HMH_TEST_ORIGIN", &origin)
        .arg("self-update")
        .args(options)
        .arg("--json")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    // A connection with no request terminates the server even on early CLI errors.
    drop(TcpStream::connect(addr).unwrap());
    assert_eq!(server.join().unwrap(), requests, "{output:?}");
    assert_eq!(output.status.code(), Some(exit), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(stdout.lines().count(), 1);
    let receipt: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(receipt["ok"], exit == 0);
    receipt
}

fn main() -> ExitCode {
    if let Ok(origin) = env::var("HMH_TEST_ORIGIN") {
        return cli::run(Some(&origin));
    }
    if env::args().nth(1).as_deref() == Some("--version") {
        return cli::main();
    }
    let Ok(asset) = platform_asset() else {
        return ExitCode::SUCCESS;
    };
    let home = tempfile::tempdir().unwrap();
    // macOS exposes the temporary directory through the `/var` system alias.
    // Use its real path so the production symlink guard can keep rejecting
    // unknown linked parents without rejecting this test fixture.
    let home_path = fs::canonicalize(home.path()).unwrap();
    let exe = home_path.join(format!("hmh{}", env::consts::EXE_SUFFIX));
    let original = fs::copy(env::current_exe().unwrap(), &exe).unwrap();
    let current = concat!("v", env!("CARGO_PKG_VERSION"));
    let newer = "v10.2.1";
    let valid = format!("{ABC}  {asset}\n");
    #[cfg(windows)]
    let old = home_path.join("hmh.exe.old");
    #[cfg(windows)]
    fs::write(&old, b"previous").unwrap();
    let check = invoke(&exe, &["--check"], newer, "", 0, 1);
    assert_eq!(check["current"], current);
    assert_eq!(check["latest"], newer);
    assert_eq!(check["update_available"], true);
    assert_eq!(check["asset"], asset);
    assert!(check["download_url"].as_str().unwrap().ends_with(asset));
    assert!(
        check["checksum_url"]
            .as_str()
            .unwrap()
            .ends_with("/SHA256SUMS")
    );
    #[cfg(windows)]
    {
        assert_eq!(fs::read(&old).unwrap(), b"previous");
        assert!(
            Command::new(&exe)
                .arg("--version")
                .output()
                .unwrap()
                .status
                .success()
        );
        assert!(!old.exists());
    }
    let denied = invoke(&exe, &[], newer, "", 2, 1);
    assert_eq!(denied["code"], "ERR_TTY_REQUIRED");
    assert!(denied["params"]["hint"].as_str().unwrap().contains("--yes"));
    assert_eq!(invoke(&exe, &[], current, "", 0, 1)["status"], "up_to_date");
    assert_eq!(
        invoke(&exe, &["--yes"], "v0.0.1", "", 0, 1)["status"],
        "up_to_date"
    );
    let pinned = ["--check", "--version", "0.0.1", "--yes"];
    assert_eq!(
        invoke(&exe, &pinned, "v0.0.1", "", 0, 1)["update_available"],
        false
    );
    for (sums, requests) in [
        (format!("{ABC}  {asset}.bak\n"), 2),
        (format!("{}  {asset}\n", "0".repeat(64)), 3),
        (valid.repeat(2), 2),
    ] {
        let result = invoke(&exe, &["--yes"], newer, &sums, 4, requests);
        assert_eq!(result["code"], "ERR_CHECKSUM");
        assert_eq!(fs::metadata(&exe).unwrap().len(), original);
        assert_eq!(fs::read_dir(&home_path).unwrap().count(), 1);
    }
    let result = invoke(
        &exe,
        &["--version", current, "--yes"],
        current,
        &valid,
        0,
        3,
    );
    assert_eq!(result["status"], "updated");
    assert_eq!(fs::read(&exe).unwrap(), b"abc");
    #[cfg(windows)]
    {
        assert_eq!(fs::metadata(&old).unwrap().len(), original);
        assert!(!home_path.join("hmh.exe.new").exists());
        hmh_core::update::cleanup_old_binary(&exe);
        assert!(!old.exists());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&exe).unwrap().permissions().mode() & 0o7777,
            0o755
        );
    }
    assert_eq!(fs::read_dir(&home_path).unwrap().count(), 1);
    ExitCode::SUCCESS
}
