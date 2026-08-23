#![cfg(test)]

extern crate std;

use crate::{merkle, Distributor, DistributorClient, Entry};
use soroban_sdk::testutils::{Address as _, Ledger};
use soroban_sdk::{token, Address, BytesN, Env, String, Vec};
use std::collections::BTreeMap;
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
    let (root, proofs) = build_tree(&env, core::slice::from_ref(&leaf));
    assert_eq!(root, leaf);
    assert!(proofs[0].is_empty());
    assert!(merkle::verify(&env, &leaf, &Vec::new(&env), &root));
}

// ===========================================================================
// Contract tests
// ===========================================================================

/// A comfortable default claim window (the test env starts at timestamp 0).
const EXPIRES: u64 = 1_000;

struct Setup<'a> {
    env: Env,
    admin: Address,
    dist: DistributorClient<'a>,
    pay: token::TokenClient<'a>,
}

/// Deploys a USDC test SAC and the distributor, and funds the admin.
fn setup(admin_pay: i128) -> Setup<'static> {
    let env = Env::default();
    env.mock_all_auths();

    let admin = Address::generate(&env);
    let pay_issuer = Address::generate(&env);
    let pay_sac = env.register_stellar_asset_contract_v2(pay_issuer);
    let pay = token::TokenClient::new(&env, &pay_sac.address());
    token::StellarAssetClient::new(&env, &pay_sac.address()).mint(&admin, &admin_pay);

    let dist_id = env.register(Distributor, (admin.clone(), pay_sac.address()));
    let dist = DistributorClient::new(&env, &dist_id);

    Setup { env, admin, dist, pay }
}

/// Off-chain side of a cycle, as the operator console will do it: build the
/// tree over the payout lines and hand back the root plus one proven [`Entry`]
/// per line (input order preserved).
fn plan(env: &Env, cycle_id: u32, lines: &[(Address, i128)]) -> (BytesN<32>, StdVec<Entry>) {
    let leaves: StdVec<BytesN<32>> = lines
        .iter()
        .map(|(holder, amount)| merkle::leaf_hash(env, cycle_id, holder, *amount))
        .collect();
    let (root, proofs) = build_tree(env, &leaves);

    let mut sorted = leaves.clone();
    sorted.sort_by_key(|h| h.to_array());
    let by_leaf: BTreeMap<[u8; 32], &StdVec<BytesN<32>>> =
        sorted.iter().map(|h| h.to_array()).zip(proofs.iter()).collect();

    let entries = lines
        .iter()
        .zip(leaves)
        .map(|((holder, amount), leaf)| {
            let mut proof = Vec::new(env);
            for h in by_leaf[&leaf.to_array()] {
                proof.push_back(h.clone());
            }
            Entry { holder: holder.clone(), amount: *amount, proof }
        })
        .collect();
    (root, entries)
}

fn holders(env: &Env, amounts: &[i128]) -> StdVec<(Address, i128)> {
    amounts.iter().map(|a| (Address::generate(env), *a)).collect()
}

fn to_soroban_vec(env: &Env, entries: &[Entry]) -> Vec<Entry> {
    let mut v = Vec::new(env);
    for e in entries {
        v.push_back(e.clone());
    }
    v
}

#[test]
fn push_pays_every_holder() {
    let s = setup(1_000);
    let token = Address::generate(&s.env);
    let lines = holders(&s.env, &[600, 300, 100]);
    let (root, entries) = plan(&s.env, s.dist.cycle_count(), &lines);

    let id = s.dist.create_cycle(&token, &1_000, &42, &root, &EXPIRES);
    assert_eq!(id, 0);
    assert_eq!(s.pay.balance(&s.admin), 0); // deposit pulled in
    assert_eq!(s.pay.balance(&s.dist.address), 1_000);

    let paid = s.dist.distribute_for(&id, &to_soroban_vec(&s.env, &entries));
    assert_eq!(paid, 1_000);
    for (holder, amount) in &lines {
        assert_eq!(s.pay.balance(holder), *amount);
        assert!(s.dist.is_paid(&id, holder));
    }
    assert_eq!(s.dist.unclaimed(&id), 0);
    assert_eq!(s.pay.balance(&s.dist.address), 0);
}

