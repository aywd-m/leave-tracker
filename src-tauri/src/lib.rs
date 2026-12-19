//! Leave Tracker - Tauri backend.
//!
//! The page (src/index.html) holds the whole app. This backend only:
//! - reads and writes the board files in the shared folder (team.json + one leave_<id>.json per member),
//!   always writing a .part file first and renaming it, and keeping one backup per file per day;
//! - keeps the local draft of unsaved changes (<data dir>/Leave Tracker/draft.json);
//! - tells the page who is signed in to the computer (to pre-select their name);
//! - opens the window full size with no flash (same recipe as 360 Builder).
//! std only. No unwrap/expect on user data (panic = "abort" in release).

mod license;
mod trial;

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

/// Backups of the board files: <shared folder>/_backups/<YYYY-MM-DD>/<file>, oldest days removed.
const BACKUP_DIR: &str = "_backups";
const BACKUP_DAYS_KEPT: usize = 30;
/// A board file is small; anything larger is not ours.
const MAX_DOC_BYTES: u64 = 20 * 1024 * 1024;

// ---------------------------------------------------------------- settings

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    #[serde(default)]
    shared_folder: String,
    /// The board code ("LT-XXXX-XXXX") of the shared folder: lets the app find the folder again
    /// when its location changes (another drive letter, another sync account).
    #[serde(default)]
    board_code: String,
}

fn settings_path(app: &AppHandle) -> Option<PathBuf> {
    let dir = app.path().app_config_dir().ok()?;
    let _ = fs::create_dir_all(&dir);
    Some(dir.join("settings.json"))
}

fn load_settings(app: &AppHandle) -> Settings {
    settings_path(app)
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_settings(app: &AppHandle, s: &Settings) -> Result<(), String> {
    let p = settings_path(app).ok_or_else(|| "Could not find the settings folder".to_string())?;
    let txt = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    write_atomic(&p, txt.as_bytes()).map_err(|e| format!("Could not save settings: {}", e))
}

/// Write to <file>.part, then rename over the file, so a failed write never leaves half a file.
fn write_atomic(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut part = target.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    fs::write(&part, bytes)?;
    fs::rename(&part, target).map_err(|e| {
        let _ = fs::remove_file(&part);
        e
    })
}

// ---------------------------------------------------------------- shared folder

#[derive(Serialize)]
struct FolderInfo {
    /// Empty when no folder has been chosen yet.
    path: String,
    /// False when the folder is set but cannot be reached (network drive offline, folder moved).
    reachable: bool,
    /// The board code saved with the folder (empty for boards made before board codes).
    code: String,
}

/// The file that makes a folder a Leave Tracker board. Its code is what users type to join.
const MARKER: &str = "leave-tracker-board.json";

fn read_marker_code(dir: &Path) -> Option<String> {
    let txt = fs::read_to_string(dir.join(MARKER)).ok()?;
    let v: serde_json::Value = serde_json::from_str(&txt).ok()?;
    v.get("code").and_then(|c| c.as_str()).map(|c| c.to_string())
}

fn valid_code(code: &str) -> bool {
    code.len() >= 6 && code.len() <= 24 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn shared_folder(app: &AppHandle) -> Result<PathBuf, String> {
    let s = load_settings(app);
    let p = s.shared_folder.trim();
    if p.is_empty() {
        return Err("No shared folder chosen".into());
    }
    let p = PathBuf::from(p);
    if !p.is_dir() {
        return Err(format!("The shared folder \"{}\" cannot be reached", p.display()));
    }
    Ok(p)
}

#[tauri::command]
fn get_shared_folder(app: AppHandle) -> FolderInfo {
    let s = load_settings(&app);
    let path = s.shared_folder.trim().to_string();
    let mut reachable = !path.is_empty() && Path::new(&path).is_dir();
    // A folder with a board code must still be that board (guards against a moved or replaced folder).
    if reachable && !s.board_code.is_empty() && read_marker_code(Path::new(&path)).as_deref() != Some(s.board_code.as_str()) {
        reachable = false;
    }
    FolderInfo { path, reachable, code: s.board_code }
}

/// Choose the shared folder. An empty path forgets it. With a code, the folder must hold that board's marker.
#[tauri::command]
fn set_shared_folder(app: AppHandle, path: String, code: Option<String>) -> Result<FolderInfo, String> {
    let t = path.trim().trim_matches('"').trim_matches('\'').to_string();
    if !t.is_empty() && !Path::new(&t).is_dir() {
        return Err(format!("\"{}\" is not a folder", t));
    }
    let code = code.unwrap_or_default().trim().to_string();
    if !t.is_empty() && !code.is_empty() {
        if !valid_code(&code) {
            return Err("That board code is not valid".into());
        }
        if read_marker_code(Path::new(&t)).as_deref() != Some(code.as_str()) {
            return Err("That folder is not this team board".into());
        }
    }
    save_settings(&app, &Settings { shared_folder: t, board_code: code })?;
    Ok(get_shared_folder(app))
}

/// Admin: make a folder a board. Writes the marker; refuses a folder that already belongs to another board.
#[tauri::command]
fn write_board_marker(path: String, code: String, name: String) -> Result<String, String> {
    if !valid_code(&code) {
        return Err("Invalid board code".into());
    }
    let dir = PathBuf::from(path.trim());
    if !dir.is_dir() {
        return Err(format!("\"{}\" is not a folder", dir.display()));
    }
    if let Some(existing) = read_marker_code(&dir) {
        return Ok(existing); // already a board: keep its code
    }
    let json = serde_json::json!({ "app": "leave-tracker", "code": code, "name": name.chars().take(80).collect::<String>() });
    write_atomic(&dir.join(MARKER), serde_json::to_string_pretty(&json).map_err(|e| e.to_string())?.as_bytes())
        .map_err(|e| format!("Could not write to that folder: {}", e))?;
    Ok(code)
}

/// The folders where cloud drives appear on this computer (OneDrive, Google Drive, Dropbox).
fn sync_roots() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut add = |p: PathBuf| {
        // the same drive can appear twice (a link in the home folder and the real folder): keep one
        let real = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if p.is_dir() && !roots.iter().any(|r| fs::canonicalize(r).unwrap_or_else(|_| r.clone()) == real) {
            roots.push(p);
        }
    };
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    for var in ["OneDrive", "OneDriveCommercial", "OneDriveConsumer"] {
        if let Some(v) = std::env::var_os(var) {
            add(PathBuf::from(v));
        }
    }
    if let Some(h) = &home {
        // macOS: ~/Library/CloudStorage/<provider>-<account>
        if let Ok(rd) = fs::read_dir(h.join("Library").join("CloudStorage")) {
            for e in rd.flatten() {
                add(e.path());
            }
        }
        // Folders in the home folder that look like a cloud drive (also OneDrive's "OneDrive - Company")
        if let Ok(rd) = fs::read_dir(h) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_lowercase();
                if n.starts_with("onedrive") || n.starts_with("google drive") || n.starts_with("googledrive") || n.starts_with("dropbox") || n.starts_with("sharepoint") {
                    add(e.path());
                }
            }
        }
    }
    // Windows: Google Drive for desktop is a drive letter holding "My Drive" / "Shared drives"
    #[cfg(windows)]
    for letter in b'D'..=b'Z' {
        let root = PathBuf::from(format!("{}:\\", letter as char));
        for sub in ["My Drive", "Shared drives", ".shortcut-targets-by-id"] {
            add(root.join(sub));
        }
    }
    roots
}

