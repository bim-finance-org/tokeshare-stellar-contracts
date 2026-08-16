#![cfg(test)]

extern crate std;

use crate::merkle;
use soroban_sdk::{Address, BytesN, Env, String, Vec};
use std::vec::Vec as StdVec;

// ---------------------------------------------------------------------------
// Cross-language parity fixture.
//
// The SAME entries live in tokeshare's `lib/stellar-merkle.test.ts`, and both
// suites pin the SAME root. If either implementation drifts in encoding —
// prefixes, endianness, sorting, carry rule — its root changes and its parity
// test fails. Regenerate both pins together, never one side alone.
// ---------------------------------------------------------------------------

const CYCLE_ID: u32 = 3;

const ENTRIES: [(&str, i128); 6] = [
    ("GDISGKKBAA2S5ISUTNYHSQ5VN7X7O73JKALMBUHRHZE2XFZRF64R3EVL", 274_400_000),
    ("GCBHFIQNNXYC6AVKCFAC3I6EN3E2ZDNBIQ6RUSZDS2IMYVRXAWZH3OYZ", 171_500_000),
    ("GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN", 137_200_000),
    ("GCYG5OOZY4O2EZOY7OPT4FYY2XWZQ3WCX6M24CVWWHTV67ATKAVK77QC", 68_600_000),
    ("CC2MTI3REEQUMDJYOLQHK4D6GPGSTGPZOWH3G75SECSOTOH7L7GGLG5O", 6_860_000),
    ("CAFYUWC2U7GX4DNG6JRZLPYDNXDOLJNHP5RWVAMOTOA5QO75N4B56X45", 1),
];

/// Root computed by the TypeScript builder over the fixture above.
const EXPECTED_ROOT: &str = "320f924316b09f54f84933fe9dd86f155d3c5b0f992d8ccc2234169f3c083b64";

/// Proof emitted by the TypeScript builder for the CC2MTI… entry (6 860 000).
const TS_PROOF: [&str; 3] = [
    "11bd3a465109212a7ea0a224fd5ad08315e6b35f17f59d6523bd1d1072430090",
    "f4cd45c639aba4204b0b0b173c893ca326db999948c941db6a735c57e536c1a6",
    "b78614101591357209d7d1f1761bc2c23f337cd94d590bc2848db08512c36460",
];

// ---- helpers ---------------------------------------------------------------

fn addr(env: &Env, strkey: &str) -> Address {
    Address::from_string(&String::from_str(env, strkey))
}

fn hex32(env: &Env, hex: &str) -> BytesN<32> {
    fn nibble(c: u8) -> u8 {
        match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("bad hex"),
        }
    }
    let bytes = hex.as_bytes();
    assert_eq!(bytes.len(), 64);
    let mut out = [0u8; 32];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = (nibble(bytes[2 * i]) << 4) | nibble(bytes[2 * i + 1]);
    }
    BytesN::from_array(env, &out)
}

/// Test-only tree builder mirroring the TypeScript one: leaves sorted by hash,
/// unpaired trailing node carried up unchanged. Returns the root and one proof
/// per (sorted) leaf.
fn build_tree(env: &Env, leaves: &[BytesN<32>]) -> (BytesN<32>, StdVec<StdVec<BytesN<32>>>) {
    let mut sorted: StdVec<BytesN<32>> = leaves.to_vec();
    sorted.sort_by_key(|h| h.to_array());

    let mut proofs: StdVec<StdVec<BytesN<32>>> = sorted.iter().map(|_| StdVec::new()).collect();
    let mut positions: StdVec<usize> = (0..sorted.len()).collect();
    let mut level = sorted;
    while level.len() > 1 {
        let mut next = StdVec::new();
        for pair in level.chunks(2) {
            next.push(match pair {
                [a, b] => merkle::node_hash(env, a, b),
                [a] => a.clone(),
                _ => unreachable!(),
            });
        }
        for (leaf, pos) in positions.iter_mut().enumerate() {
            let sibling = *pos ^ 1;
            if sibling < level.len() {
                proofs[leaf].push(level[sibling].clone());
            }
            *pos /= 2;
        }
        level = next;
    }
    (level[0].clone(), proofs)
}

fn fixture_leaves(env: &Env) -> StdVec<BytesN<32>> {
    ENTRIES
        .iter()
        .map(|(strkey, amount)| merkle::leaf_hash(env, CYCLE_ID, &addr(env, strkey), *amount))
        .collect()
}

// ---- parity with the TypeScript builder ------------------------------------

#[test]
fn root_matches_the_typescript_builder() {
    let env = Env::default();
    let (root, _) = build_tree(&env, &fixture_leaves(&env));
    assert_eq!(root, hex32(&env, EXPECTED_ROOT));
}

#[test]
fn a_typescript_proof_verifies_on_chain() {
    let env = Env::default();
    let root = hex32(&env, EXPECTED_ROOT);
    let leaf = merkle::leaf_hash(&env, CYCLE_ID, &addr(&env, ENTRIES[4].0), ENTRIES[4].1);
    let mut proof = Vec::new(&env);
    for hex in TS_PROOF {
        proof.push_back(hex32(&env, hex));
    }
    assert!(merkle::verify(&env, &leaf, &proof, &root));
}

// ---- verify semantics ------------------------------------------------------

#[test]
fn every_rust_built_proof_verifies() {
    let env = Env::default();
    let leaves = fixture_leaves(&env);
    let (root, proofs) = build_tree(&env, &leaves);

    let mut sorted = leaves;
    sorted.sort_by_key(|h| h.to_array());
    for (leaf, proof) in sorted.iter().zip(proofs) {
        let mut p = Vec::new(&env);
        for h in proof {
            p.push_back(h);
        }
        assert!(merkle::verify(&env, leaf, &p, &root));
    }
}

#[test]
fn tampering_with_any_field_breaks_the_proof() {
    let env = Env::default();
    let root = hex32(&env, EXPECTED_ROOT);
    let mut proof = Vec::new(&env);
    for hex in TS_PROOF {
        proof.push_back(hex32(&env, hex));
    }
    let (strkey, amount) = ENTRIES[4];

    // Inflated amount.
    let leaf = merkle::leaf_hash(&env, CYCLE_ID, &addr(&env, strkey), amount + 1);
    assert!(!merkle::verify(&env, &leaf, &proof, &root));

    // Same proof replayed on another cycle.
    let leaf = merkle::leaf_hash(&env, CYCLE_ID + 1, &addr(&env, strkey), amount);
    assert!(!merkle::verify(&env, &leaf, &proof, &root));

    // Someone else's address on this line's proof.
    let leaf = merkle::leaf_hash(&env, CYCLE_ID, &addr(&env, ENTRIES[0].0), amount);
    assert!(!merkle::verify(&env, &leaf, &proof, &root));

    // Truncated proof.
    let mut short = Vec::new(&env);
    short.push_back(hex32(&env, TS_PROOF[0]));
    short.push_back(hex32(&env, TS_PROOF[1]));
    let leaf = merkle::leaf_hash(&env, CYCLE_ID, &addr(&env, strkey), amount);
    assert!(!merkle::verify(&env, &leaf, &short, &root));
}

#[test]
fn single_leaf_tree_root_is_the_leaf() {
    let env = Env::default();
    let leaf = merkle::leaf_hash(&env, 7, &addr(&env, ENTRIES[0].0), 42);
    let (root, proofs) = build_tree(&env, &[leaf.clone()]);
    assert_eq!(root, leaf);
    assert!(proofs[0].is_empty());
    assert!(merkle::verify(&env, &leaf, &Vec::new(&env), &root));
}
