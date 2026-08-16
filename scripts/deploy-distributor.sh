#!/usr/bin/env bash
#
# Deploy the revenue distributor — ONE global contract per network, serving
# every tokenized asset (cycles are keyed by token + cycle id).
#
#   ./deploy-distributor.sh <network>          (testnet | mainnet)
#
# Reads the secrets from the environment (or scripts/.env, gitignored):
#
#   ADMIN_PUBLIC / ADMIN_SECRET   operator: creates cycles (deposits the USDC),
#                                 pushes payout batches, sweeps expired cycles
#   PAY_ASSET                     payment asset as CODE:ISSUER (USDC), whose
#                                 SAC id is resolved on the target network
#
# What it does:
#   1. build the wasm
#   2. preflight the admin account on the target network
#   3. upload the wasm (skipped when already installed)
#   4. deploy the instance with (admin, pay_sac)
#   5. print the env line for the tokeshare config
#
# Flags:  DRY_RUN=1 (print, execute nothing)   SKIP_CONFIRM=1 (no prompt)

source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

[[ $# -eq 1 ]] || die "usage: $0 <network>   (testnet | mainnet)"
NETWORK="$1"
SLUG="distributor" # for resolve_network's error message only
resolve_network

require_env ADMIN_PUBLIC ADMIN_SECRET PAY_ASSET
[[ "$PAY_ASSET" == *:* ]] || die "PAY_ASSET must be CODE:ISSUER (a classic asset such as USDC)"

WASM_PATH="$STELLAR_DIR/target/wasm32v1-none/release/distributor.wasm"
mapfile -t NET < <(net_args)

cat >&2 <<EOF

================ Distributor deployment ================
  Network            : $NETWORK
  Network passphrase : $NETWORK_PASSPHRASE
  RPC URL            : $RPC_URL
  Admin (operator)   : $ADMIN_PUBLIC
  Payment asset      : $PAY_ASSET
  Wasm               : $WASM_PATH
  DRY_RUN            : ${DRY_RUN:-0}
========================================================

EOF

# ---- 1. build --------------------------------------------------------------
echo ">> [1/5] Building the wasm" >&2
run stellar contract build --manifest-path "$STELLAR_DIR/Cargo.toml"
[[ "${DRY_RUN:-0}" == "1" || -f "$WASM_PATH" ]] || die "wasm not found at $WASM_PATH"

# ---- 2. preflight ----------------------------------------------------------
echo ">> [2/5] Checking the admin account on $NETWORK" >&2
NEEDED="${MIN_DEPLOY_XLM:-}"
if [[ -z "$NEEDED" && "${DRY_RUN:-0}" != "1" ]]; then
  if wasm_is_installed; then
    NEEDED=5
    printf '   %-12s already on %s — upload not needed, %s XLM suffices\n' "wasm" "$NETWORK" "$NEEDED" >&2
  else
    UPLOAD_XLM="$(estimate_upload_xlm "$ADMIN_PUBLIC" || true)"
    if [[ -n "$UPLOAD_XLM" ]]; then
      NEEDED="$(python3 -c "print(f'{float('$UPLOAD_XLM') * 1.35 + 2:.2f}')")"
      printf '   %-12s %s XLM (simulated) -> %s XLM needed with margin\n' "upload" "$UPLOAD_XLM" "$NEEDED" >&2
    else
      echo "   warning: could not simulate the upload fee — skipping the balance check" >&2
    fi
  fi
fi
preflight_account "admin" "$ADMIN_PUBLIC" "${NEEDED:-0}"

# ---- 3. resolve the payment SAC --------------------------------------------
# The SAC id of a classic asset is deterministic per network; `contract id
# asset` computes it without deploying anything. The SAC itself must already be
# deployed (USDC's is, on both networks).
echo ">> [3/5] Resolving the $PAY_ASSET SAC id" >&2
PAY_SAC_ID=$(capture stellar contract id asset --asset "$PAY_ASSET" "${NET[@]}")
echo "   pay SAC: $PAY_SAC_ID" >&2

confirm "Deploy the distributor on $NETWORK?"

# ---- 4. upload + deploy ----------------------------------------------------
echo ">> [4/5] Uploading the wasm" >&2
if [[ "${DRY_RUN:-0}" != "1" ]] && wasm_is_installed; then
  WASM_HASH="$(wasm_hash)"
  echo "   already installed on $NETWORK ($WASM_HASH) — skipping the upload" >&2
else
  WASM_HASH=$(capture stellar contract upload \
    --wasm "$WASM_PATH" --source-account "$ADMIN_SECRET" "${NET[@]}")
fi

echo ">> [5/5] Deploying the distributor instance" >&2
DISTRIBUTOR_ID=$(capture stellar contract deploy \
  --wasm-hash "$WASM_HASH" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
  --admin "$ADMIN_PUBLIC" \
  --pay_sac "$PAY_SAC_ID")

NET_UPPER=$([[ "$IS_MAINNET" == "1" ]] && echo MAINNET || echo TESTNET)

if [[ "${DRY_RUN:-0}" != "1" ]]; then
  {
    echo "# distributor on $NETWORK — deployed $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "DISTRIBUTOR_ID_${NET_UPPER}=\"$DISTRIBUTOR_ID\""
  } >>"$OUTPUT_ENV"
fi
cat <<EOF

Distributor deployed.

  contract id : $DISTRIBUTOR_ID

tokeshare .env:

  NEXT_PUBLIC_STELLAR_${NET_UPPER}_DISTRIBUTOR_ID="$DISTRIBUTOR_ID"

Next steps:
  1. set the env var above (app + indexer worker on Coolify)
  2. fund the admin account with the cycle's USDC + XLM for fees
  3. run a reduced-amount pilot cycle from the dashboard console first
EOF
