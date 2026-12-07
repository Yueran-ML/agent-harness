#!/usr/bin/env bash
# The database of Lensfun for the packaging of the desktop (.github/workflows/desktop.yml), set up
# for the steps that follow through GITHUB_ENV: COLUMBINA_LENSFUN_DB names a checkout of
# github.com/lensfun/lensfun at the commit below, whose data/db/*.xml the package brings beside the
# engine, with the licence of the database (docs/cc-by-sa-3.0.txt) and the commit in its notices
# (desktop/electron/engine-bundle.mjs, desktop/scripts/engine-notices.mjs).
#
# Only that commit is fetched, and the checkout is used only if its HEAD is that commit. Line endings
# are kept as they are in the repository, on Windows too. Nothing of it is kept in this repository.
#
# On every system of the runners: Windows (Git Bash) and macOS.
set -euo pipefail

commit=37238fcef563196fb798f6151cb9023968b26c40
url="${COLUMBINA_LENSFUN_URL:-https://github.com/lensfun/lensfun.git}"
root="$RUNNER_TEMP/lensfun"

# A path as the system has it: on Windows D:\a\_temp\lensfun, not /d/a/_temp/lensfun.
native() {
  if [ "$RUNNER_OS" = Windows ]; then cygpath -w "$1"; else printf '%s\n' "$1"; fi
}

rm -rf "$root"
git -c init.defaultBranch=main init --quiet "$root"
git -C "$root" config core.autocrlf false
git -C "$root" remote add origin "$url"
for attempt in 1 2 3; do
  if git -C "$root" fetch --quiet --depth 1 origin "$commit"; then
    break
  fi
  if [ "$attempt" = 3 ]; then
    echo "::error::the commit $commit of Lensfun could not be fetched from $url"
    exit 1
  fi
  sleep 30
done
git -C "$root" -c advice.detachedHead=false checkout --quiet FETCH_HEAD

head="$(git -C "$root" rev-parse HEAD)"
if [ "$head" != "$commit" ]; then
  echo "::error::the checkout of Lensfun is at $head, not at $commit"
  exit 1
fi
if [ ! -f "$root/docs/cc-by-sa-3.0.txt" ] || ! ls "$root"/data/db/*.xml > /dev/null 2>&1; then
  echo "::error::the checkout of Lensfun at $commit has no data/db/*.xml or no docs/cc-by-sa-3.0.txt"
  exit 1
fi

echo "COLUMBINA_LENSFUN_DB=$(native "$root")" >> "$GITHUB_ENV"
echo "Lensfun $commit: $(ls "$root"/data/db/*.xml | wc -l | tr -d ' ') files of its database"