/// Looks for the folder that holds the marker of this board code, below the cloud drive folders.
/// Shallow folders first (breadth-first), a few levels deep: listing a big online-only OneDrive folder can be slow,
/// so the board folder should sit near the top of the drive. Stops when `stop` is set.
fn search_board(code: &str, stop: &std::sync::atomic::AtomicBool, found: &std::sync::Mutex<Vec<PathBuf>>) {
    use std::sync::atomic::Ordering;
    const MAX_DEPTH: usize = 3;
    // Shortcuts can loop back to a folder already seen (OneDrive does this): visit each real folder once.
    let mut seen: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = std::collections::VecDeque::new();
    for p in sync_roots() {
        if seen.insert(fs::canonicalize(&p).unwrap_or_else(|_| p.clone())) {
            queue.push_back((p, 0));
        }
    }
    while let Some((dir, depth)) = queue.pop_front() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        if read_marker_code(&dir).as_deref() == Some(code) {
            if let Ok(mut f) = found.lock() {
                if !f.contains(&dir) {
                    f.push(dir);
                }
            }
            continue;
        }
        if depth >= MAX_DEPTH {
            continue;
        }
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let name = e.file_name().to_string_lossy().to_string();
                if (name.starts_with('.') && name != ".shortcut-targets-by-id") || name == "node_modules" || name.starts_with('$') {
                    continue;
                }
                // file_type() does not follow links: it is a cheap check that avoids a stat on every file.
                // A folder shortcut (symlink) is followed by is_dir().
                let is_dir = match e.file_type() {
                    Ok(t) if t.is_dir() => true,
                    Ok(t) if t.is_symlink() => e.path().is_dir(),
                    _ => false,
                };
                if is_dir {
                    let path = e.path();
                    if seen.insert(fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
                        queue.push_back((path, depth + 1));
                    }
                }
            }
        }
    }
}

