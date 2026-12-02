# Platform architecture

## Components

```mermaid
flowchart LR
  subgraph Users
    I[Investor<br/>wallet or email login]
    O[Operator<br/>console]
  end

  subgraph App["Web app (Next.js)"]
    UI[Marketplace and portfolio]
    API[Public API]
    ADM[Operator routes]
    RELAY[Fee sponsor relay]
  end

  subgraph Worker["Indexer worker"]
    IDX[Event indexer]
    SYNC[Payment and bridge sync]
    RENT[Contract rent keeper]
  end

  DB[(PostgreSQL)]

  subgraph Stellar["Stellar mainnet"]
    TOK[RWA token]
    SALE[Sale]
    DIST[Distributor]
    POOLS[Liquidity pools<br/>Soroswap · Aquarius]
  end

  SDP[Stellar Disbursement<br/>Platform]
  FIAT[MoneyGram · alfredpay]
  CCTP[Circle CCTP]

  I --> UI
  O --> ADM
  UI --> SALE
  UI --> RELAY --> DIST
  RELAY --> POOLS
  POOLS --> TOK
  ADM --> DIST
  ADM --> SDP --> I
  IDX --> TOK
  IDX --> DIST
  IDX --> DB
  SYNC --> SDP
  SYNC --> CCTP
  RENT --> TOK
  API --> DB
  UI --> FIAT
  SALE --> TOK
```

| Component | Role |
|---|---|
| **RWA token** | One SEP-41 contract per asset. Allowlist, blocklist, freeze, pause and a supply cap. |
| **Sale** | One per asset. Sells shares at a fixed USDC price, buys them back at a fixed price minus a fee, and allowlists a buyer on their first purchase. |
| **Distributor** | One per network, shared by every asset. Holds the USDC of a distribution cycle and pays a holder who presents a valid Merkle proof. |
| **Liquidity pools** | Third-party contracts: one Soroswap pair and one Aquarius pool per listed asset, against USDC. They are the secondary market. |
| **Web app** | The marketplace, the investor portfolio, the operator console and the HTTP API. |
| **Indexer worker** | A long-running process. Reads contract events, keeps the database in step with the chain, follows payments in flight and pays contract rent. |
| **Database** | State derived from the chain (holders, trades, distribution lines), plus the plan of each distribution. Never configuration: the asset registry is in the app's source. |

## Why an indexer

A SEP-41 token keeps balances, not a list of holders, and Stellar RPC only
retains a few days of events. Paying revenue pro rata needs the full set of
addresses that hold an asset at a given ledger.

The worker polls the RPC every 30 minutes and works in two idempotent phases:

1. **Fetch.** Every event of our contracts since the cursor is stored raw,
   keyed by its RPC event id, so fetching a range twice is harmless.
2. **Derive.** Unprocessed events are applied once each: the set of addresses
   that touched a token, the purchases and buybacks, the swaps on the
   liquidity pools, the state of distribution cycles.

Balances are never rebuilt by replaying transfers. The events give the set of
addresses; each balance is then read from the token contract by simulation.
A missed event can therefore leave an address out, but it can never produce a
wrong balance.

If the worker stays down longer than the RPC retention, the ledgers in between
are gone. It reports the gap, resumes from the recent window, and the holder
set has to be re-seeded by hand.

## Journeys

### Buying shares

1. The investor connects a Stellar wallet, or logs in by email and gets an
   embedded wallet.
2. The app builds `sale.buy(buyer, amount)` and the investor signs it.
3. The sale contract allowlists the buyer on the token if needed, takes the
   USDC and delivers the shares, atomically.
4. At its next pass the indexer records the purchase and the new holder.

### Trading on the secondary market

1. The investor enters an amount to buy or to sell.
2. The app asks the sale contract and the two liquidity pools for a quote and
   proposes the best one, with its price impact and the minimum received.
3. For a pool, the investor signs a swap on the protocol's router. The sponsor
   relay pays its network fee. The swap reverts if the output would fall below
   the minimum shown.
4. At its next pass the indexer records the trade with the venue it executed
   on, and re-reads the pool's reserves.

A pool can only deliver shares to an allowlisted address, so a first purchase
goes through the sale contract. Details in
[integrations.md](integrations.md#soroswap-and-aquarius--secondary-market).

### Distributing revenue

A distribution is a **round**: one payout of one asset.

1. **Preview.** The console takes a snapshot: for every indexed holder it reads
   the live balance and whether the address can receive USDC. It shows each
   holder's amount and the channel that will pay it. Nothing is written.
2. **Execute.** The same computation is redone and stored with every payout
   line before anything is sent. Then, in order, each step being recorded
   before the next starts:
   - the operator account tops up the disbursement account with the exact
     USDC needed;
   - holders that cannot receive USDC get a distributor cycle: a Merkle root
     over their lines and the USDC to cover it;
   - holders that can receive USDC are paid by the Stellar Disbursement
     Platform, one transaction each.
3. **Settle.** The worker reads payment states back from the disbursement
   platform every minute and from the chain at each pass.

A round that stops halfway is resumed, never restarted: each step checks what
is already done. See [compliance.md](compliance.md) for why the two channels
never overlap.

### Claiming

A holder without a USDC trustline at distribution time claims later.

1. The app asks the API for the claimable line and its Merkle proof.
2. If the trustline is still missing, the holder signs a `changeTrust` first.
3. The holder signs `distributor.claim(...)`.
4. The app sends the signed transaction to the sponsor relay, which wraps it in
   a fee-bump transaction paid by the platform. The holder needs no XLM.

The relay accepts a short list of exact transaction shapes: a claim on our
distributor, a USDC trustline, or a swap of a listed asset on its own pool for
the account that signed it. Anything else is refused, so it cannot be used as
an open fee sponsor.

### Fiat in and out

- **Cash in and out** goes through MoneyGram's hosted SEP-24 flow. The investor
  authenticates with SEP-10; the app co-signs the challenge as the client
  domain `tokeshare.co`.
- **Bank payout** goes through alfredpay: the investor sends USDC on Stellar and
  receives pesos by SPEI transfer.

Details in [integrations.md](integrations.md).

### Bringing USDC from an EVM chain

1. The investor burns USDC on Base or Polygon with Circle CCTP, naming their Stellar
   address as the recipient.
2. The app registers the burn. From then on the browser can be closed.
3. When Circle has attested the burn, the worker finalizes it on Stellar. The
   platform pays that fee.

Details and safety checks in [integrations.md](integrations.md#circle-cctp--usdc-from-evm-chains).

## Merkle distribution

Each line of a cycle is a leaf:

```
leaf = sha256(0x00 ‖ cycle_id (u32 BE) ‖ holder strkey (56 ASCII bytes) ‖ amount (i128 BE))
node = sha256(0x01 ‖ min(left, right) ‖ max(left, right))
```

Leaves are sorted by hash and an odd node is promoted unchanged. The root is
published on-chain when the cycle is created; the contract recomputes it from
the proof at claim time. The off-chain builder and the on-chain verifier are
pinned to the same test vector.

Including the cycle id in the leaf means a proof for one cycle is useless on
another. The contract also records each paid line, so a line is paid once.