#[test]
fn push_skips_lines_already_paid() {
    let s = setup(1_000);
    let token = Address::generate(&s.env);
    let lines = holders(&s.env, &[600, 400]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&token, &1_000, &1, &root, &EXPIRES);

    let batch = to_soroban_vec(&s.env, &entries);
    assert_eq!(s.dist.distribute_for(&id, &batch), 1_000);
    // Overlapping re-run: nothing moves, nothing panics.
    assert_eq!(s.dist.distribute_for(&id, &batch), 0);
    assert_eq!(s.pay.balance(&lines[0].0), 600);
}

#[test]
#[should_panic(expected = "Error(Contract, #5)")]
fn push_aborts_on_a_tampered_line() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[600, 400]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    let mut tampered = entries.clone();
    tampered[1].amount += 1;
    s.dist.distribute_for(&id, &to_soroban_vec(&s.env, &tampered));
}

#[test]
fn claim_pays_the_holder_once() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[750, 250]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    let mine = &entries[0];
    let paid = s.dist.claim(&id, &mine.holder, &mine.amount, &mine.proof);
    assert_eq!(paid, 750);
    assert_eq!(s.pay.balance(&mine.holder), 750);
    assert!(s.dist.is_paid(&id, &mine.holder));
    assert_eq!(s.dist.unclaimed(&id), 250);
}

#[test]
#[should_panic(expected = "Error(Contract, #6)")]
fn claim_twice_is_rejected() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[750, 250]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    let mine = &entries[0];
    s.dist.claim(&id, &mine.holder, &mine.amount, &mine.proof);
    s.dist.claim(&id, &mine.holder, &mine.amount, &mine.proof);
}

#[test]
#[should_panic(expected = "Error(Contract, #5)")]
fn claim_with_an_inflated_amount_is_rejected() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[750, 250]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    let mine = &entries[0];
    s.dist.claim(&id, &mine.holder, &(mine.amount + 1), &mine.proof);
}

#[test]
#[should_panic(expected = "Error(Contract, #5)")]
fn a_proof_cannot_be_replayed_on_another_cycle() {
    let s = setup(2_000);
    let lines = holders(&s.env, &[600, 400]);

    let (root1, entries1) = plan(&s.env, 0, &lines);
    s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root1, &EXPIRES);
    let (root2, _) = plan(&s.env, 1, &lines);
    let id2 = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &2, &root2, &EXPIRES);

    // Same holder, same amount — but cycle 1's proof presented on cycle 2.
    let mine = &entries1[0];
    s.dist.claim(&id2, &mine.holder, &mine.amount, &mine.proof);
}

#[test]
#[should_panic(expected = "Error(Contract, #7)")]
fn an_overpromising_root_cannot_exceed_its_deposit() {
    // The root promises 60 + 60 = 120 but only 100 was deposited: the second
    // line must hit the solvency guard, whatever the proofs say.
    let s = setup(100);
    let lines = holders(&s.env, &[60, 60]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &100, &1, &root, &EXPIRES);

    s.dist.claim(&id, &entries[0].holder, &entries[0].amount, &entries[0].proof);
    s.dist.claim(&id, &entries[1].holder, &entries[1].amount, &entries[1].proof);
}

#[test]
#[should_panic(expected = "Error(Contract, #8)")]
fn claim_after_expiry_is_rejected() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[1_000]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    s.env.ledger().with_mut(|l| l.timestamp = EXPIRES);
    s.dist.claim(&id, &entries[0].holder, &entries[0].amount, &entries[0].proof);
}