/// Runs the search on its own thread with a hard time limit, so it can never hang the app.
fn find_board_blocking(code: String) -> Vec<PathBuf> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    let stop = Arc::new(AtomicBool::new(false));
    let found = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let done = Arc::new(AtomicBool::new(false));
    {
        let (stop, found, done, code) = (stop.clone(), found.clone(), done.clone(), code);
        std::thread::spawn(move || {
            search_board(&code, &stop, &found);
            done.store(true, Ordering::Relaxed);
        });
    }
    let started = std::time::Instant::now();
    while !done.load(Ordering::Relaxed) && started.elapsed() < std::time::Duration::from_secs(20) {
        std::thread::sleep(std::time::Duration::from_millis(100));
        // as soon as the board is found there is no need to look further
        if found.lock().map(|f| !f.is_empty()).unwrap_or(false) {
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    let mut out = found.lock().map(|f| f.clone()).unwrap_or_default();
    out.sort_by_key(|p| p.as_os_str().len());
    out
}

/// Users paste the board code; the app finds the synced folder itself.
#[tauri::command]
async fn find_board(code: String) -> Result<Vec<String>, String> {
    let code = code.trim().to_string();
    if !valid_code(&code) {
        return Err("That board code is not valid".into());
    }
    let found = tauri::async_runtime::spawn_blocking(move || find_board_blocking(code))
        .await
        .map_err(|e| format!("Search failed: {}", e))?;
    Ok(found.into_iter().map(|p| p.to_string_lossy().to_string()).collect())
}

/// Only the board's own files: team.json and leave_<id>.json. Never a path.
fn valid_doc_name(name: &str) -> bool {
    let id_ok = |id: &str| !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if name == "team.json" {
        return true;
    }
    // leave_<id>.json, presence_<id>.json
    for prefix in ["leave_", "presence_"] {
        if let Some(id) = name.strip_prefix(prefix).and_then(|r| r.strip_suffix(".json")) {
            return id_ok(id);
        }
    }
    // log_<id>_<YYYY-MM>.json (a person's own change log, one file per month)
    if let Some(rest) = name.strip_prefix("log_").and_then(|r| r.strip_suffix(".json")) {
        if rest.len() > 8 && rest.is_char_boundary(rest.len() - 8) {
            let (id, month) = rest.split_at(rest.len() - 8); // "_YYYY-MM"
            let b = month.as_bytes();
            return id_ok(id) && b[0] == b'_' && b[1..5].iter().all(u8::is_ascii_digit) && b[5] == b'-' && b[6..8].iter().all(u8::is_ascii_digit);
        }
    }
    false
}

/// Every presence_* or log_* file at once (name + text). `since` ("YYYY-MM") skips older log months.
#[tauri::command]
async fn read_docs(app: AppHandle, prefix: String, since: Option<String>) -> Result<Vec<(String, String)>, String> {
    if prefix != "presence_" && prefix != "log_" {
        return Err("Invalid file group".into());
    }
    if !(license::is_licensed(&app) || trial::trial_active(&app)) {
        return Err("Your trial has ended. Enter a licence key to continue.".into());
    }
    let dir = shared_folder(&app)?;
    let rd = fs::read_dir(&dir).map_err(|e| format!("Could not read the shared folder: {}", e))?;
    let since = since.unwrap_or_default();
    let mut out = Vec::new();
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        if !name.starts_with(&prefix) || !valid_doc_name(&name) {
            continue;
        }
        if prefix == "log_" && !since.is_empty() {
            let month = &name[name.len() - 12..name.len() - 5]; // "YYYY-MM" before ".json"
            if month < since.as_str() {
                continue;
            }
        }
        let p = ent.path();
        match fs::metadata(&p) {
            Ok(m) if m.is_file() && m.len() <= MAX_DOC_BYTES => {}
            _ => continue,
        }
        if let Ok(text) = fs::read_to_string(&p) {
            out.push((name, text));
        }
    }
    Ok(out)
}

/// The text of one board file, or None when it does not exist yet.
/// The page parses it: a half-synced file fails to parse and nothing is overwritten.
#[tauri::command]
async fn read_doc(app: AppHandle, name: String) -> Result<Option<String>, String> {
    if !(license::is_licensed(&app) || trial::trial_active(&app)) {
        return Err("Your trial has ended. Enter a licence key to continue.".into());
    }
    if !valid_doc_name(&name) {
        return Err("Invalid file name".into());
    }
    let p = shared_folder(&app)?.join(&name);
    let md = match fs::metadata(&p) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("Could not read {}: {}", name, e)),
    };
    if md.len() > MAX_DOC_BYTES {
        return Err(format!("{} is too large", name));
    }
    fs::read_to_string(&p)
        .map(Some)
        .map_err(|e| format!("Could not read {}: {}", name, e))
}

#[tauri::command]
async fn write_doc(app: AppHandle, name: String, json: String) -> Result<(), String> {
    // The board (reading and saving) needs a valid licence or a running trial; the check lives here, not in the page
    if !(license::is_licensed(&app) || trial::trial_active(&app)) {
        return Err("Your trial has ended. Enter a licence key to continue.".into());
    }
    if !valid_doc_name(&name) {
        return Err("Invalid file name".into());
    }
    serde_json::from_str::<serde_json::Value>(&json).map_err(|e| format!("Not valid JSON: {}", e))?;
    let dir = shared_folder(&app)?;
    let target = dir.join(&name);
    if name == "team.json" || name.starts_with("leave_") {
        backup_once_a_day(&dir, &name, &target);
    }
    write_atomic(&target, json.as_bytes()).map_err(|e| format!("Could not save {}: {}", name, e))
}

