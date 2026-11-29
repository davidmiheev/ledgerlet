# Plan: Toy chain from scratch

Area: Foundations. Effort: 2 weekends (a weekend is about 12 to 16 hours). On the shortest route.

## Goal

An account ledger with SHA-256 hash-linked blocks, a Merkle root per block, ed25519-signed transactions, a longest-chain rule and a small proof of work. Add a CLI node that mines and a second node that syncs from it.

## Milestones

- [x] Define `Account`, `Transaction`, `Block` and `BlockHeader` types with serde encoding.
- [x] Hash blocks with SHA-256 and link each header to its parent.
- [x] Compute a Merkle root over each block's transactions.
- [x] Sign transactions with ed25519 and verify signatures and nonces.
- [x] Write the state transition function: apply a block to the ledger and reject invalid ones.
- [x] Add the longest-chain rule and a small proof of work.
- [x] Build the CLI node that mines blocks and keeps the chain on disk.
- [x] Add a second node that syncs the chain from the first over TCP.
- [x] Tamper test: edit an old block and confirm the other node rejects the chain.

## Done when

Two nodes agree on the chain, and editing an old block makes the other node reject it.

## Crates

- [sha2](https://github.com/RustCrypto/hashes)
- [ed25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek)
- [serde](https://github.com/serde-rs/serde)
- [tokio](https://github.com/tokio-rs/tokio)

## Read alongside

The Bitcoin whitepaper, then the validation rules in the rust-bitcoin docs.

## Notes

- Keep the state transition function in its own pure module with no I/O. `zk-ledgerlet` reuses it as the proof target.
- Build with default features for the CLI node. Build with `--no-default-features` for the `no_std` ledger core used as a proof target.

## Log

Write down what surprised you, what broke and what you would change.
