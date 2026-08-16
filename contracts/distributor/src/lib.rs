#![no_std]

//! Tokeshare revenue distributor — one global contract for every tokenized
//! asset. The operator deposits a cycle's USDC and publishes the Merkle root
//! of its payout list; payouts are then pushed in batches (`distribute_for`)
//! or claimed individually, each line verified against the root.
//!
//! The Merkle spec and its cross-language parity contract live in [`merkle`].

pub mod merkle;

#[cfg(test)]
mod test;