/// Every file name in the shared folder (the page looks for "conflicted copy" files from OneDrive/Dropbox).
#[tauri::command]
async fn list_docs(app: AppHandle) -> Result<Vec<String>, String> {
    let dir = shared_folder(&app)?;
    let rd = fs::read_dir(&dir).map_err(|e| format!("Could not read the shared folder: {}", e))?;
    let mut out: Vec<String> = rd
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.to_lowercase().ends_with(".json"))
        .collect();
    out.sort();
    Ok(out)
}

/// Before the first write of the day, copy the current file to _backups/<today>/.
/// Best effort: a failed backup never blocks saving.
fn backup_once_a_day(dir: &Path, name: &str, current: &Path) {
    if !current.is_file() {
        return;
    }
    let root = dir.join(BACKUP_DIR);
    let day = root.join(today());
    let dest = day.join(name);
    if dest.exists() {
        return;
    }
    if fs::create_dir_all(&day).is_err() {
        return;
    }
    let _ = fs::copy(current, &dest);
    // Keep the most recent days only (folder names sort by date).
    if let Ok(rd) = fs::read_dir(&root) {
        let mut days: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        days.sort();
        if days.len() > BACKUP_DAYS_KEPT {
            for old in &days[..days.len() - BACKUP_DAYS_KEPT] {
                let _ = fs::remove_dir_all(old);
            }
        }
    }
}

/// Today's date (UTC) as YYYY-MM-DD, std only (civil-from-days algorithm).
fn today() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

// ---------------------------------------------------------------- local draft

/// <data dir>/Leave Tracker/draft.json - Windows: %APPDATA%\Leave Tracker, macOS: ~/Library/Application Support/Leave Tracker.
fn draft_path(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .data_dir()
        .map_err(|e| format!("Could not find the app data folder: {}", e))?
        .join("Leave Tracker");
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {}", dir.display(), e))?;
    Ok(dir.join("draft.json"))
}

#[tauri::command]
async fn read_draft(app: AppHandle) -> Result<Option<String>, String> {
    let p = draft_path(&app)?;
    match fs::read_to_string(&p) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("Could not read the draft: {}", e)),
    }
}

#[tauri::command]
async fn write_draft(app: AppHandle, json: String) -> Result<(), String> {
    serde_json::from_str::<serde_json::Value>(&json).map_err(|e| format!("Not valid JSON: {}", e))?;
    let p = draft_path(&app)?;
    write_atomic(&p, json.as_bytes()).map_err(|e| format!("Could not save the draft: {}", e))
}

#[tauri::command]
async fn clear_draft(app: AppHandle) -> Result<(), String> {
    let p = draft_path(&app)?;
    match fs::remove_file(&p) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Could not clear the draft: {}", e)),
    }
}

// ---------------------------------------------------------------- computer user

/// The computer's sign-in name (Windows USERNAME, macOS USER) and computer name.
/// Used only to pre-select the member's name; the PIN is still required to edit.
#[tauri::command]
fn get_user() -> std::collections::HashMap<String, String> {
    fn run(cmd: &str, args: &[&str]) -> String {
        std::process::Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }
    let mut user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default()
        .trim()
        .to_string();
    let mut pc = std::env::var("COMPUTERNAME").unwrap_or_default().trim().to_string();
    if cfg!(target_os = "macos") {
        if user.is_empty() {
            user = run("id", &["-un"]);
        }
        if pc.is_empty() {
            pc = run("scutil", &["--get", "ComputerName"]);
        }
    }
    let mut m = std::collections::HashMap::new();
    m.insert("username".to_string(), user);
    m.insert("computer".to_string(), pc);
    m
}

// ---------------------------------------------------------------- folder picker

/// A native "choose a folder" window with no plugin: PowerShell on Windows, AppleScript on macOS
/// (same as Smart Dashboard). Returns an empty string when the user cancels.
#[tauri::command]
async fn pick_folder() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    let out = {
        use std::os::windows::process::CommandExt;
        const SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms; \
            $f = New-Object System.Windows.Forms.Form; $f.TopMost = $true; \
            $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
            $d.Description = 'Choose the shared Leave Tracker folder'; \
            $d.ShowNewFolderButton = $true; \
            if ($d.ShowDialog($f) -eq [System.Windows.Forms.DialogResult]::OK) { \
                [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
                [Console]::Out.Write($d.SelectedPath) }";
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", SCRIPT])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .output()
    };
    #[cfg(target_os = "macos")]
    let out = std::process::Command::new("osascript")
        .args([
            "-e",
            "POSIX path of (choose folder with prompt \"Choose the shared Leave Tracker folder\")",
        ])
        .output();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let out: std::io::Result<std::process::Output> = Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "no folder window on this system",
    ));
    let out = out.map_err(|e| format!("Could not open the folder window: {}", e))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

