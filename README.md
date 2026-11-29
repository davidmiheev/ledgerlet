# ledgerlet

A toy blockchain from scratch in Rust.

Part of a set of small Rust projects for learning how web3 works from the inside. This one is "Toy chain from scratch".

| | |
|---|---|
| Area | Foundations |
| Effort | 2 weekends |
| Route | Shortest route (core mechanisms) |
| Status | Core implementation complete |

## What you build

An account ledger with SHA-256 hash-linked blocks, a Merkle root per block, ed25519-signed transactions, a longest-chain rule and a small proof of work. Add a CLI node that mines and a second node that syncs from it.

## What you learn

Block anatomy, why hashes and signatures make history tamper-evident, what a state transition function is, and how forks resolve.

## Crates

[sha2](https://github.com/RustCrypto/hashes), [ed25519-dalek](https://github.com/dalek-cryptography/curve25519-dalek), [serde](https://github.com/serde-rs/serde), [tokio](https://github.com/tokio-rs/tokio).

## Read alongside

The Bitcoin whitepaper, then the validation rules in the rust-bitcoin docs.

## Done when

Two nodes agree on the chain, and editing an old block makes the other node reject it.

## Notes

- Keep the state transition function in its own pure module with no I/O. `zk-ledgerlet` reuses it as the proof target.
- The default crate features build the CLI/network node. `cargo check --no-default-features` builds the `no_std` ledger core.

## Run

```sh
cargo run -- init --chain node1.json --difficulty 8
cargo run -- mine --chain node1.json --count 2 --difficulty 8
cargo run -- serve --chain node1.json --listen 127.0.0.1:9000
```

In another shell:

```sh
cargo run -- sync --chain node2.json --peer 127.0.0.1:9000
cargo run -- validate --chain node2.json
```

## Plan

See [PLAN.md](PLAN.md) for the milestones.
