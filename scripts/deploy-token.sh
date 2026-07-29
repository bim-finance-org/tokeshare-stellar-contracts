#!/usr/bin/env bash
#
# Deploy one RWA token instance for one tokenized asset ("bien").
#
#   ./deploy-token.sh <slug>
#
# Reads the asset parameters from scripts/assets/<slug>.env and the secrets from
# the environment (or scripts/.env, which is gitignored):
#
#   ADMIN_PUBLIC / ADMIN_SECRET              compliance + lifecycle authority
#   MINTER_PUBLIC / MINTER_SECRET            allowed to mint, up to the cap
#   DISTRIBUTOR_PUBLIC / DISTRIBUTOR_SECRET  receives the full initial supply
#   TREASURY_PUBLIC                          allowlisted so it can hold shares
#
# What it does:
#   1. build the wasm and upload it once (the hash is reused across assets)
#   2. deploy an instance with (admin, minter, name, symbol, decimals, cap)
#   3. allowlist the distributor and the treasury
#   4. mint the full cap to the distributor
#   5. print a paste-ready snippet for the tokeshare STELLAR_ASSETS config
#
# Flags:  DRY_RUN=1 (print, execute nothing)   SKIP_CONFIRM=1 (no prompt)

source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

[[ $# -eq 1 ]] || die "usage: $0 <slug>   (e.g. $0 tfw001)"
load_asset "$1"

require_env \
  ADMIN_PUBLIC ADMIN_SECRET \
  MINTER_PUBLIC MINTER_SECRET \
  DISTRIBUTOR_PUBLIC DISTRIBUTOR_SECRET \
  TREASURY_PUBLIC

mapfile -t NET < <(net_args)
CAP="$(compute_cap "$TOTAL_SHARES" "$DECIMALS")"

cat >&2 <<EOF

================ RWA token deployment: $SLUG ================
  Network            : $NETWORK
  Network passphrase : $NETWORK_PASSPHRASE
  RPC URL            : $RPC_URL
  Asset name         : $ASSET_NAME
  Asset symbol       : $ASSET_SYMBOL
  Decimals           : $DECIMALS
  Total shares (cap) : $TOTAL_SHARES shares = $CAP base units
  Admin              : $ADMIN_PUBLIC
  Minter             : $MINTER_PUBLIC
  Distributor        : $DISTRIBUTOR_PUBLIC  (receives the full cap)
  Treasury           : $TREASURY_PUBLIC     (allowlisted only)
  Wasm               : $WASM_PATH
  DRY_RUN            : ${DRY_RUN:-0}
=============================================================

EOF

# ---- 1. build (first: the cost estimate below needs the wasm) --------------
echo ">> [1/6] Building the wasm" >&2
run stellar contract build --manifest-path "$STELLAR_DIR/Cargo.toml"
[[ "${DRY_RUN:-0}" == "1" || -f "$WASM_PATH" ]] || die "wasm not found at $WASM_PATH"

# ---- 2. preflight ----------------------------------------------------------
# Every signing account must exist on the target network, and the account paying
# for the deploy must be able to afford it. The threshold is not hardcoded: the
# upload fee is storage rent, which differs by an order of magnitude between
# networks, so we ask the network to simulate it. The remaining steps (deploy,
# two allowlist writes, mint) add smaller entries; the 35% + 2 XLM margin covers
# them. Set MIN_DEPLOY_XLM to override the whole computation.
echo ">> [2/6] Checking accounts and cost on $NETWORK" >&2
NEEDED="${MIN_DEPLOY_XLM:-}"
if [[ -z "$NEEDED" && "${DRY_RUN:-0}" != "1" ]]; then
  if wasm_is_installed; then
    # The expensive part is already paid for: only the instance and the first
    # writes remain.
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
[[ "$MINTER_PUBLIC" == "$ADMIN_PUBLIC" ]] || preflight_account "minter" "$MINTER_PUBLIC" 1
[[ "$DISTRIBUTOR_PUBLIC" == "$ADMIN_PUBLIC" ]] || preflight_account "distributor" "$DISTRIBUTOR_PUBLIC"
[[ "$TREASURY_PUBLIC" == "$ADMIN_PUBLIC" ]] || preflight_account "treasury" "$TREASURY_PUBLIC"

confirm "Deploy the $ASSET_SYMBOL token?"

echo ">> [3/6] Uploading the wasm" >&2
if [[ "${DRY_RUN:-0}" != "1" ]] && wasm_is_installed; then
  WASM_HASH="$(wasm_hash)"
  echo "   already installed on $NETWORK ($WASM_HASH) — skipping the upload" >&2
else
  WASM_HASH=$(capture stellar contract upload \
    --wasm "$WASM_PATH" --source-account "$ADMIN_SECRET" "${NET[@]}")
fi

# ---- 2. deploy the instance ------------------------------------------------
echo ">> [4/6] Deploying the $ASSET_SYMBOL instance" >&2
TOKEN_ID=$(capture stellar contract deploy \
  --wasm-hash "$WASM_HASH" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
  --admin "$ADMIN_PUBLIC" \
  --minter "$MINTER_PUBLIC" \
  --name "$ASSET_NAME" \
  --symbol "$ASSET_SYMBOL" \
  --decimals "$DECIMALS" \
  --cap "$CAP")

# ---- 3. allowlist the parties that must hold shares ------------------------
# Order matters: mint refuses a recipient that is not allowlisted, so the
# distributor has to be allowed before step 5.
echo ">> [5/6] Allowlisting the distributor and the treasury" >&2
for holder in "$DISTRIBUTOR_PUBLIC" "$TREASURY_PUBLIC"; do
  run stellar contract invoke --id "$TOKEN_ID" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
    allow_user --user "$holder" --operator "$ADMIN_PUBLIC"
done

# ---- 4. mint the full supply to the distributor ----------------------------
echo ">> [6/6] Minting $TOTAL_SHARES shares ($CAP base units) to the distributor" >&2
run stellar contract invoke --id "$TOKEN_ID" --source-account "$MINTER_SECRET" "${NET[@]}" -- \
  mint --to "$DISTRIBUTOR_PUBLIC" --amount "$CAP" --operator "$MINTER_PUBLIC"

# ---- output ----------------------------------------------------------------
if [[ "${DRY_RUN:-0}" == "1" ]]; then
  echo "(dry-run: skipping $OUTPUT_ENV)" >&2
  exit 0
fi

KEY="$(slug_key "$SLUG")"
{
  echo "# $SLUG ($ASSET_SYMBOL) on $NETWORK — deployed $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "TOKEN_ID_${KEY}=\"$TOKEN_ID\""
  echo "NETWORK_${KEY}=\"$NETWORK\""
} >> "$OUTPUT_ENV"

cat >&2 <<EOF

✅ $ASSET_SYMBOL deployed.
  Token contract id : $TOKEN_ID
  Wasm hash         : $WASM_HASH
  Recorded in       : $OUTPUT_ENV

Next steps:
  1. [tokeshare] deploy the sale contract against this token id.
  2. [here] ./allowlist.sh $SLUG <saleContractId>   so the sale can hold inventory.
  3. [here] distributor transfers the sale inventory to the sale contract.
  4. [here] ./allowlist.sh $SLUG <buyerAddress>     for each test investor.

Paste into tokeshare's STELLAR_ASSETS config:
EOF

cat <<EOF
  {
    slug: '$SLUG',
    name: '$ASSET_NAME',
    symbol: '$ASSET_SYMBOL',
    tokenId: '$TOKEN_ID',
    saleId: '', // fill in after the tokeshare sale deploy
    decimals: $DECIMALS,
    totalShares: $TOTAL_SHARES,
  },
EOF