// ---------------------------------------------------------------- updates (from the board folder)
//
// Same idea as k.PDF: the installer is signed with the update key and the app checks the signature against
// the public key in tauri.conf.json (plugins.updater.pubkey) BEFORE it runs anything. A file that was not
// signed with that key is refused, whoever put it in the folder. No key in the build = updates are off.
// The installers and latest.json sit in <board folder>/_app/ (the folder everyone already syncs).

#[derive(Serialize)]
struct UpdateInfo {
    version: String,
    current: String,
    notes: String,
    /// Windows: the app can install it. Mac: the app only shows the file.
    can_install: bool,
}

struct FoundUpdate {
    info: UpdateInfo,
    file: PathBuf,
    /// GitHub download address; the installer is downloaded only when the person presses Update.
    url: Option<String>,
    signature: String,
}

/// GitHub repository ("owner/name") that publishes the releases: plugins.updater.repo in tauri.conf.json.
fn update_repo(app: &AppHandle) -> Option<String> {
    let r = app.config().plugins.0.get("updater")?.get("repo")?.as_str()?.trim().to_string();
    let ok = r.split('/').count() == 2
        && r.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
        && !r.contains("..");
    if ok { Some(r) } else { None }
}

/// Downloads with the curl that ships with Windows 10+ and macOS. HTTPS only. Returns the bytes, or writes them to `out`.
fn curl(url: &str, out: Option<&Path>, max_secs: u32) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://github.com/") {
        return Err("Only github.com downloads are allowed.".into());
    }
    let mut cmd = std::process::Command::new("curl");
    cmd.args(["-fsSL", "--proto", "=https", "--max-time", &max_secs.to_string(), "--max-filesize", "419430400"]);
    if let Some(o) = out {
        cmd.arg("-o").arg(o);
    }
    cmd.arg(url);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let res = cmd.output().map_err(|_| "Could not start the download (curl is missing).".to_string())?;
    if !res.status.success() {
        return Err("Could not reach GitHub.".into());
    }
    Ok(res.stdout)
}

/// latest.json from the newest GitHub release. None when offline, no release or no repo.
fn github_manifest(repo: &str) -> Option<serde_json::Value> {
    let bytes = curl(&format!("https://github.com/{}/releases/latest/download/latest.json", repo), None, 8).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn parse_ver(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.split(|c: char| !c.is_ascii_digit()).next().unwrap_or("").parse::<u64>().ok());
    Some((it.next()??, it.next()??, it.next()??))
}

fn update_pubkey(app: &AppHandle) -> String {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// minisign check of the installer bytes, as Tauri's updater does it.
#[cfg_attr(not(windows), allow(dead_code))]
fn verify_installer(data: &[u8], signature_b64: &str, pubkey_b64: &str) -> Result<(), String> {
    use base64::Engine;
    let b64 = |s: &str| -> Result<String, String> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(s.trim())
            .map_err(|_| "The signature or key is not valid.".to_string())?;
        String::from_utf8(raw).map_err(|_| "The signature or key is not text.".to_string())
    };
    let pk = minisign_verify::PublicKey::decode(&b64(pubkey_b64)?).map_err(|e| format!("The update key in this build is not valid: {e}"))?;
    let sig = minisign_verify::Signature::decode(&b64(signature_b64)?).map_err(|e| format!("The installer's signature is not valid: {e}"))?;
    pk.verify(data, &sig, true)
        .map_err(|_| "The installer's signature does not match the Leave Tracker update key. Nothing was installed.".to_string())
}

