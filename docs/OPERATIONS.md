# Operating a live asset

Day-to-day admin once an asset is deployed. Every command needs the right
network: prefix with `ENV_FILE=scripts/.env.mainnet` for a mainnet asset.

All of these are admin-only and cost roughly 0.01 XLM on testnet, 0.03 on
mainnet.

---

## Compliance

### Allowlisting an investor

An address that is not allowlisted **cannot receive or hold shares**. Its
purchase is rejected on chain with `#113`.

```bash
./scripts/allowlist.sh <slug> <address>              # allow
./scripts/allowlist.sh <slug> <address> disallow     # remove
```

If the sale contract has `auto_allow` on and holds the token's admin role, it
allowlists buyers itself and you never need to do this for ordinary purchases.
You still need it to authorize an address that receives shares **outside** a
purchase — a transfer between investors, or a new sale contract.

### Blocking an address

The blocklist overrides the allowlist. Use it to ban an address that is
allowlisted but must be stopped.

```bash
./scripts/allowlist.sh <slug> <address> block
./scripts/allowlist.sh <slug> <address> unblock
```

### Freezing

Freeze the whole address, or only part of its balance. A partial freeze leaves
the rest transferable — useful for a lock-up on a portion of someone's holding.

```bash
./scripts/lifecycle.sh <slug> freeze   <address>       # whole address
./scripts/lifecycle.sh <slug> unfreeze <address>
./scripts/lifecycle.sh <slug> freeze   <address> 7     # 7 shares only
./scripts/lifecycle.sh <slug> unfreeze <address> 7
```

### Pausing everything

Halts every transfer, burn and mint on the token — the emergency stop.

```bash
./scripts/lifecycle.sh <slug> pause
./scripts/lifecycle.sh <slug> unpause
```

It stops the sale too: `buy` and `sell` both move tokens.

### Reading the current state

```bash
./scripts/lifecycle.sh <slug> status            # paused, supply, cap
./scripts/lifecycle.sh <slug> status <address>  # + that holder's state
```

---

## Money

### Funding the buyback

The buyback pays out of the payment asset held **by the sale contract**. Sales
fill it automatically; you can also top it up with a plain transfer:

```bash
stellar contract invoke --id <USDC_SAC> --source-account <ops> \
  --rpc-url <RPC> --network-passphrase "<PASSPHRASE>" -- \
  transfer --from <ops> --to <SALE_ID> --amount 100000000   # 10 USDC
```

Check what it can honour right now:

```bash
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- buyback_available
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- pay_balance
```

### Taking the proceeds out

```bash
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- \
  withdraw_pay --to <destination> --amount <stroops>
```

> **This is the liquidity lever.** Whatever you withdraw is no longer available
> for buybacks. Take everything and the window goes dry — the front end will
> show "insufficient buyback funds, contact us". That is a legitimate policy,
> just make it a decision rather than an accident.

### Recovering unsold shares

```bash
stellar contract invoke --id <SALE_ID> --source-account <ops> ... -- \
  withdraw_tres --to <destination> --amount <base units>
```

Emptying the sale is also how you retire it: with no inventory, `buy` fails.

---

## Pricing

```bash
# sale price, in payment-asset stroops per whole share (50 USDC = 500000000)
... -- set_price --price 500000000

# buyback price; 0 closes the window entirely
... -- set_buyback_price --buyback_price 450000000

# buyback fee in basis points (500 = 5%), capped at 2000
... -- set_fee_bps --fee_bps 500

# where fees are sent
... -- set_treasury --treasury <address>
```

Closing the buyback is instant and reversible: `set_buyback_price 0`, then set
it back when you want to offer an exit again.

`set_treasury` is worth using: the treasury only ever **receives**, it never
signs, so pointing it at a cold wallet costs nothing in security and removes the
fees from the key that controls everything else.

---

## Roles

The admin can hand over or delegate without redeploying.

```bash
# add a second minter
... -- grant_role --account <address> --role minter --caller <admin>

# revoke
... -- revoke_role --account <address> --role minter --caller <admin>

# move the admin itself — two steps, the new admin must accept
... -- transfer_admin_role --new_admin <address> --live_until_ledger <ledger>
... -- accept_admin_transfer          # signed by the new admin
```

The two-step admin transfer is a safety feature: a typo in the address cannot
lock you out, because an address that never accepts never becomes admin.

**Concentration is worth a thought.** If admin, minter, distributor and treasury
are the same key, that key can pause the token, block anyone, and move every
unsold share. Moving the admin to a cold key later is a single transaction — the
whole point of the roles being rotatable.

---

## Revenue distributions

