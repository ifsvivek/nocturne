#!/usr/bin/env bash
# Run builds and tests on the build server instead of this machine.
#   scripts/remote-ci.sh                      the full gate (scripts/ci-checks.sh)
#   scripts/remote-ci.sh cargo test -p nocturne-local --locked
#   scripts/remote-ci.sh --pull <path-in-tree> <local-dir>     fetch files (screenshots, build output) back
# The working tree is copied to ~/nocturne-ci/<dir name>/ on the server (rsync; target/, dist/, keys/ and node_modules are never sent) and the
# command runs there with its own cargo target (~/nocturne-ci/target-<dir name>: a target shared between differing trees mixed up old and new
# builds of the same crate, which broke doc tests). NOCTURNE_REMOTE overrides the host (default user@server2, key login).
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
# The git history is never copied (it is large and a worktree's `.git` points into this machine): the server clones its own mirror of the
# public repository and commits the working tree on top, so the history part of the secret scan still sees every pushed commit.
excl+=(--exclude=/.git)
# No -t: a file that changed gets the time of the transfer, so cargo never trusts a build older than the change (the shared target
# directory otherwise served stale crates); --checksum sends only files whose content differs.
rsync -rlpz --checksum --delete -e "ssh ${ssh_opts[*]}" "${excl[@]}" "$here/" "$REMOTE:$dest/"

cmd=${*:-scripts/ci-checks.sh}
ssh "${ssh_opts[@]}" "$REMOTE" 'bash -s' <<EOF
set -euo pipefail
cd "\$HOME/$dest"
export CARGO_TARGET_DIR="\$HOME/nocturne-ci/target-$name" CARGO_TERM_COLOR=never NOCTURNE_SKIP_LIVE_PLAYERS=1
export PATH="\$HOME/.cargo/bin:\$(ls -d \$HOME/.local/share/fnm/node-versions/*/installation/bin 2>/dev/null | tail -1):\$PATH"
mirror="\$HOME/nocturne-ci/mirror.git"
if [ -d "\$mirror" ]; then git -C "\$mirror" fetch -q --prune --tags origin '+refs/heads/*:refs/heads/*' || true
else git clone -q --mirror https://github.com/ifsvivek/nocturne.git "\$mirror"; fi
rm -rf .git; git clone -q --no-checkout "\$mirror" .nocturne-clone && mv .nocturne-clone/.git .git && rmdir .nocturne-clone
git add -A; git -c user.name=ci -c user.email=ci@localhost commit -qm snapshot --allow-empty
$cmd
EOF