#[test]
fn push_still_works_after_expiry_and_before_sweep() {
    // Expiry closes self-service claims; the operator settling a laggard is
    // deliberately still allowed until the sweep.
    let s = setup(1_000);
    let lines = holders(&s.env, &[1_000]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    s.env.ledger().with_mut(|l| l.timestamp = EXPIRES);
    assert_eq!(s.dist.distribute_for(&id, &to_soroban_vec(&s.env, &entries)), 1_000);
}

#[test]
#[should_panic(expected = "Error(Contract, #9)")]
fn sweep_before_expiry_is_rejected() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[1_000]);
    let (root, _) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);
    s.dist.sweep(&id, &s.admin);
}

#[test]
fn sweep_returns_the_remainder_and_closes_the_cycle() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[600, 400]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    // Only the first line gets paid; the second holder never shows up.
    s.dist.claim(&id, &entries[0].holder, &entries[0].amount, &entries[0].proof);

    s.env.ledger().with_mut(|l| l.timestamp = EXPIRES);
    assert_eq!(s.dist.sweep(&id, &s.admin), 400);
    assert_eq!(s.pay.balance(&s.admin), 400);
    assert_eq!(s.dist.unclaimed(&id), 0);
    assert!(s.dist.cycle(&id).swept);
}

#[test]
#[should_panic(expected = "Error(Contract, #10)")]
fn no_payout_after_the_sweep() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[600, 400]);
    let (root, entries) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    s.env.ledger().with_mut(|l| l.timestamp = EXPIRES);
    s.dist.sweep(&id, &s.admin);
    s.dist.distribute_for(&id, &to_soroban_vec(&s.env, &entries));
}

#[test]
#[should_panic(expected = "Error(Contract, #10)")]
fn sweep_twice_is_rejected() {
    let s = setup(1_000);
    let lines = holders(&s.env, &[1_000]);
    let (root, _) = plan(&s.env, 0, &lines);
    let id = s.dist.create_cycle(&Address::generate(&s.env), &1_000, &1, &root, &EXPIRES);

    s.env.ledger().with_mut(|l| l.timestamp = EXPIRES);
    s.dist.sweep(&id, &s.admin);
    s.dist.sweep(&id, &s.admin);
}

#[test]
fn cycles_are_independent_and_dense() {
    let s = setup(300);
    let token_a = Address::generate(&s.env);
    let token_b = Address::generate(&s.env);
    let lines = holders(&s.env, &[100]);

    let (root_a, _) = plan(&s.env, 0, &lines);
    let (root_b, entries_b) = plan(&s.env, 1, &lines);
    let a = s.dist.create_cycle(&token_a, &200, &1, &root_a, &EXPIRES);
    let b = s.dist.create_cycle(&token_b, &100, &2, &root_b, &EXPIRES);
    assert_eq!((a, b), (0, 1));
    assert_eq!(s.dist.cycle_count(), 2);
    assert_eq!(s.dist.cycle(&a).token, token_a);
    assert_eq!(s.dist.cycle(&b).token, token_b);

    // Paying cycle b leaves cycle a's accounting untouched.
    s.dist.claim(&b, &entries_b[0].holder, &entries_b[0].amount, &entries_b[0].proof);
    assert_eq!(s.dist.unclaimed(&a), 200);
    assert_eq!(s.dist.unclaimed(&b), 0);
}

#[test]
#[should_panic(expected = "Error(Contract, #2)")]
fn create_cycle_rejects_a_non_positive_total() {
    let s = setup(0);
    let (root, _) = plan(&s.env, 0, &holders(&s.env, &[1]));
    s.dist.create_cycle(&Address::generate(&s.env), &0, &1, &root, &EXPIRES);
}

#[test]
#[should_panic(expected = "Error(Contract, #3)")]
fn create_cycle_rejects_a_past_expiry() {
    let s = setup(100);
    s.env.ledger().with_mut(|l| l.timestamp = 50);
    let (root, _) = plan(&s.env, 0, &holders(&s.env, &[100]));
    s.dist.create_cycle(&Address::generate(&s.env), &100, &1, &root, &50);
}

#[test]
#[should_panic(expected = "Error(Contract, #4)")]
fn unknown_cycle_is_a_typed_error() {
    let s = setup(0);
    s.dist.cycle(&99);
}
