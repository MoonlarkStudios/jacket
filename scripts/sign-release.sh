#!/usr/bin/env bash
# Keep secrets out of Docker arguments, container configuration, logs and mounts.
set -euo pipefail
mode=${1:?Expected sign, verify or test}
if [[ $mode == sign ]]; then
  passphrase=${JACKET_SIGNING_PASSPHRASE:?Missing Jacket signing passphrase}
  subkey=${JACKET_SIGNING_SUBKEY:?Missing Jacket signing subkey}
fi
unset JACKET_SIGNING_PASSPHRASE JACKET_SIGNING_SUBKEY
runner=(docker run --rm --platform linux/amd64 --pull never --network none
  --read-only --log-driver none --cap-drop ALL --security-opt no-new-privileges
  --ulimit core=0 --user "$(id -u):$(id -g)"
  --tmpfs "/tmp:rw,nosuid,nodev,noexec,size=64m,mode=1777"
  -v "$PWD/scripts:/source/scripts:ro"
  -v "$PWD/apps/jacket/packaging:/source/apps/jacket/packaging:ro"
  -v "$PWD/apps/jacket/Cargo.toml:/source/apps/jacket/Cargo.toml:ro"
  -v "$PWD/crates:/source/crates:ro"
  -v "$PWD/Cargo.toml:/source/Cargo.toml:ro"
  -v "$PWD/Cargo.lock:/source/Cargo.lock:ro"
  -v "$PWD/CHANGELOG.md:/source/CHANGELOG.md:ro")
if [[ $mode == test ]]; then
  exec "${runner[@]}" jacket-release-signer python3 -B /source/scripts/test_release_signing.py -v
fi
assets="$PWD/target/linux-installers/assets"
[[ -d $assets ]]
args=(--output /release --tag "${2:?Expected tag}" --commit "${3:?Expected commit}")
case "${4:?Expected installers, linux, macos or macos-zip}" in
  installers) if [[ $mode == verify ]]; then args+=(--check-rpm); fi ;;
  linux|macos|macos-zip) args+=(--portable "$4") ;;
  *) exit 2 ;;
esac
tool=(jacket-release-signer python3 -B /source/scripts/native_installers.py)
case "$mode" in
  sign)
    printf '%s\n%s\n' "$passphrase" "$subkey" |
      "${runner[@]}" -i -v "$assets:/release/assets" "${tool[@]}" sign "${args[@]}"
    ;;
  verify)
    "${runner[@]}" -v "$assets:/release/assets:ro" "${tool[@]}" verify --signed "${args[@]}"
    ;;
  *) exit 2 ;;
esac
