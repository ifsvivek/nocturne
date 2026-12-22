#!/usr/bin/env bash
# Run builds and tests on the build server instead of this machine.
#   scripts/remote-ci.sh                      the full gate (scripts/ci-checks.sh)
#   scripts/remote-ci.sh cargo test -p nocturne-local --locked
#   scripts/remote-ci.sh --pull <path-in-tree> <local-dir>     fetch files (screenshots, build output) back
# The working tree is copied to ~/nocturne-ci/<dir name>/ on the server (rsync; target/, dist/, keys/ and node_modules are never sent) and the
# command runs there with one shared cargo target. NOCTURNE_REMOTE overrides the host (default user@server2, key login).
set -euo pipefail
REMOTE=${NOCTURNE_REMOTE:-user@server2}
here=$(cd "$(dirname "$0")/.." && pwd)
name=$(basename "$here")
dest=nocturne-ci/$name
ssh_opts=(-o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=30)

if [ "${1:-}" = --pull ]; then
  [ $# -eq 3 ] || { echo "usage: $0 --pull <path-in-tree> <local-dir>" >&2; exit 2; }
  mkdir -p "$3"
  exec rsync -az -e "ssh ${ssh_opts[*]}" "$REMOTE:$dest/$2" "$3/"
fi

ssh "${ssh_opts[@]}" "$REMOTE" "mkdir -p $dest"
excl=(--exclude=/target --exclude=/dist --exclude=/keys --exclude=node_modules --exclude=/.claude --exclude=/website/build --exclude=/website/.svelte-kit --exclude=/website/static/repo)
# A git worktree has a `.git` file pointing into this machine's repository; the server gets a throwaway snapshot repository instead.
if [ -f "$here/.git" ]; then excl+=(--exclude=/.git); fi
rsync -az --delete -e "ssh ${ssh_opts[*]}" "${excl[@]}" "$here/" "$REMOTE:$dest/"

cmd=${*:-scripts/ci-checks.sh}
ssh "${ssh_opts[@]}" "$REMOTE" 'bash -s' <<EOF
set -euo pipefail
cd "\$HOME/$dest"
export CARGO_TARGET_DIR="\$HOME/nocturne-ci/target" CARGO_TERM_COLOR=never
export PATH="\$HOME/.cargo/bin:\$(ls -d \$HOME/.local/share/fnm/node-versions/*/installation/bin 2>/dev/null | tail -1):\$PATH"
if [ ! -d .git ] || [ -f .git/NOCTURNE_SNAPSHOT ]; then
  rm -rf .git; git init -q; touch .git/NOCTURNE_SNAPSHOT
  git add -A; git -c user.name=ci -c user.email=ci@localhost commit -qm snapshot
fi
$cmd
EOF
