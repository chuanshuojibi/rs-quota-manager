#!/usr/bin/env bash
# Build, package and verify the quota-manager plugin for x86_64-unknown-linux-gnu.
# Mirrors rs-reauth-manager's release flow, minus its bundled Python runtime.
set -euo pipefail

version=$(python3 -c 'import json; print(json.load(open("plugin.json"))["version"])')
sdk_revision=$(python3 -c 'import tomllib; print(tomllib.load(open("backend/Cargo.toml", "rb"))["dependencies"]["gateway-plugin-sdk"]["rev"])')

rustup toolchain install 1.99.1 --profile minimal --target x86_64-unknown-linux-gnu
python3 -m pip install ziglang==0.15.2
if ! command -v cargo-zigbuild >/dev/null; then
  cargo +1.99.1 install cargo-zigbuild --locked
fi

pnpm --dir frontend install --frozen-lockfile
pnpm --dir frontend build

cargo +1.99.1 zigbuild --manifest-path backend/Cargo.toml --release --locked --target x86_64-unknown-linux-gnu.2.28

git init -q .cache/cpr
git -C .cache/cpr remote add origin https://github.com/zyycn/codex-proxy-rs.git
git -C .cache/cpr fetch -q --depth 1 origin "$sdk_revision"
git -C .cache/cpr checkout -q --detach FETCH_HEAD
CARGO_TARGET_DIR="$PWD/.cache/cpr-target" cargo +1.99.1 build \
  --manifest-path .cache/cpr/backend/Cargo.toml -p codex-proxy-plugin-cli --release --locked
.cache/cpr-target/release/cpr-plugin package --manifest plugin.json \
  --binary backend/target/x86_64-unknown-linux-gnu/release/quota-manager \
  --target x86_64-unknown-linux-gnu --resource-map web=frontend/dist --output-dir dist

package="dist/personal.quota-manager-$version-x86_64-unknown-linux-gnu.tar.gz"
test -f "$package"
if [[ ! -f "$package.sha256" ]]; then
  (cd dist && sha256sum "$(basename "$package")" > "$(basename "$package").sha256")
fi
python3 - "$package" <<'PY'
import hashlib, json, sys, tarfile
path = sys.argv[1]
digest = hashlib.file_digest(open(path, "rb"), "sha256").hexdigest()
assert open(path + ".sha256").read().split()[0] == digest, "sha256 file mismatch"
with tarfile.open(path) as archive:
    names = archive.getnames()
    manifest = json.load(archive.extractfile("plugin.json"))
    assert "bin/quota-manager" in names, names
    assert archive.extractfile("bin/quota-manager").read(4) == b"\x7fELF", "binary is not ELF"
print(json.dumps({"pluginId": "personal.quota-manager", "version": manifest["version"], "sha256": digest}))
PY

mkdir -p .cache
printf 'Adapted to codex-proxy-rs %s.\n' "${UPSTREAM_VERSION:-unknown}" > .cache/release-notes.md