One global **distributor** contract pays each asset's monthly USDC revenue to
its holders (mainnet: `CD5G6SFEJZOIADCGKFNZ3HPX3RCHHUVBQLJG3XRMGE3ENNTGWKEDSYJE`).
The nominal flow runs from the Tokeshare dashboard console, which does the
whole cycle in one confirmed click:

1. **snapshot** — every known holder's balance is re-read from the token
   contract (the indexer only supplies the address set, never the amounts);
2. **preview** — the exact payout table is shown before anything is signed.
   This step is not optional ceremony: the Merkle root is irreversible once
   published;
3. **create_cycle** — deposits the USDC into the distributor and anchors the
   root (32 bytes, whatever the holder count);
4. **distribute_for** — pays every line in batches. Holders without a USDC
   trustline are excluded from the batch (one failing transfer would abort the
   whole transaction) and claim their line from the app instead, fees
   sponsored.

Facts the contract enforces, whatever the console does: a line pays out only
with a valid Merkle proof; a holder is paid at most once per cycle;
cumulative payouts never exceed the cycle's deposit; claims close at
`expires_at`.

### After the claim window

`sweep` recovers whatever was never claimed (plus the sub-stroop rounding
dust) and closes the cycle for good:

```bash
stellar contract invoke --id "$DISTRIBUTOR_ID" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
  sweep --cycle_id 3 --to "$ADMIN_PUBLIC"
```

The operator can still settle a laggard with `distribute_for` after expiry —
expiry closes self-service claims, not the operator's hand. The sweep closes
both.

### Storage upkeep

Cycle entries live in persistent storage with ~30-day TTL bumps on every
touch. A cycle with a long claim window and no activity must be re-extended
before it is archived — anyone can call it, it moves no funds:

```bash
stellar contract invoke --id "$DISTRIBUTOR_ID" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
  bump_cycle --cycle_id 3
```

The contracts themselves (instance and Wasm code) pay rent too, and are
archived when it runs out. The platform's worker pays it ahead of time; see
*Contract rent* in [`platform/operations.md`](platform/operations.md#contract-rent).

### Inspecting a cycle

```bash
# total / claimed / root / snapshot ledger / expiry / swept
stellar contract invoke --id "$DISTRIBUTOR_ID" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
  cycle --cycle_id 3

# has this holder been paid?
stellar contract invoke --id "$DISTRIBUTOR_ID" --source-account "$ADMIN_SECRET" "${NET[@]}" -- \
  is_paid --cycle_id 3 --holder G...
```

> ⚠️ Run admin actions (`set_price`, `set_fee_bps`, …) from the dashboard
> console whenever one exists for it: the console journals them in the app
> database, and that journal is what reconstructs price/fee history — the
> sale contract emits no events, so a change made directly from the CLI is
> invisible to the app's records.

---

## Costs

Storage rent dominates, and it is roughly 4× more expensive on mainnet.
Measured:

| | testnet | mainnet |
|---|---|---|
| upload the token wasm (37 453 B) | ~6 XLM | 26.78 XLM |
| upload the sale wasm (11 721 B) | — | 14.98 XLM |
| upload the distributor wasm (13 102 B) | — | ~14 XLM |
| deploy an instance | ~0.25 XLM | ~0.09 XLM |
| an allowlist / lifecycle call | ~0.01 XLM | ~0.03 XLM |
| create_cycle / distribute_for batch | — | ~0.10 / ~0.03 XLM |

The upload is paid **once per wasm**, not per asset. A second asset reuses the
same hash and costs a fraction of an XLM.

Watch the *spendable* balance, not the total: the base reserve (0.5 XLM per
subentry, plus 1 XLM) is permanently locked. `deploy-token.sh` reports both.

---

## When something goes wrong

**A submission times out.** It does not mean the transaction failed — it may
still land. Check before retrying:

```bash
curl -s "https://horizon.stellar.org/accounts/<ADMIN>/transactions?order=desc&limit=5" \
  | grep -o '"successful":[a-z]*\|"fee_charged":"[0-9]*"'
```

Re-running `deploy-token.sh` is safe regardless: it detects an already-installed
wasm and skips the upload.

**A purchase is rejected.** Read the code — the contract is telling you exactly
which gate closed. `#113` not allowlisted, `#114` blocked, `#302` frozen,
`#1000` paused, `#3` sale out of inventory, `#6` buyback underfunded. The full
table is in [ARCHITECTURE.md](ARCHITECTURE.md#error-codes).

**Keys for the wrong network.** A testnet key has no account on mainnet, so the
preflight catches it before anything is signed. If you see
`account … does not exist on mainnet`, you used the wrong `ENV_FILE`.
