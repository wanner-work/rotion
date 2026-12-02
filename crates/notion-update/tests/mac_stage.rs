//! End to end on macOS without a window: a fake signed bundle at v1 stages v2 from a loopback
//! server (download, SHA-256, unpack, id/version/signature checks) and swaps it in.
#![cfg(target_os = "macos")]

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;

use notion_update::mac::Bundle;
use notion_update::{Manifest, hex_encode};
use sha2::{Digest as _, Sha256};

const ID: &str = "com.example.notion-update-test";

fn make_app(dir: &Path, version: &str) -> PathBuf {
    let app = dir.join("Test.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    let exe = app.join("Contents/MacOS/test");
    std::fs::write(&exe, format!("#!/bin/sh\necho {version}\n")).unwrap();
    Command::new("chmod").arg("+x").arg(&exe).status().unwrap();
    std::fs::write(
        app.join("Contents/Info.plist"),
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>{ID}</string>
<key>CFBundleExecutable</key><string>test</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
</dict></plist>"#
        ),
    )
    .unwrap();
    assert!(Command::new("codesign").args(["--force", "--sign", "-"]).arg(&app).status().unwrap().success());
    app
}

/// Serves `body` once per connection on a loopback port; returns the base URL.
fn serve(body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = s.write_all(&body);
        }
    });
    format!("http://{addr}")
}

#[test]
fn stages_and_swaps_a_newer_bundle() {
    let tmp = tempfile::tempdir().unwrap();
    let installed_dir = tmp.path().join("Applications");
    let build_dir = tmp.path().join("build");
    std::fs::create_dir_all(&installed_dir).unwrap();
    std::fs::create_dir_all(&build_dir).unwrap();
    let installed = make_app(&installed_dir, "1.0.0");
    let next = make_app(&build_dir, "1.1.0");
    let zip = tmp.path().join("next.zip");
    assert!(Command::new("ditto").args(["-c", "-k", "--keepParent"]).arg(&next).arg(&zip).status().unwrap().success());
    let bytes = std::fs::read(&zip).unwrap();
    let base = serve(bytes.clone());
    let manifest = Manifest {
        schema: 1,
        version: "1.1.0".into(),
        notes: String::new(),
        url: format!("{base}/next.zip"),
        size: bytes.len() as u64,
        sha256: hex_encode(&Sha256::digest(&bytes)),
        signature: String::new(),
    };
    let bundle = Bundle { path: installed.clone(), id: ID.into(), exe_rel: "Contents/MacOS/test".into(), team: None };
    unsafe { std::env::set_var("HOME", tmp.path()) };

    // A wrong hash never stages.
    let mut bad = manifest.clone();
    bad.sha256 = "00".repeat(32);
    assert!(bundle.stage(&bad, "1.0.0", &|_, _| {}).unwrap_err().contains("SHA-256"));
    // A bundle for another version never stages.
    let mut wrong_version = manifest.clone();
    wrong_version.version = "1.2.0".into();
    assert!(bundle.stage(&wrong_version, "1.0.0", &|_, _| {}).unwrap_err().contains("version"));

    let seen = std::sync::Mutex::new(0u64);
    let staged = bundle.stage(&manifest, "1.0.0", &|done, _| *seen.lock().unwrap() = done).unwrap();
    assert_eq!(*seen.lock().unwrap(), bytes.len() as u64);
    bundle.apply(&staged).unwrap();
    let out = Command::new(installed.join("Contents/MacOS/test")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1.1.0");
    assert!(!staged.dir.exists(), "the stage folder is removed");
    let leftovers: Vec<_> = std::fs::read_dir(&installed_dir).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(leftovers.len(), 1, "only the swapped app remains: {leftovers:?}");
}