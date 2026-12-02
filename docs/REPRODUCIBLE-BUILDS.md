# Reproducible builds

The three contracts running on Stellar mainnet can be rebuilt from this
repository, bit for bit. Anyone can check that the code published here is the
code that holds the assets.

```bash
scripts/verify-deployed.sh --onchain
```

```
contract     sha256 of the rebuilt binary                                       result
token        191a9dcfc76dd609c1e086103756aa79abf9b1ebc02744d4fcb4cc3aa26eb574   matches the deployed hash, read from mainnet
distributor  2b1b00bf60620c54ff0b068a883471a1fb5b1e8be5527c0bd7f68885683b0fc9   matches the deployed hash, read from mainnet
sale         1cfa6745881012285b11bbc9f246c4752d4db22ae3fcf12c488fef625b993124   matches the deployed hash, read from mainnet
```

The script rebuilds each contract, computes the SHA-256 of the binary and
compares it with the hash recorded below. With `--onchain` it also downloads
the binary of each contract from mainnet and compares that. The same check
runs in CI on every pull request.

## Deployed binaries

| Contract | Mainnet address | Wasm hash (SHA-256) |
|---|---|---|
| RWA token (TFW_001) | [`CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O`](https://stellar.expert/explorer/public/contract/CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O) | `191a9dcfc76dd609c1e086103756aa79abf9b1ebc02744d4fcb4cc3aa26eb574` |
| Sale (TFW_001) | [`CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45`](https://stellar.expert/explorer/public/contract/CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45) | `1cfa6745881012285b11bbc9f246c4752d4db22ae3fcf12c488fef625b993124` |
| Revenue distributor | [`CD5G6SFEJZOIADCGKFNZ3HPX3RCHHUVBQLJG3XRMGE3ENNTGWKEDSYJE`](https://stellar.expert/explorer/public/contract/CD5G6SFEJZOIADCGKFNZ3HPX3RCHHUVBQLJG3XRMGE3ENNTGWKEDSYJE) | `2b1b00bf60620c54ff0b068a883471a1fb5b1e8be5527c0bd7f68885683b0fc9` |

## What has to be pinned

A Soroban binary records the tools that built it, so a different version of
any of them gives a different hash for the same source.

| Input | Value | Where it is pinned |
|---|---|---|
| Rust compiler | 1.95.0 | `scripts/verify-deployed.sh` (`RUSTUP_TOOLCHAIN`) |
| stellar-cli | 26.0.0 | The script refuses any other version |
| Dependencies of the token and the distributor | `soroban-sdk` 26.1.1 | `Cargo.lock` |
| Dependencies of the sale | `soroban-sdk` 26.0.1 | `reproduce/sale-v2/Cargo.lock` |
| Build profile | `opt-level = "z"`, LTO, one codegen unit | `Cargo.toml` |

Build with `stellar contract build`, without `--optimize`.

### Why the sale has its own lock file

The sale contract was built and deployed on its own, before the token joined
this workspace. The token's dependencies then moved the workspace to
`soroban-sdk` 26.1, which changes the binary of the sale without any change to
its source. `reproduce/sale-v2/` keeps the workspace file and the lock file of
the original build; the script builds `contracts/sale` against them.

The source of the sale is the one in `contracts/sale`. A later deployment of
the sale from this workspace would use `soroban-sdk` 26.1 and have another
hash; this document would then list both.

## Stellar Expert's source validation

Stellar Expert can link a contract to its source repository. That validation
only recognises binaries produced by its own
[build workflow](https://github.com/stellar-expert/soroban-build-workflow),
which writes the repository address into the binary and builds with its own
tool versions. A binary built any other way cannot match, whatever its source.

The contracts on mainnet were not built by that workflow, so they do not carry
the link, and getting it would mean replacing the deployed binaries. The check above gives the same assurance without touching them.
A future deployment can go through the workflow from the start.
