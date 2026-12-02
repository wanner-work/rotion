//! Release tooling for the update feed (used by `.github/workflows/release.yml`).
//!
//! ```text
//! notion-release keygen
//!     Prints a new Ed25519 key pair: the secret (for the repository secret
//!     NOTION_UPDATE_SIGNING_KEY) and the public key (notion_update::PUBLIC_KEY_HEX).
//! notion-release manifest --version 0.2.0 --archive app.zip --url https://… [--notes notes.md]
//!     Prints the signed latest.json; the secret key is read from NOTION_UPDATE_SIGNING_KEY.
//! notion-release verify latest.json app.zip
//!     Checks a manifest against the built-in public key and the archive.
//! ```

use std::io::Read as _;
use std::process::ExitCode;

use ed25519_dalek::{Signer as _, SigningKey};
use notion_update::{Manifest, PUBLIC_KEY_HEX, hex_encode, parse_manifest, signed_message};
use sha2::{Digest as _, Sha256};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen") => keygen(),
        Some("manifest") => manifest(&args[1..]),
        Some("verify") => verify(&args[1..]),
        _ => Err("usage: notion-release keygen | manifest --version V --archive F --url U [--notes F] | verify MANIFEST ARCHIVE".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("notion-release: {e}");
            ExitCode::FAILURE
        }
    }
}

fn keygen() -> Result<(), String> {
    let mut seed = [0u8; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut seed)).map_err(|e| format!("no randomness: {e}"))?;
    let sk = SigningKey::from_bytes(&seed);
    println!("secret {}", hex_encode(&seed));
    println!("public {}", hex_encode(sk.verifying_key().as_bytes()));
    Ok(())
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn sha256_file(path: &str) -> Result<(String, u64), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    Ok((hex_encode(&Sha256::digest(&bytes)), bytes.len() as u64))
}

fn manifest(args: &[String]) -> Result<(), String> {
    let version = flag(args, "--version").ok_or("--version is required")?.trim_start_matches('v');
    let archive = flag(args, "--archive").ok_or("--archive is required")?;
    let url = flag(args, "--url").ok_or("--url is required")?;
    let notes = match flag(args, "--notes") {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))?,
        None => String::new(),
    };
    let secret = std::env::var("NOTION_UPDATE_SIGNING_KEY").map_err(|_| "NOTION_UPDATE_SIGNING_KEY is not set")?;
    let seed: [u8; 32] = (0..64)
        .step_by(2)
        .map(|i| secret.trim().get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok()))
        .collect::<Option<Vec<u8>>>()
        .filter(|_| secret.trim().len() == 64)
        .and_then(|v| v.try_into().ok())
        .ok_or("NOTION_UPDATE_SIGNING_KEY must be 64 hex chars")?;
    let sk = SigningKey::from_bytes(&seed);
    if hex_encode(sk.verifying_key().as_bytes()) != PUBLIC_KEY_HEX {
        return Err("NOTION_UPDATE_SIGNING_KEY does not belong to the app's built-in public key".into());
    }
    let (sha256, size) = sha256_file(archive)?;
    let signature = hex_encode(&sk.sign(&signed_message(version, &sha256, size)).to_bytes());
    let m = Manifest { schema: 1, version: version.to_owned(), notes, url: url.to_owned(), size, sha256, signature };
    let text = serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?;
    parse_manifest(&text, PUBLIC_KEY_HEX)?;
    println!("{text}");
    Ok(())
}

fn verify(args: &[String]) -> Result<(), String> {
    let [manifest, archive] = args else { return Err("usage: notion-release verify MANIFEST ARCHIVE".into()) };
    let text = std::fs::read_to_string(manifest).map_err(|e| format!("cannot read {manifest}: {e}"))?;
    let m = parse_manifest(&text, PUBLIC_KEY_HEX)?;
    let (sha256, size) = sha256_file(archive)?;
    if sha256 != m.sha256 || size != m.size {
        return Err(format!("{archive} does not match the manifest"));
    }
    println!("ok: {} ({size} bytes, signature valid)", m.version);
    Ok(())
}