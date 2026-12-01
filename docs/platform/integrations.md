# Integrations

How the platform connects to wallets, fiat rails and other Stellar protocols.
Statuses are as of 1 December 2026.

## Wallets

| | |
|---|---|
| **Stellar Wallets Kit** | Any supported Stellar wallet (Freighter, LOBSTR, xBull and others). The wallet signs the transaction XDR the app builds. |
| **Privy** | Login by email, Google or Apple. Privy creates an embedded Stellar wallet for the user and signs the transaction hash. |

Both go through one signing interface in the app, so every flow works with
either. An embedded-wallet user typically holds no XLM, which is why claims and
USDC trustlines are fee-sponsored (see
[architecture.md](architecture.md#claiming)).

## MoneyGram — cash deposits and withdrawals

Status: **live on mainnet**.

MoneyGram is a Stellar anchor. The integration uses the standard protocols and
nothing proprietary:

- **SEP-1.** The app publishes its own `stellar.toml` at
  <https://tokeshare.co/.well-known/stellar.toml> with the signing key of its
  client domain.
- **SEP-10.** The investor's wallet signs the anchor's challenge and the app
  co-signs it as the client domain `tokeshare.co`. MoneyGram only serves
  client domains it has approved.
- **SEP-24.** Deposit and withdrawal run in MoneyGram's hosted interactive
  flow, where the investor completes identity verification and gets the
  reference to use at a MoneyGram location.

The wallet is non-custodial: on a withdrawal the investor's own wallet sends
the USDC to MoneyGram. The receiving account must already exist and hold a USDC
trustline; MoneyGram does not create either. At the time of writing a deposit
is between 15 and 950 USDC and a withdrawal between 15 and 2,500 USDC.

## alfredpay — bank payout in Latin America

Status: **live on mainnet**, Mexico (MXN by SPEI transfer).

alfredpay is a REST API, not a SEP anchor. Credentials stay on the server.

1. The investor proves ownership of their Stellar address by signing a
   challenge that can never be submitted to the network.
2. The app creates the investor's customer record at alfredpay.
3. **Identity verification** happens on alfredpay's hosted page. alfredpay
   exposes no API to generate that link, so an operator copies it from
   alfredpay's dashboard and the app emails it to the investor. Identity
   documents never reach Tokeshare.
4. The investor registers a bank account (a CLABE).
5. The investor sends USDC to their alfredpay deposit address on Stellar.
6. Once the USDC is credited, the app requests a USDC to MXN quote and executes
   the payout.

Status changes arrive by webhook. The receiver trusts no webhook body: it
fetches the event back from alfredpay with its own credentials, then re-reads
the resource the event names. Duplicate and out-of-order deliveries are
harmless.

## Stellar Disbursement Platform — revenue payouts

Status: **live on mainnet**. Version 7.0.0, self-hosted.

The disbursement platform is the push channel of revenue distributions. The
calculation of who receives how much stays in the app; the platform executes
the payments.

- **Known wallet addresses.** Disbursements use the mode where the receiving
  address is supplied, so holders have nothing to register and receive no
  message. The email the platform requires is synthetic and carries no
  personal data.
- **One transaction per holder.** A failure affects one line only. This is why
  the push moved here from the distributor contract, where one failing transfer
  aborts a whole batch.
- **Funding.** The disbursement account holds XLM for fees and no USDC at rest.
  Each round, the operator account sends it the exact USDC of that round.
- **Scope.** Holders that cannot receive USDC are not sent to the platform;
  they get a claimable line on the distributor contract instead.

The upstream images are published for amd64 only. The deployment builds the
backend from the tagged source so it runs natively on arm64. On the public
network the platform refuses to start with multi-factor authentication
disabled.

## Circle CCTP — USDC from EVM chains

Status: **deployed, disabled until the mainnet pilot is done**. Base first,
Polygon next.

Stellar is CCTP domain 27. A transfer to a Stellar account must go through
Circle's `CctpForwarder` contract:

| | Mainnet |
|---|---|
| `CctpForwarder` | `CBZL2IH7F6BIDAA3WBNXYKIXSATJGMSW7K5P5MJ6STX5RXN47TZJDF5T` |
| `MessageTransmitter` | `CACMENFFJPJMSDAJQLX4R7K3SFZIW2LJSE3R2UMLGSWHFHS353FVXAZV` |
| `TokenMessengerV2` on Base and Polygon | `0x28b5a0e9C621a5BadaA536219b3a228C8168cf5d` |

1. **Burn.** The investor calls `depositForBurnWithHook` on the source chain.
   `mintRecipient` and `destinationCaller` are both the forwarder, and the
   real recipient is carried in the hook data as a Stellar address. A wrong
   value in either field loses the funds, so these arguments are built in one
   function, which re-reads its own output, and the recipient cannot be edited
   in the interface.
2. **Attest.** Circle attests the burn: about 15 to 19 minutes from Base for a
   standard transfer, which is free.
3. **Mint.** Anyone may call `CctpForwarder.mint_and_forward(message,
   attestation)`. Circle runs no forwarding service for Stellar, so the
   platform's worker does it and pays the fee.

Safeguards:

- The burn is blocked until the recipient account exists and holds a USDC
  trustline. Without one the mint fails; it can be retried once the trustline
  is open.
- The worker never accepts a message from a client. It fetches the message and
  attestation from Circle by burn transaction hash, and checks the destination
  domain, the forwarder in both fields, the source chain, the recipient and
  the amount before spending a fee.
- Before signing it reads `is_nonce_used` on the message transmitter, so a
  transfer already finalized by anyone is reconciled rather than sent twice.

The message decoder was checked against real `mint_and_forward` transactions on
mainnet. CCTP amounts carry six decimals; Stellar USDC has seven.

## Soroswap and Aquarius — secondary market

Status: **planned**. The contracts that will hold shares are already on the
token's allowlist (see [compliance.md](compliance.md#liquidity-venues)).

| | Mainnet |
|---|---|
| Soroswap router | `CAG5LRYQ5JVEUI5TEID72EYOVX44TTUJT5BQR2J6J77FH65PCCFAJDDH` |
| Soroswap pair TFW_001/USDC (address is deterministic; not created yet) | `CB2EDQIP6FF7YDXEE46DALBCSXPQ2AWOAVW6GRQ4YR3CN7QJQ3WX7YFD` |
| Aquarius router | `CBQDHNBFBZYE4MKPWBSJOPIYLW4SFSXAXUTSXJN76GNKYVYPCKWC6QUK` |

The app will call each protocol's router directly and compare three prices
for every trade: the Soroswap pool, the Aquarius pool, and the primary sale.
While the sale still has inventory at a fixed price, buying there is cheaper
than buying from a pool, so the pools mainly serve holders who want to sell.

Pool reserves and trades will be indexed from the protocols' own events
(`SoroswapPair` `swap` and `sync`; the Aquarius router's `swap` and the pool's
`update_reserves`), which carry the trader's address and the amounts.
