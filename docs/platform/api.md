# Public API

Read-only HTTP API over the platform's indexed data. No key is needed.

- **Base URL:** `https://tokeshare.co/api/stellar`
- **Format:** JSON. Errors are `{ "error": "message" }` with a 4xx or 5xx status.
- **CORS:** open to any origin.
- **Rate limit:** 120 requests per minute per IP address. A `429` carries the
  usual rate-limit headers.
- **Caching:** responses are cached at the edge for 30 to 60 seconds.
- **Freshness:** data follows the indexer, which reads the chain every
  30 minutes. A transaction appears after the next pass.

## Conventions

- **Amounts** are strings of integer base units. Stellar assets have seven
  decimals: `"10000000"` is 1 USDC or 1 share, `"300000"` is 0.03 share.
  The metrics endpoint is the exception: its `…Usdc` fields are decimal
  strings in whole USDC, such as `"7.5"`.
- **Addresses** are Stellar strkeys: `G…` for an account, `C…` for a contract.
- **Timestamps** are ISO 8601 in UTC.
- **`{slug}`** is an asset identifier, for example `tfw001`. An unknown slug
  returns `404`.

## Assets

### `GET /assets/{slug}/holders`

The cap table of an asset: every address with a positive balance, largest
first.

```json
{
  "holders": [
    {
      "address": "CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45",
      "balance": "998500000",
      "isSaleInventory": true,
      "venue": null,
      "updatedAt": "2026-11-29T19:20:36.472Z"
    }
  ]
}
```

`isSaleInventory` is true for the sale contract: its balance is unsold
inventory, not an investor's holding. `venue` is `soroswap` or `aquarius` for
a liquidity pool, which holds shares without being an investor either, and
`null` for every other address.

### `GET /assets/{slug}/activity`

Recent trades, newest first: purchases and buybacks on the sale contract, and
swaps on the liquidity pools. `?limit=` sets the page size (default 50,
maximum 100).

```json
{
  "trades": [
    {
      "kind": "buy",
      "venue": "sale",
      "address": "GAXTFJ7YDG6CZPGPMIDMLBDYLSEYVATJA4IT7KMH6VV73BX53DQQRSKX",
      "shares": "1000000",
      "usdc": "50000000",
      "txHash": "ecc8524e74d30534263d7b3715c65200787fb48e93feb4347f7fcac446cee975",
      "ledger": 65738440,
      "at": "2026-11-29T18:51:36.000Z"
    }
  ]
}
```

`kind` is `buy` or `sell`, from the investor's side. `venue` is where the trade
executed: `sale`, `soroswap` or `aquarius`. `usdc` can be `null` on rows
indexed before December 2026, when a payment leg was not matched.

### `GET /assets/{slug}/pools`

The liquidity pools of an asset: what each holds and the share price that
follows from it, as last read from the chain by the indexer.

```json
{
  "pools": [
    {
      "venue": "soroswap",
      "label": "Soroswap",
      "poolAddress": "CB2EDQIP6FF7YDXEE46DALBCSXPQ2AWOAVW6GRQ4YR3CN7QJQ3WX7YFD",
      "routerAddress": "CAG5LRYQ5JVEUI5TEID72EYOVX44TTUJT5BQR2J6J77FH65PCCFAJDDH",
      "feeBps": 30,
      "shares": "10000000",
      "usdc": "500029744",
      "price": "500029744",
      "updatedAt": "2026-12-02T10:09:48.510Z"
    }
  ]
}
```

`shares` and `usdc` are the pool's reserves. `price` is USDC base units per
whole share (`usdc × 10⁷ / shares`): the pool's current price, before the
price impact and the fee of a trade. The three are `null` until the indexer
has read the pool once. `feeBps` is the swap fee in basis points.

### `GET /assets/{slug}/distributions`

The revenue distribution history of an asset: one entry per round, newest
first.

