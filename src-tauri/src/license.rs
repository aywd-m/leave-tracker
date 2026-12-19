use base64::{engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD}, Engine as _};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Serialize;
use std::{fs, path::PathBuf};
use tauri::{AppHandle, Manager};

// Your 32-byte Ed25519 PUBLIC key, base64 (44 chars). From your keygen tool.
// This is safe to ship; the private key never leaves your mint machine.
const PUBLIC_KEY_B64: &str = "2UCYZrX4Yy/3pU8a0RlxUB7q75n+htTNLe3NCO4iegY=";

#[derive(Serialize)]
pub struct VerifyResult { pub valid: bool, pub email: String }

#[derive(Serialize)]
pub struct LicenseStatus { pub valid: bool, pub email: String }

// Accept whichever base64 flavour your mint emits.
fn decode_b64(s: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(s).ok()
        .or_else(|| STANDARD_NO_PAD.decode(s).ok())
        .or_else(|| STANDARD.decode(s).ok())
}

// Never panics: returns None if the embedded key is missing/invalid.
fn public_key() -> Option<VerifyingKey> {
    // The keygen emits base64 (44 chars, ends with '='), not hex — decode as base64.
    let bytes_vec = decode_b64(PUBLIC_KEY_B64.trim())?;
    let bytes: [u8; 32] = bytes_vec.try_into().ok()?;
    VerifyingKey::from_bytes(&bytes).ok()
}

// Key format: b64(payload) "." b64(signature).
// The signature must be over the SAME bytes your mint signed. Here that's the
// decoded payload — which in your current keys is the licensee email.
// Returns the email on success.
fn verify_key(key: &str) -> Option<String> {
    let mut parts = key.trim().split('.');
    let payload_b64 = parts.next()?;
    let sig_b64 = parts.next()?;
    if parts.next().is_some() { return None; } // exactly two parts

    let payload = decode_b64(payload_b64)?;
    let sig = Signature::from_slice(&decode_b64(sig_b64)?).ok()?;
    public_key()?.verify_strict(&payload, &sig).ok()?;  // rejects tampered/malleable sigs
    String::from_utf8(payload).ok()
}

fn license_path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    let _ = fs::create_dir_all(&dir);
    Some(dir.join("license.key"))
}

#[tauri::command]
pub fn verify_license(app: AppHandle, key: String) -> VerifyResult {
    match verify_key(&key) {
        Some(email) => {
            if let Some(p) = license_path(&app) { let _ = fs::write(p, key.trim()); } // persist for next launch
            VerifyResult { valid: true, email }
        }
        None => VerifyResult { valid: false, email: String::new() },
    }
}

#[tauri::command]
pub fn check_license(app: AppHandle) -> LicenseStatus {
    let stored = license_path(&app).and_then(|p| fs::read_to_string(p).ok()).unwrap_or_default();
    let email = if stored.is_empty() { None } else { verify_key(&stored) };
    LicenseStatus { valid: email.is_some(), email: email.unwrap_or_default() }
}

// ADDED for the Rust-side gate: true when a valid stored licence exists.
// Never panics; any failure reads as "not licensed".
pub fn is_licensed(app: &AppHandle) -> bool {
    license_path(app)
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| verify_key(&s))
        .is_some()
}
