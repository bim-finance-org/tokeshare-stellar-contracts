#!/usr/bin/env bash
#
# Manage the compliance lists of a deployed token.
#
#   ./allowlist.sh <slug> <address> [allow|disallow|block|unblock]
#
# The action defaults to `allow`. Used to let the tokeshare sale contract hold
# inventory once it is deployed, and to allowlist test investors — a buyer that
# is not allowlisted makes the sale's `buy` panic, which is the compliance gate
# the demo is meant to show.
#
# The token id comes from scripts/.deploy-output.env, or from TOKEN_ID=... .
#
# Flags:  DRY_RUN=1   SKIP_CONFIRM=1

source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"

[[ $# -ge 2 && $# -le 3 ]] || die "usage: $0 <slug> <address> [allow|disallow|block|unblock]"
load_asset "$1"
TARGET="$2"
ACTION="${3:-allow}"

case "$ACTION" in
  allow)    FN="allow_user" ;;
  disallow) FN="disallow_user" ;;
  block)    FN="block_user" ;;
  unblock)  FN="unblock_user" ;;
  *) die "unknown action '$ACTION' (expected allow, disallow, block or unblock)" ;;
esac

require_env ADMIN_PUBLIC ADMIN_SECRET
mapfile -t NET < <(net_args)
TOKEN_ID="$(resolve_token_id "$SLUG")"

echo ">> $ACTION $TARGET on $ASSET_SYMBOL ($TOKEN_ID)" >&2
confirm "Run $FN against $TARGET?"

run stellar contract invoke --id "$TOKEN_ID" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
  "$FN" --user "$TARGET" --operator "$ADMIN_PUBLIC"

echo "✅ $FN($TARGET) done on $ASSET_SYMBOL" >&2