```json
{
  "rounds": [
    {
      "id": "cmx3rd3nz001lto0jpdeb8ldi",
      "network": "mainnet",
      "channel": "sdp",
      "status": "settled",
      "total": "10000000",
      "paid": "10000000",
      "holders": 2,
      "paidCount": 2,
      "claimableCount": 0,
      "snapshotLedger": 65757335,
      "snapshotRoot": "1554e41823d93bdeaf290459966f0eafd681067894650848c4f0d4d80fab2bf8",
      "claimExpiresAt": "2027-02-28T21:06:26.638Z",
      "createdAt": "2026-11-30T21:06:26.639Z",
      "cycles": []
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `channel` | `sdp`: paid through the Stellar Disbursement Platform, with a distributor cycle for holders that could not receive USDC. `contract`: paid entirely through the distributor contract. |
| `status` | `submitted`: payments in flight. `settled`: every line is paid or claimable. `attention`: at least one payment failed and awaits the operator. |
| `total`, `paid` | USDC allotted to holders, and USDC that has reached them. |
| `holders`, `paidCount`, `claimableCount` | Lines in the round, lines paid, lines waiting for the holder to claim. |
| `snapshotLedger`, `snapshotRoot` | Ledger at which balances were read, and the Merkle root over every line of the round. |
| `cycles` | The distributor cycles of the round, each with its on-chain `cycleId`, `root`, `total`, `claimed` and creation transaction. |

## Portfolio

### `GET /portfolio/{address}`

What one address holds, bought, sold and received, per asset.

```json
{
  "address": "GDEKALDOAMNXNUC7WRXIKKDLMEVTGLRQQ3NQO7FWJFSPV6NF5356BEWA",
  "assets": [
    {
      "slug": "tfw001",
      "symbol": "TFW_001",
      "name": "Tokeshare forwill001",
      "network": "mainnet",
      "balance": "300000",
      "bought": "0",
      "sold": "0",
      "invested": "0",
      "divested": "0",
      "distributionsReceived": "14000000",
      "distributionsClaimable": "0"
    }
  ]
}
```

`bought` and `sold` are shares; `invested`, `divested` and the two
`distributions…` fields are USDC. Valuation is left to the caller: the current
price is read from the sale contract.

### `GET /portfolio/{address}/distributions`

Every payout line of an address, newest first.

```json
{
  "address": "GDEKALDOAMNXNUC7WRXIKKDLMEVTGLRQQ3NQO7FWJFSPV6NF5356BEWA",
  "distributions": [
    {
      "network": "mainnet",
      "channel": "sdp",
      "roundId": "cmx3rd3nz001lto0jpdeb8ldi",
      "cycleId": null,
      "assetSlug": "tfw001",
      "amount": "2000000",
      "status": "paid",
      "pushed": true,
      "paidAt": "2026-11-30T21:07:23.145Z",
      "paidTx": "f3fad87829d4a59e4420d19138ee0414c44d700723f06b3efa701e3a25b771ab",
      "expiresAt": null,
      "expired": false
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `channel` | `sdp` or `distributor`. |
| `status` | `paid`, `pending`, `failed`, or `claimable`. |
| `cycleId` | Set on distributor lines only: the cycle to claim from. |
| `proof` | Present on `claimable` lines only: the Merkle proof, an array of hex strings, to pass to `distributor.claim`. |
| `expiresAt`, `expired` | The end of the claim window of a distributor line, and whether it has passed. |

## Metrics

### `GET /metrics`

Platform-wide figures for mainnet, the detail per asset, the daily history and
the definition of each figure. `?days=` limits the history (default 180,
maximum 365). Definitions are in [metrics.md](metrics.md).

```json
{
  "network": "mainnet",
  "updatedAt": "2026-12-02T12:30:00.000Z",
  "totals": {
    "tvlUsdc": "207.5",
    "investorHoldingsUsdc": "7.5",
    "liquidityUsdc": "200",
    "tokenizedValueUsdc": "5000",
    "holders": 2,
    "transactions": 9,
    "volumeUsdc": "7.95",
    "distributedUsdc": "3",
    "bridgedUsdc": "0",
    "rampedUsdc": "0",
    "transactionBreakdown": { "trades": 4, "distributions": 5, "bridgeTransfers": 0, "rampOperations": 0 }
  },
  "assets": [
    {
      "slug": "tfw001",
      "symbol": "TFW_001",
      "name": "Tokeshare forwill001",
      "kind": "vehicle",
      "priceUsdc": "50",
      "totalShares": 100,
      "sharesHeld": "0.15",
      "holders": 2,
      "tvlUsdc": "207.5",
      "liquidityUsdc": "200",
      "tokenizedValueUsdc": "5000",
      "trades": 4,
      "volumeUsdc": "7.95",
      "distributions": 5,
      "distributedUsdc": "3",
      "tokenId": "CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O",
      "saleId": "CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45"
    }
  ],
  "history": [
    {
      "day": "2026-12-02",
      "tvlUsdc": "207.5",
      "tokenizedValueUsdc": "5000",
      "holders": 2,
      "transactions": 9,
      "volumeUsdc": "7.95",
      "distributedUsdc": "3"
    }
  ],
  "definitions": { "tvl": "…", "liquidity": "…", "holders": "…", "transactions": "…", "volume": "…" }
}
```

`tvlUsdc` is `investorHoldingsUsdc` plus `liquidityUsdc`, in the totals and
per asset.

`rampedUsdc` and `rampOperations` count completed alfredpay bank payouts only
(see [metrics.md](metrics.md#bridged-and-bank-payouts)).

`history` holds one row per UTC day, the values at the end of that day.
`transactions`, `volumeUsdc` and `distributedUsdc` are running totals, not
daily amounts.

## Reading the contracts directly

Everything this API serves is derived from the chain. Balances, prices and
cycle states can be read from the contracts without it:

```bash
# current share price, in USDC base units per whole share
stellar contract invoke --id CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45 \
  --network mainnet --source-account <any funded account> -- price

# balance of a holder, in share base units
stellar contract invoke --id CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O \
  --network mainnet --source-account <any funded account> -- balance --account G…
```

The list of holders is the one thing the chain does not give directly, which
is what the indexer exists for (see [architecture.md](architecture.md#why-an-indexer)).
