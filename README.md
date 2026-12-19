# Leave Tracker

A team leave board for Kidzink. Tauri 2 (Rust), Windows and macOS. Each person has their own copy of the app; the data lives in one shared OneDrive or Google Drive folder.

## Folder layout (same as Smart Dashboard / 360 Builder)

```
package.json                 Tauri CLI + Tailwind CLI (build tools only)
src/index.html               the whole app (UI, sign-in, sync, history, presence, updates)
src/app.css                  Tailwind compiled at build time (npm run css; do not edit)
src/fonts/                   Manrope, bundled (OFL licence): no internet needed
styles/tailwind.css          Tailwind source + Manrope @font-face
src-tauri/src/lib.rs         board folder, board code search, files, draft, update check, window launch
src-tauri/tauri*.conf.json   app + signing settings (copied from Smart Dashboard / k.PDF)
scripts/publish-update.mjs   puts a new version in the board folder for everyone
BIM_Leave Tracker.html       the original single-file version (reference only)
```

## Build and run

```bash
npm install          # once
npm run dev          # while you work on it
npm run build        # finished app: .app/.dmg on macOS, .exe/.msi on Windows
```

- Windows without the signing certificate: `npm run build -- --config src-tauri/tauri.unsigned.conf.json`
- macOS is ad-hoc signed: on another Mac, right-click > Open the first time.
- Never change `identifier` (`com.kidzink.leavetracker`): it moves each user's settings.

## How the team uses it

**One-time, admin:**
1. Make a folder inside OneDrive or Google Drive (near the top: the app looks 3 folders deep) and share it with the team (edit access). Ask Kidzink IT for the sharing.
2. Open Leave Tracker > **Create a new board (admin)** > choose that folder. The app writes `leave-tracker-board.json` and shows the **board code** (`LT-XXXX-XXXX`). Header > **Invite** shows it again.
3. Set up the team (your name + PIN), then **+ Add Member** for everyone.

