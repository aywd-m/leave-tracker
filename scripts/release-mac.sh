#!/usr/bin/env bash
# One command for a Mac release: raise version -> build signed dmg -> publish to GitHub -> check it is live.
#   npm run release:mac -- patch "What changed"      (patch | minor | major | 0.2.0 | same)
set -euo pipefail

REPO="aywd-m/leave-tracker-updates"
KEY="$HOME/.tauri/leavetracker-update.key"
cd "$(dirname "$0")/.."

BUMP="${1:-}"
NOTES="${2:-}"
[ -n "$BUMP" ] && [ -n "$NOTES" ] || { echo 'Usage: npm run release:mac -- <patch|minor|major|x.y.z> "What changed"'; exit 1; }

# Checks before anything changes
command -v gh >/dev/null || { echo "gh (GitHub CLI) is not installed."; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "Not logged in to GitHub. Run: gh auth login"; exit 1; }
gh repo view "$REPO" >/dev/null 2>&1 || { echo "Cannot see $REPO on GitHub."; exit 1; }
[ -f "$KEY" ] || { echo "Update key missing: $KEY"; exit 1; }

# "same" = do not raise the version (use it when Windows already published this version and the Mac adds its installer)
[ "$BUMP" = "same" ] || node scripts/bump-version.mjs "$BUMP"
VERSION=$(node -p "require('./src-tauri/tauri.conf.json').version")
TAG="v$VERSION"

# If this version already has a release (e.g. from Windows), keep its latest.json so the Windows entry is not lost.
rm -rf release-upload && mkdir -p release-upload
EXISTS=0
if gh release view "$TAG" --repo "$REPO" >/dev/null 2>&1; then
  EXISTS=1
  [ "$BUMP" = "same" ] || { echo "Release $TAG already exists. Use: npm run release:mac -- same \"notes\" to add the Mac installer to it."; exit 1; }
  gh release download "$TAG" --repo "$REPO" --pattern latest.json --dir release-upload --clobber
fi

npm run build -- --bundles dmg
node scripts/publish-update.mjs --github --notes "$NOTES"

FILES=("release-upload/Leave-Tracker_${VERSION}_aarch64.dmg" "release-upload/latest.json")
if [ "$EXISTS" = 1 ]; then
  gh release upload "$TAG" "${FILES[@]}" --repo "$REPO" --clobber
else
  gh release create "$TAG" "${FILES[@]}" --repo "$REPO" --title "Leave Tracker $VERSION" --notes "$NOTES" --latest
fi

# GitHub's "latest" link can lag a few minutes; the release itself is already live.
for i in 1 2 3 4 5 6; do
  live=$(curl -sL "https://github.com/$REPO/releases/latest/download/latest.json" | node -pe "try{JSON.parse(require('fs').readFileSync(0,'utf8')).version}catch(e){''}")
  [ "$live" = "$VERSION" ] && { echo "Live: Leave Tracker $VERSION is the latest release."; exit 0; }
  sleep 10
done
echo "Published $TAG. The public 'latest' link still shows ${live:-nothing}; GitHub caches it, check again in a few minutes."
