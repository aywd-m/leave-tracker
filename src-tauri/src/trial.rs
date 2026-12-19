use serde::Serialize;
use std::{fs, path::PathBuf, time::{SystemTime, UNIX_EPOCH}};
use tauri::{AppHandle, Manager};

const TRIAL_DAYS: i64 = 14;

#[derive(Serialize)]
pub struct TrialStatus { pub active: bool, pub days_left: i64 }

// The start date is kept in three places; the earliest one counts, so removing one file does not restart the trial.
fn stamp_paths(app: &AppHandle) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(d) = app.path().app_config_dir() { let _ = fs::create_dir_all(&d); v.push(d.join("trial.stamp")); }
    if let Ok(d) = app.path().app_local_data_dir() { let _ = fs::create_dir_all(&d); v.push(d.join(".lt-cache")); }
    if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) { v.push(PathBuf::from(h).join(".kz-lt")); }
    v
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[tauri::command]
pub fn check_trial(app: AppHandle) -> TrialStatus {
    let paths = stamp_paths(&app);
    if paths.is_empty() {
        return TrialStatus { active: true, days_left: TRIAL_DAYS }; // infra fallback, never crash
    }
    let found: Vec<i64> = paths.iter().filter_map(|p| fs::read_to_string(p).ok().and_then(|s| s.trim().parse::<i64>().ok())).collect();
    // First run: write the start stamp. Later runs: the earliest stamp wins and is copied to any place that lost it.
    let start = found.iter().copied().min().unwrap_or_else(now_secs);
    for p in &paths {
        if !fs::read_to_string(p).ok().and_then(|s| s.trim().parse::<i64>().ok()).map_or(false, |v| v == start) {
            let _ = fs::write(p, start.to_string());
        }
    }
    let elapsed = (now_secs() - start).max(0); // a clock set back does not give extra days
    let days_left = (TRIAL_DAYS - elapsed / 86_400).max(0);
    TrialStatus { active: days_left > 0, days_left }
}

// ADDED for the Rust-side gate: true while the trial is still running.
pub fn trial_active(app: &AppHandle) -> bool {
    check_trial(app.clone()).active
}
