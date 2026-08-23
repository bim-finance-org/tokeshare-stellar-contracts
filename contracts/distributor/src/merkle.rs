//! Merkle proof verification for revenue distributions.
//!
//! The operator computes each cycle's payout list off-chain and publishes only
//! the 32-byte root; every payout carries a proof that is re-verified here.
//!
//! ⚠️ This encoding is mirrored bit-for-bit by the TypeScript builder in the
//! tokeshare repo (`lib/stellar-merkle.ts`). The two implementations share a
//! parity test pinned to the same root constant: any change here MUST be
//! reflected there, and both fixtures re-generated together.
//!
//! Spec:
//!   leaf  = sha256(0x00 ‖ cycle_id u32 BE ‖ address strkey ASCII (56 bytes)
//!                       ‖ amount i128 BE (16 bytes))
//!   node  = sha256(0x01 ‖ min(a, b) ‖ max(a, b))     // byte-lexicographic
//!   tree  = leaves sorted ascending by hash; an unpaired trailing node is
//!           carried up unchanged (never duplicated)
//!
//! The 0x00/0x01 domain prefixes stop a 64-byte leaf payload from being
//! re-interpreted as an internal node; sorted node pairs make proofs
//! position-free, so `verify` needs no direction bits.

use soroban_sdk::{Address, Bytes, BytesN, Env, Vec};

const LEAF_PREFIX: u8 = 0x00;
const NODE_PREFIX: u8 = 0x01;

/// G... and C... strkeys are always 56 ASCII chars. `String::copy_into_slice`
/// panics on any other length, so a muxed (M...) address can never slip in.
const STRKEY_LENGTH: usize = 56;

/// Hashes one payout line. The address is encoded as its strkey ASCII bytes —
/// explicit and human-checkable, with no XDR framing to disagree on.
pub fn leaf_hash(env: &Env, cycle_id: u32, address: &Address, amount: i128) -> BytesN<32> {
    let mut strkey = [0u8; STRKEY_LENGTH];
    address.to_string().copy_into_slice(&mut strkey);

    let mut data = Bytes::new(env);
    data.push_back(LEAF_PREFIX);
    data.extend_from_array(&cycle_id.to_be_bytes());
    data.extend_from_array(&strkey);
    data.extend_from_array(&amount.to_be_bytes());
    env.crypto().sha256(&data).to_bytes()
}

/// Hashes an internal node from an unordered pair of children.
pub fn node_hash(env: &Env, a: &BytesN<32>, b: &BytesN<32>) -> BytesN<32> {
    let (lo, hi) = if a.to_array() <= b.to_array() { (a, b) } else { (b, a) };
    let mut data = Bytes::new(env);
    data.push_back(NODE_PREFIX);
    data.extend_from_array(&lo.to_array());
    data.extend_from_array(&hi.to_array());
    env.crypto().sha256(&data).to_bytes()
}

/// Recomputes the path from `leaf` through `proof`; true iff it lands on `root`.
pub fn verify(env: &Env, leaf: &BytesN<32>, proof: &Vec<BytesN<32>>, root: &BytesN<32>) -> bool {
    let mut acc = leaf.clone();
    for sibling in proof.iter() {
        acc = node_hash(env, &acc, &sibling);
    }
    acc == *root
}
