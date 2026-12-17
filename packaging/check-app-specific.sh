#!/usr/bin/env bash
# App-specific package assertions retained alongside shared packaging lint.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

bash packaging/linux/apprun-test.sh
bash packaging/linux/nightly-arch-tar-test.sh

# The FreeBSD package layout, with stub binaries standing in for the build; the layout is the real
# one: RFC-0018 rule 1.9 puts loopcraft-cli's man pages and its bash, zsh and fish completions in it.
target="$(mktemp -d)"
trap 'rm -rf "$target"' EXIT
CARGO_TARGET_DIR="$target" bash packaging/freebsd/package.sh --dry-run
listing="$(tar -tzf "$target"/freebsd-package/loopcraft-*-freebsd-x86_64.tar.gz)"
for f in man/man1/loopcraft-cli.1 share/bash-completion/completions/loopcraft-cli \
  share/zsh/site-functions/_loopcraft-cli share/fish/vendor_completions.d/loopcraft-cli.fish; do
  grep -q "/$f$" <<<"$listing" || { echo "error: $f is missing from the FreeBSD package" >&2; exit 1; }
done

python3 - <<'PYEOF'
import yaml
manifests = []
for name in ("ai.storyteller.loopcraft.yml", "ai.storyteller.loopcraft.bundle.yml"):
    with open("packaging/linux/flatpak/" + name) as source:
        manifest = yaml.safe_load(source)
    assert manifest["id"] == "ai.storyteller.loopcraft" and manifest["command"] == "loopcraft", name
    manifests.append(manifest)
for key in ("runtime", "runtime-version", "sdk", "finish-args"):
    assert manifests[0][key] == manifests[1][key], f"Flatpak manifests disagree on {key}"
print("LoopCraft package identity ok")
PYEOF