**Each user:**
1. Sync the shared folder to their computer (OneDrive: open the shared link > *Add shortcut to My files*; Google Drive: it appears under *Shared drives*). Best: set it to *Always keep on this device* / *Available offline*.
2. Install Leave Tracker, **Join your team board**, paste the code. The app finds the folder by itself (and again if it moves). A link cannot be used: a link is a web address and the app reads the synced copy.
3. Pick their name (pre-selected from the computer's user name), enter the PIN. New members start with `0000` and must choose their own (4-8 digits). 5 wrong tries = 60 s wait.

## What lives where

| What | Where |
|---|---|
| Members, roles, PIN hashes | `team.json` in the board folder |
| Each person's leave and notes | `leave_<id>.json` (one file per person: nobody overwrites anyone) |
| Change history | `log_<id>_<YYYY-MM>.json`, written only by that person |
| "Active recently" | `presence_<id>.json`, refreshed once a minute while the window is in use |
| Daily backups (30 days) | `_backups/<date>/` |
| App updates | `_app/` (installers + `latest.json`) |
| Which folder, and its board code | the user's own computer (app settings) |
| Unsaved edits (draft) | `%APPDATA%\Leave Tracker\draft.json` (Mac: `~/Library/Application Support/Leave Tracker/`) |

Edits stay on the computer until **Save** (Ctrl/Cmd S). Other people's saves arrive in seconds to a minute or two, depending on OneDrive / Google Drive: both work the same way for the app, because it only reads and writes local files. Save merges day by day.

## Admin

- **Admin / Member view** (next to your name in the header): switch to see the board exactly as a member sees it, then back.
- **History** (admin view): every Save is recorded with who, which row, which day, and before > after. Filter by person or search; **Restore** puts a previous value back (then Save).
- Admin is a tick box on the member, so the admin can be renamed. The board always keeps at least one admin. Admins reset a PIN to `0000`, link a computer user name, add and remove members.
- Green dot beside a name = active in the last 3 minutes.

## Updates from GitHub (public repo)

Set the repository once in `src-tauri/tauri.conf.json` > `plugins.updater` as `"repo": "owner/name"`, then rebuild. Each release:
1. Raise `version`, build (see below), then `node scripts/publish-update.mjs --github --notes "What changed"`. It fills `release-upload/` and prints the `gh release create v<version> ...` command: run it. The tag must be `v<version>` and `latest.json` must be one of the release files.
2. On start, before the sign-in screen, every copy checks `github.com/<repo>/releases/latest`. A newer version shows "Update required" and nothing else works until it is installed. The installer is signed: the app checks it against the update key before running it.
3. No repo set, or GitHub unreachable: the app falls back to the board folder `_app/` (below), and never blocks when offline.
Keep the repo to installers only. Never commit the update key or any board data.

## Updates from the board folder (fallback)

The installer is signed with the update key; the app checks the signature against the public key in `tauri.conf.json` before it runs anything, so a file placed in the folder by anyone else is refused.

Windows (PowerShell, in the project folder):
```
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content "$HOME\.tauri\leavetracker-update.key" -Raw
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""        # the key's password; empty if none
npm run build -- --bundles nsis --config src-tauri/tauri.updater.conf.json
node scripts/publish-update.mjs --board "<your board folder>" --notes "What changed"
```
Mac: `npm run build -- --bundles dmg`, then the same `publish-update.mjs` line (it merges with the Windows files of the same version).

Raise `version` in `src-tauri/tauri.conf.json` first. Users see **Update x.y.z** at the bottom left; on Windows it installs and restarts; on Mac it shows the new `.dmg` to drag into Applications.

**The key:** `~/.tauri/leavetracker-update.key` (and `.pub`, whose text is in `tauri.conf.json`). It was made with an empty password. Before the first release you can replace it with a password-protected one: `npx tauri signer generate -w ~/.tauri/leavetracker-update.key -f`, copy the new `.pub` text into `plugins.updater.pubkey`, and rebuild. After copies are installed, changing the key means everyone must reinstall by hand. Back the key up privately, not in the project and not in the shared folder.

## If OneDrive (or Google Drive) is down

- **The cloud service is down, but the synced folder is still on the computer:** nothing changes for the user. The app reads and writes the local folder; the sync client uploads later. Conflicted copies (`team (1).json`) are flagged in the bar.
- **The folder is not reachable** (signed out of OneDrive, folder moved, drive unmounted): the bar shows an amber message and the board is read-only. Unsaved changes stay in the local draft and are not lost. Fix the sign-in, or **Choose folder**.
- **Need to keep working while it is down (admin):** copy the whole board folder (all `team.json`, `leave_*.json` and `leave-tracker-board.json`) to a shared network folder or a USB stick, and have everyone press **Choose folder** and pick that copy (the board code matches, so the app accepts it). When OneDrive is back, copy the newer files back, or use **File > Export JSON backup** from the working copy and import it into the original.
- **Google Drive for desktop** works like any synced folder. Use "Mirror files" for the board folder, not "Stream files", so the files exist on disk when the app reads them.

## Limits to know

- Everyone with write access to the board folder can edit its files directly, so the PIN is not strong security, and the history log can be edited by whoever can write the folder. It makes changes accountable; it is not tamper-proof. Folder permissions (Kidzink IT) are the real control.
- Sync delay and "active recently" instead of live cursors are the cost of using OneDrive / Google Drive. A small server (Supabase) would give instant updates later; only `readDoc` / `writeDoc` / `listNames` and the matching Rust commands would change.
- Tested here: Mac build, a real OneDrive folder (board found in 0.1 s, files written cleanly), page logic with 40+ simulated checks. **Not tested yet:** Google Drive for desktop, the Windows build and the Windows installer path of the updater, and OneDrive delay between two computers.
- iPad: not started. The Rust code is mobile-ready; an iPad cannot read a synced folder the same way, so it would need the server option.
