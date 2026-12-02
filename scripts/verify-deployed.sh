#!/usr/bin/env bash
# Rebuilds the three contracts from this repository and checks that each binary
# is, bit for bit, the one deployed on Stellar mainnet.
#
#   scripts/verify-deployed.sh             rebuild and compare with the recorded hashes
#   scripts/verify-deployed.sh --onchain   also read the hashes from mainnet
#
# A contract binary embeds the versions of the tools that built it, so the
# toolchain is pinned: see docs/REPRODUCIBLE-BUILDS.md.

set -euo pipefail

TOOLCHAIN="1.95.0"
CLI_VERSION="26.0.0"
RPC_URL="${STELLAR_RPC_URL:-https://mainnet.sorobanrpc.com}"
PASSPHRASE="Public Global Stellar Network ; September 2015"

# contract | wasm file | deployed wasm hash | mainnet contract id
CONTRACTS=(
  "token|rwa_token.wasm|191a9dcfc76dd609c1e086103756aa79abf9b1ebc02744d4fcb4cc3aa26eb574|CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O"
  "distributor|distributor.wasm|2b1b00bf60620c54ff0b068a883471a1fb5b1e8be5527c0bd7f68885683b0fc9|CD5G6SFEJZOIADCGKFNZ3HPX3RCHHUVBQLJG3XRMGE3ENNTGWKEDSYJE"
  "sale|tres_sale.wasm|1cfa6745881012285b11bbc9f246c4752d4db22ae3fcf12c488fef625b993124|CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45"
)

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ONCHAIN=false
[[ "${1:-}" == "--onchain" ]] && ONCHAIN=true

installed_cli="$(stellar --version | awk 'NR==1 {print $2}')"
if [[ "$installed_cli" != "$CLI_VERSION" ]]; then
  echo "stellar-cli $CLI_VERSION is required, found $installed_cli: the CLI version is written into the binary." >&2
  exit 1
fi

rustup toolchain install "$TOOLCHAIN" --profile minimal --target wasm32v1-none >/dev/null
export RUSTUP_TOOLCHAIN="$TOOLCHAIN"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# Quiet on success; the full build log on failure.
build() {
  stellar contract build "$@" >"$WORK/build.log" 2>&1 || {
    cat "$WORK/build.log" >&2
    exit 1
  }
}

echo "Building the token and the distributor from this workspace…"
(cd "$ROOT" && CARGO_TARGET_DIR="$WORK/target" build)

# The sale was built in its own workspace, with an earlier soroban-sdk: rebuild
# it there, from the source in contracts/sale and the lock file of that time.
echo "Building the sale in its original workspace…"
mkdir -p "$WORK/sale/contracts"
cp "$ROOT/reproduce/sale-v2/Cargo.toml" "$ROOT/reproduce/sale-v2/Cargo.lock" "$WORK/sale/"
cp -r "$ROOT/contracts/sale" "$WORK/sale/contracts/sale"
(cd "$WORK/sale" && CARGO_TARGET_DIR="$WORK/target-sale" build --locked)

status=0
printf '\n%-12s %-66s %s\n' "contract" "sha256 of the rebuilt binary" "result"
for entry in "${CONTRACTS[@]}"; do
  IFS='|' read -r name file expected id <<<"$entry"
  dir="$WORK/target"
  [[ "$name" == "sale" ]] && dir="$WORK/target-sale"
  built="$(sha256sum "$dir/wasm32v1-none/release/$file" | cut -d' ' -f1)"
  result="matches the deployed hash"
  if [[ "$built" != "$expected" ]]; then
    result="DIFFERS from the deployed hash $expected"
    status=1
  fi
  if $ONCHAIN; then
    stellar contract fetch --id "$id" --rpc-url "$RPC_URL" --network-passphrase "$PASSPHRASE" \
      --out-file "$WORK/$name.onchain.wasm" >/dev/null
    onchain="$(sha256sum "$WORK/$name.onchain.wasm" | cut -d' ' -f1)"
    if [[ "$onchain" == "$built" ]]; then
      result="$result, read from mainnet"
    else
      result="$result; mainnet has $onchain"
      status=1
    fi
  fi
  printf '%-12s %-66s %s\n' "$name" "$built" "$result"
done

exit $status
