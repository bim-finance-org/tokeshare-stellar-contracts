# Tokenizing a new asset

End to end: from a physical asset to a buyable share on Stellar. Follow it in
order — several steps depend on the previous one having landed on chain.

Everything here works the same on testnet and mainnet. **Do a full testnet run
first**, even if the asset is destined for mainnet: it is free, it exercises the
exact same code path, and it is the only cheap way to find a mistake.

---

## 0. Prerequisites

```bash
# Rust with the Soroban target
rustup target add wasm32v1-none

# Stellar CLI 26+
cargo install --locked stellar-cli

# Check the contracts build and pass
cargo test && stellar contract build
```

### Accounts

Four roles. They may be the same account, and on testnet usually are.

| Role | Signs? | What it does |
|---|---|---|
| **admin** | yes | allowlist, blocklist, pause, freeze, role management |
| **minter** | yes | mints shares, up to the cap |
| **distributor** | yes | receives the full initial supply, funds the sale |
| **treasury** | **no** | receives buyback fees — public key only, never a secret |

The treasury never signs anything, so it is the right place for a cold wallet or
a company account: give the pipeline its `G…` address and nothing else.

**Testnet** — create and fund them in one command each:

```bash
stellar keys generate --network testnet --fund my-ops
stellar keys public-key my-ops     # G… address
```