fn find_update(app: &AppHandle) -> Result<Option<FoundUpdate>, String> {
    if update_pubkey(app).is_empty() {
        return Ok(None); // updates are off in this build
    }
    // GitHub first (when the build names a repository); otherwise, or when GitHub cannot be reached, the board folder.
    let repo = update_repo(app);
    let mut from_github = false;
    let mut dir = PathBuf::new();
    let mut manifest = repo.as_deref().and_then(github_manifest);
    if manifest.is_some() {
        from_github = true;
    } else if let Ok(base) = shared_folder(app) {
        dir = base.join("_app");
        manifest = fs::read_to_string(dir.join("latest.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
    }
    let m = match manifest {
        Some(m) => m,
        None => return Ok(None),
    };
    let version = m.get("version").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let current = env!("CARGO_PKG_VERSION").to_string();
    match (parse_ver(&version), parse_ver(&current)) {
        (Some(n), Some(c)) if n > c => {}
        _ => return Ok(None),
    }
    let platform = if cfg!(windows) { "windows" } else { "macos" };
    let entry = match m.get(platform) {
        Some(e) => e,
        None => return Ok(None),
    };
    let file_name = entry.get("file").and_then(|v| v.as_str()).unwrap_or("");
    if file_name.is_empty() || file_name.contains('/') || file_name.contains('\\') || file_name.contains("..") {
        return Ok(None);
    }
    if !version.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')) {
        return Ok(None);
    }
    let version_tag = format!("v{}", version.trim_start_matches('v'));
    let url = if from_github {
        repo.as_ref().map(|r| format!("https://github.com/{}/releases/download/{}/{}", r, version_tag, file_name))
    } else {
        None
    };
    let file = dir.join(file_name);
    if url.is_none() && !file.is_file() {
        return Ok(None); // the installer has not finished syncing to this computer yet
    }
    let signature = entry.get("signature").and_then(|v| v.as_str()).unwrap_or("").to_string();
    Ok(Some(FoundUpdate {
        info: UpdateInfo {
            version,
            current,
            notes: m.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            can_install: (cfg!(windows) || cfg!(target_os = "macos")) && !signature.is_empty(),
        },
        file,
        url,
        signature,
    }))
}

#[tauri::command]
async fn check_update(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    Ok(find_update(&app)?.map(|u| u.info))
}

/// Mac: put the checked installer bytes in a private copy, mount it, copy the new app out, and start a small helper
/// that waits for this app to quit, swaps the app in place and opens it again. Any error leaves the old app untouched.
#[cfg(target_os = "macos")]
fn mac_install(data: &[u8]) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bundle = exe
        .ancestors()
        .find(|p| p.extension().map(|e| e == "app").unwrap_or(false))
        .ok_or("Leave Tracker is not running from an app, so it cannot replace itself.")?
        .to_path_buf();
    let parent = bundle.parent().ok_or("Could not find the folder Leave Tracker is in.")?;
    let probe = parent.join(".leave-tracker-write-test");
    fs::write(&probe, b"").map_err(|_| format!("{} is not writable for this user.", parent.display()))?;
    let _ = fs::remove_file(&probe);

    let tmp = std::env::temp_dir().join("LeaveTrackerUpdate");
    let mnt = tmp.join("mnt");
    let staged = tmp.join("Leave Tracker.app");
    let dmg = tmp.join("verified.dmg");
    let _ = Command::new("hdiutil").args(["detach", "-force"]).arg(&mnt).output(); // a leftover mount from an earlier try
    let _ = fs::remove_dir_all(&staged);
    fs::create_dir_all(&mnt).map_err(|e| format!("Could not prepare the update: {e}"))?;
    fs::write(&dmg, data).map_err(|e| format!("Could not prepare the update: {e}"))?;

    let attach = Command::new("hdiutil")
        .args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
        .arg(&mnt)
        .arg(&dmg)
        .output()
        .map_err(|e| format!("Could not open the installer: {e}"))?;
    if !attach.status.success() {
        return Err("Could not open the installer.".into());
    }
    let copied = (|| -> Result<(), String> {
        let src = fs::read_dir(&mnt)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .find(|p| p.extension().map(|e| e == "app").unwrap_or(false))
            .ok_or("The installer has no app in it.")?;
        let st = Command::new("ditto").arg(&src).arg(&staged).status().map_err(|e| e.to_string())?;
        if st.success() { Ok(()) } else { Err("Could not copy the new version.".into()) }
    })();
    let _ = Command::new("hdiutil").args(["detach", "-force"]).arg(&mnt).output();
    let _ = fs::remove_file(&dmg);
    copied?;

    // Paths go in as arguments ($1 = pid, $2 = app in use, $3 = new app), never into the script text.
    let script = r#"
while kill -0 "$1" 2>/dev/null; do sleep 0.3; done
old="$2.old"
rm -rf "$old"
if mv "$2" "$old" && ditto "$3" "$2"; then
  xattr -dr com.apple.quarantine "$2" 2>/dev/null
  rm -rf "$old"
else
  rm -rf "$2"; mv "$old" "$2"
fi
rm -rf "$3"
open "$2"
"#;
    Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .arg(std::process::id().to_string())
        .arg(&bundle)
        .arg(&staged)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start the update: {e}"))?;
    Ok(())
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<String, String> {
    let mut found = find_update(&app)?.ok_or_else(|| "There is no update to install.".to_string())?;
    if let Some(url) = found.url.clone() {
        let name = found.file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let tmp = std::env::temp_dir().join("LeaveTrackerUpdate");
        fs::create_dir_all(&tmp).map_err(|e| format!("Could not prepare the download: {}", e))?;
        let local = tmp.join(&name);
        let l2 = local.clone();
        tauri::async_runtime::spawn_blocking(move || curl(&url, Some(&l2), 600))
            .await
            .map_err(|_| "The download stopped.".to_string())??;
        found.file = local;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if found.signature.is_empty() {
            return Err("This update has no signature, so it was not installed.".into());
        }
        let data = fs::read(&found.file).map_err(|e| format!("Could not read the installer: {}", e))?;
        if data.len() > 400 * 1024 * 1024 {
            return Err("The installer is too large.".into());
        }
        verify_installer(&data, &found.signature, &update_pubkey(&app))?;
        // Run a copy made from the bytes that were just checked, not the file in the synced folder.
        let name = found.file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "update.exe".into());
        let tmp = std::env::temp_dir().join("LeaveTrackerUpdate");
        fs::create_dir_all(&tmp).map_err(|e| format!("Could not prepare the update: {}", e))?;
        let local = tmp.join(&name);
        fs::write(&local, &data).map_err(|e| format!("Could not prepare the update: {}", e))?;
        let q = |p: &Path| p.to_string_lossy().replace('\'', "''");
        let script = if name.to_lowercase().ends_with(".msi") {
            format!("Start-Process -FilePath 'msiexec.exe' -ArgumentList '/i','\"{}\"','/passive','/promptrestart','AUTOLAUNCHAPP=True'", q(&local))
        } else {
            format!("Start-Process -FilePath '{}' -ArgumentList '/UPDATE','/P','/R'", q(&local))
        };
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .map_err(|e| format!("The installer could not be started: {}", e))?;
        app.exit(0);
        return Ok("Installing the update. Leave Tracker will restart.".into());
    }
    #[cfg(not(windows))]
    {
        // Mac: a signed release is checked first (a file that does not match the update key is never used), then the
        // app replaces itself and restarts. If that is not possible (no write access, not running from an .app),
        // the installer is shown instead so the person can drag it in by hand.
        let mut note = String::new();
        if !found.signature.is_empty() {
            let data = fs::read(&found.file).map_err(|e| format!("Could not read the installer: {}", e))?;
            if data.len() > 400 * 1024 * 1024 {
                return Err("The installer is too large.".into());
            }
            verify_installer(&data, &found.signature, &update_pubkey(&app))?;
            #[cfg(target_os = "macos")]
            {
                match mac_install(&data) {
                    Ok(()) => {
                        app.exit(0);
                        return Ok("Installing the update. Leave Tracker will restart.".into());
                    }
                    Err(e) => note = format!("{e} "),
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("open").arg("-R").arg(&found.file).spawn();
        }
        Ok(format!("{note}The new version is in {}. Open it and drag Leave Tracker to Applications.", found.file.display()))
    }
}

// ---------------------------------------------------------------- window launch (360 Builder recipe)

/// macOS only: size the hidden window to the work area (screen minus menu bar and Dock).
/// macOS drops maximize() on a hidden window, and maximize() after show() animates.
#[cfg(target_os = "macos")]
fn fit_to_work_area(w: &tauri::WebviewWindow) -> bool {
    let mon = match w.current_monitor() {
        Ok(Some(m)) => Some(m),
        _ => w.primary_monitor().ok().flatten(),
    };
    match mon {
        Some(m) => {
            let wa = m.work_area();
            let _ = w.set_position(tauri::Position::Physical(wa.position));
            let _ = w.set_size(tauri::Size::Physical(wa.size));
            true
        }
        None => false,
    }
}

/// Show the window full size. Safe to call more than once.
fn reveal_main(w: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    {
        // Never maximize() after the fit on macOS: it toggles back to the small size.
        let fitted = fit_to_work_area(w);
        let _ = w.show();
        if !fitted {
            let _ = w.maximize();
        }
    }
    #[cfg(all(desktop, not(target_os = "macos")))]
    {
        let _ = w.show();
        let _ = w.maximize();
    }
    #[cfg(mobile)]
    {
        let _ = w.show();
    }
    let _ = w.set_focus();
}

/// Opens a web address in the default browser (the About dialog's website link). Only plain http(s) addresses.
#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    let ok_chars = url.chars().all(|c| c.is_ascii_alphanumeric() || ":/?=&._~%#@+-".contains(c));
    if !(url.starts_with("https://") || url.starts_with("http://")) || !ok_chars || url.len() > 300 {
        return Err("Not a web address".into());
    }
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(&url).spawn();
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("explorer.exe").arg(&url).spawn(); // no shell, so no command injection
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let r = std::process::Command::new("xdg-open").arg(&url).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// A cheap fingerprint of the board (names, sizes, modified times of team/leave files, conflicted copies included).
/// The page polls this every few seconds and only reads and merges the files when it changes.
#[tauri::command]
async fn board_stamp(app: AppHandle) -> Result<String, String> {
    let dir = shared_folder(&app)?;
    let rd = fs::read_dir(&dir).map_err(|e| format!("Could not read the shared folder: {}", e))?;
    let mut rows: Vec<String> = Vec::new();
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        if !(lower.starts_with("team") || lower.starts_with("leave_")) || !lower.ends_with(".json") {
            continue;
        }
        if let Ok(m) = ent.metadata() {
            let t = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
            rows.push(format!("{}:{}:{}", name, m.len(), t));
        }
    }
    rows.sort();
    Ok(rows.join("|"))
}

/// The app version shown in Help > About.
#[tauri::command]
fn app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Called by the page once its first screen is drawn.
#[tauri::command]
fn show_main(window: tauri::WebviewWindow) {
    reveal_main(&window);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            if let Some(w) = app.get_webview_window("main") {
                #[cfg(desktop)]
                let _ = w.set_title(&format!("Leave Tracker v{}", env!("CARGO_PKG_VERSION")));
                // Windows: maximize while still hidden, so it appears full size.
                #[cfg(all(desktop, not(target_os = "macos")))]
                {
                    let _ = w.maximize();
                }
                // Safety net: if the page never calls show_main, show the window after 3 s anyway.
                let w2 = w.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if !w2.is_visible().unwrap_or(false) {
                        reveal_main(&w2);
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_shared_folder,
            set_shared_folder,
            write_board_marker,
            find_board,
            read_docs,
            check_update,
            install_update,
            read_doc,
            write_doc,
            list_docs,
            read_draft,
            write_draft,
            clear_draft,
            get_user,
            pick_folder,
            show_main,
            app_version,
            board_stamp,
            open_external,
            license::verify_license,
            license::check_license,
            trial::check_trial
        ])
        .run(tauri::generate_context!())
        .expect("error while running Leave Tracker");
}

#[cfg(test)]
mod tests {
    use super::*;

    const PUB: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDMwRDA3MkU4MTEwNEY2RjUKUldUMTlnUVI2SExRTURGTXJUSk8rMmRrenNyMDR2a1BQeFZWaW00U3dpdnlMa3dZOWZ4dGIwQVQK";
    const SIG: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUMTlnUVI2SExRTUFEZUExRHNCNGZrQnNDamNER3RvTytidVpBajlYa2czVlAzV1VNd2d0TnR2ZW5DZSt3TDBMc1k4emx6bUdFWHk2ekEyVUNKUTl1Q2pvcjh3YW9BRXc0PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3MDU2NTExCWZpbGU6c2FtcGxlLmJpbgpndGFyejlWOHRYbHR5TFUrdkZQZHlhQUZrelVZKy85TUlpbXc1Tk5jczkzWjV3cWVvSkFsb0xRb0pqSjhvUW1OcUxGMGRrL1haNkVOZ25VWXM1cXNCUT09Cg==";

    #[test]
    fn installer_signature_is_checked() {
        assert!(verify_installer(b"leave-tracker-test", SIG, PUB).is_ok());
        assert!(verify_installer(b"leave-tracker-tesT", SIG, PUB).is_err(), "a changed file must be refused");
        assert!(verify_installer(b"leave-tracker-test", "bm90IGEgc2ln", PUB).is_err(), "garbage signature");
    }

    #[test]
    fn versions_compare() {
        assert!(parse_ver("0.2.0") > parse_ver("0.1.9"));
        assert!(parse_ver("v1.0.0") > parse_ver("0.99.99"));
        assert_eq!(parse_ver("1.2"), None);
    }

    #[test]
    fn only_board_files_are_valid_names() {
        for ok in ["team.json", "leave_emp-1-2.json", "presence_emp-1.json", "log_emp-1-2_2026-12.json"] {
            assert!(valid_doc_name(ok), "{ok}");
        }
        for bad in ["../team.json", "leave_.json", "leave_a/b.json", "log_x_2026-1.json", "log_x_20261-2.json", "notes.json", "leave_a.json.part", "log_.json", "log_x.json", "presence_a b.json"] {
            assert!(!valid_doc_name(bad), "{bad}");
        }
    }

    #[test]
    fn board_codes() {
        assert!(valid_code("LT-4F7A-92KD"));
        assert!(!valid_code("abc"));
        assert!(!valid_code("LT/../x1"));
    }
}

#[cfg(test)]
mod real_drive_tests {
    use super::*;

    /// Run by hand: cargo test real_drive -- --ignored --nocapture
    /// Makes a temporary board folder inside the first cloud drive found, finds it by its code, and removes it.
    #[test]
    #[ignore]
    fn real_drive_find_board() {
        let roots = sync_roots();
        println!("cloud roots found: {:#?}", roots);
        let root = roots.first().expect("no cloud drive folder on this computer").clone();
        let code = "LT-TEST-ZZ99";
        let dir = root.join(format!("LeaveTracker-TEST-{}", today()));
        fs::create_dir_all(&dir).unwrap();
        let json = serde_json::json!({ "app": "leave-tracker", "code": code, "name": "test" });
        write_atomic(&dir.join(MARKER), json.to_string().as_bytes()).unwrap();
        let t = std::time::Instant::now();
        let found = find_board_blocking(code.to_string());
        println!("search took {:?}, found {:?}", t.elapsed(), found);
        // the board files the app writes
        write_atomic(&dir.join("team.json"), b"{\"members\":{}}").unwrap();
        write_atomic(&dir.join("leave_emp-1-1.json"), b"{\"leaves\":{}}").unwrap();
        let back = fs::read_to_string(dir.join("leave_emp-1-1.json")).unwrap();
        assert_eq!(back, "{\"leaves\":{}}");
        let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        println!("files in the board folder: {:?}", leftovers);
        assert!(!leftovers.iter().any(|n| n.ends_with(".part")), "no .part file left behind");
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(found, vec![dir.clone()], "the board must be found exactly once");
        let t = std::time::Instant::now();
        let none = find_board_blocking(code.to_string());
        println!("full search with nothing to find took {:?}", t.elapsed());
        assert!(none.is_empty(), "removed board must not be found");
    }
}