**Mainnet** — real accounts, funded with real XLM. Budget generously: the first
deployment uploads the wasm, and that upload is the expensive part (see
[costs](../README.md#what-it-costs)). ~40 XLM covers a first mainnet asset with
both contracts; later assets cost a fraction of an XLM.

---

## 1. Describe the asset

One file per asset in `scripts/assets/<slug>.env`. The slug is the identifier
used by every script.

```bash
cp scripts/assets/tfw001.env scripts/assets/villa42.env
```

```bash
# scripts/assets/villa42.env
NETWORK=testnet                  # or mainnet — see the warning below
ASSET_NAME="Villa Marina 42"     # human-readable, shown in wallets
ASSET_SYMBOL="VIL_042"           # short ticker
DECIMALS=7                       # keep 7: Stellar convention, matches the sale's SCALE
TOTAL_SHARES=250                 # whole shares; cap = 250 × 10⁷ base units
```

> **`NETWORK` is declared here, not in your shell.** Assets do not all live on
> the same network, and a slug deployed to the wrong one is either worthless or
> expensive and irreversible. The passphrase and RPC endpoint are derived from
> this field, and the scripts refuse to target a network the asset was not
> deployed on.

Only `TOTAL_SHARES` needs thought. It is fixed at deploy: the cap is immutable,
and the full supply is minted immediately. Pick the granularity you want to sell
at — 100 shares means a 1% minimum ticket.

Price is **not** here. It belongs to the sale contract (step 4).

---

## 2. Provide the keys

One env file per network, so testnet keys can never sign a mainnet deployment.

```bash
cp scripts/.env.example scripts/.env          # testnet
# and, separately:
cp scripts/.env.example scripts/.env.mainnet  # mainnet
chmod 600 scripts/.env scripts/.env.mainnet
```

```bash
ADMIN_PUBLIC="G..."
ADMIN_SECRET="my-ops"        # a raw S… secret, or a stellar-cli identity alias
MINTER_PUBLIC="G..."
MINTER_SECRET="my-ops"
DISTRIBUTOR_PUBLIC="G..."
DISTRIBUTOR_SECRET="my-ops"
TREASURY_PUBLIC="G..."       # public key only
```

`*_SECRET` accepts a **stellar-cli identity alias** as well as a raw secret key.
Prefer the alias: the private key stays in the CLI keystore
(`~/.config/stellar/identity/`) and never lands in a repo file.

Both files are gitignored. Values already set in your environment always win
over the file, so an explicit `ADMIN_SECRET=… ./deploy-token.sh …` is never
silently overridden by a leftover file for another network.

---

## 3. Deploy the token

Always dry-run first — it prints every command without executing any:

```bash
DRY_RUN=1 ./scripts/deploy-token.sh villa42
```

Then for real:

```bash
./scripts/deploy-token.sh villa42                              # testnet
ENV_FILE=scripts/.env.mainnet ./scripts/deploy-token.sh villa42 # mainnet
```

Six steps, in this order:

1. **Build** the wasm.
2. **Preflight** — checks every signing account exists *on the target network*
   and that the payer can afford the deployment. The threshold is not hardcoded:
   the upload fee is simulated against that network. A key for the wrong network
   has no account there, so it fails immediately rather than halfway through.
3. **Upload** the wasm — skipped if that exact binary is already on chain, which
   makes a retry after a submission timeout safe instead of a second bill.
4. **Deploy** an instance with `(admin, minter, name, symbol, decimals, cap)`.
5. **Allowlist** the distributor and the treasury. This must precede the mint:
   the token refuses to deliver to an address that is not allowed.
6. **Mint** the full cap to the distributor.

On mainnet you are asked to type the asset symbol to confirm. `SKIP_CONFIRM=1`
bypasses it — use it only in automation you trust.

The token contract id is printed and appended to `scripts/.deploy-output.env`,
which the other scripts read.

### If it fails

| Symptom | Cause | Fix |
|---|---|---|
| `account … does not exist on mainnet` | testnet key against mainnet | use the right `ENV_FILE` |
| `needs ~N XLM` | underfunded | fund the admin account |
| `TxInsufficientBalance` | balance below the resource fee | same, but check *spendable* balance: base reserve is locked |
| `transaction submission timeout` | RPC did not return in time | **do not blindly retry** — check whether it landed (below) |

A timeout does not mean failure: the transaction may still be in flight.
Check before retrying.

```bash
# Did the wasm land?
stellar contract info interface --wasm-hash $(sha256sum \
  target/wasm32v1-none/release/rwa_token.wasm | cut -d' ' -f1) \
  --rpc-url <RPC> --network-passphrase "<PASSPHRASE>"

# Was anything spent?
curl -s "https://horizon.stellar.org/accounts/<ADMIN_PUBLIC>" | grep -o '"balance":"[^"]*"'
```

Re-running is safe anyway: the upload step detects an already-installed wasm and
skips it.

---

## 4. Deploy the sale

The sale is a separate contract, deployed against the token id from step 3.

```bash
TOKEN=<token id from step 3>
USDC=<payment asset SAC id>        # mainnet USDC: CCW67TSZV3SSS2HXMBQ5JFGCKJNXKZM7UQUWUZPUTHXSTZLEO7SJMI75
OPS=<admin public key>

stellar contract deploy --wasm target/wasm32v1-none/release/tres_sale.wasm \
  --source-account my-ops --rpc-url <RPC> --network-passphrase "<PASSPHRASE>" -- \
  --admin $OPS \
  --tres_sac $TOKEN \
  --pay_sac $USDC \
  --treasury $OPS \
  --price 500000000 \          # 50 USDC per share (× 10⁷)
  --buyback_price 500000000 \  # 0 closes the buyback window
  --fee_bps 500 \              # 5% fee, on buybacks only
  --auto_allow true            # false for a plain SAC, which has no allowlist
```

Use `--wasm`, not `--wasm-hash`: the CLI needs the local file to parse the
constructor arguments after `--`. It skips the upload on its own if the binary
is already on chain.

**No testnet USDC?** Issue your own — it exercises the same classic-asset-
through-a-SAC path as mainnet, trustlines included:

```bash
stellar keys generate --network testnet --fund usdc-issuer
ISSUER=$(stellar keys public-key usdc-issuer)
stellar tx new change-trust --source-account my-buyer --line "USDC:$ISSUER" --network testnet
stellar tx new payment --source-account usdc-issuer --destination <buyer> \
  --asset "USDC:$ISSUER" --amount 10000000000 --network testnet
stellar contract asset deploy --asset "USDC:$ISSUER" --source-account my-ops --network testnet
stellar contract id asset --asset "USDC:$ISSUER" --network testnet   # -> the SAC id
```

---

## 5. Wire the sale to the token

Three calls, in this order. Skipping any of them breaks the next.

```bash
SALE=<sale id from step 4>

# a. the sale must be allowed to hold shares — without this, (c) fails with #113
./scripts/allowlist.sh villa42 $SALE

# b. auto_allow works by having the sale call allow_user on the token, which the
#    token gates on the admin role. Without this, every purchase fails.
stellar contract invoke --id $TOKEN --source-account my-ops \
  --rpc-url <RPC> --network-passphrase "<PASSPHRASE>" -- \
  grant_role --account $SALE --role admin --caller $OPS

# c. move the inventory in
stellar contract invoke --id $TOKEN --source-account my-ops \
  --rpc-url <RPC> --network-passphrase "<PASSPHRASE>" -- \
  transfer --from $OPS --to $SALE --amount 2500000000    # 250 shares
```

> Granting the sale the `admin` role gives it, technically, the right to pause
> and freeze too — the token has no narrower role. Its code is immutable and
> only ever calls `allow_user`, so the risk is bounded by that code. If you do
> not want it, set `auto_allow false` and allowlist buyers manually instead.

You do not have to sell the whole supply: transfer only what should be for sale
and keep the rest with the distributor.

---

## 6. Verify

```bash
./scripts/lifecycle.sh villa42 status

stellar contract invoke --id $SALE --source-account $OPS \
  --rpc-url <RPC> --network-passphrase "<PASSPHRASE>" -- available
```

Expected: token supply = cap, sale inventory = what you transferred,
`price` and `buyback_price` as configured, `auto_allow` true.

Then prove the compliance gate actually works — this is the part worth testing
on testnet, because it is the one that surprises people:

```bash
# a non-allowlisted address must be refused (#113)
stellar contract invoke --id $TOKEN --source-account my-ops ... -- \
  transfer --from $OPS --to <random address> --amount 10000000
# expected: Error(Contract, #113)

# a real purchase must go through
stellar contract invoke --id $SALE --source-account my-buyer ... -- \
  buy --buyer <buyer> --tres_amount 10000000
```

---

## 7. Hand off to the front end

Add an entry to the app's `STELLAR_ASSETS` config. `deploy-token.sh` prints most
of it ready to paste:

```ts
{
  slug: 'villa42',
  name: 'Villa Marina 42',
  symbol: 'VIL_042',
  network: 'testnet',        // must match the asset's NETWORK
  decimals: 7,
  totalShares: 250,
  tokenId: 'C...',
  saleId: 'C...',
  image: '/images/stellar/villa42.jpg',
  priceHintUsdc: 50,
}
```

Two things the front end must respect:

- **Balances come from the token contract**, not Horizon trustlines. A custom
  Soroban token has no trustline.
- **Assets can be on different networks.** If TRES is on testnet and VIL_042 on
  mainnet, a single global RPC config makes one of them unreachable.

---

## Recap

| Step | Command | Lands on chain |
|---|---|---|
| 1 | write `scripts/assets/<slug>.env` | no |
| 2 | write `scripts/.env[.mainnet]` | no |
| 3 | `./scripts/deploy-token.sh <slug>` | token deployed, cap minted |
| 4 | `stellar contract deploy … tres_sale.wasm` | sale deployed |
| 5 | `allowlist.sh` + `grant_role` + `transfer` | sale funded and operational |
| 6 | `./scripts/lifecycle.sh <slug> status` | read-only |
| 7 | paste into the app config | no |

Day-to-day operation from here — allowlisting investors, funding the buyback,
changing the price, pausing — is covered in [OPERATIONS.md](OPERATIONS.md).
