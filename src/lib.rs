#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod auth;
pub mod batch;
pub mod consensus;
pub mod hashing;
pub mod merkle;
pub mod state;
pub mod types;

#[cfg(feature = "std")]
pub mod network;
#[cfg(feature = "std")]
pub mod storage;

pub use auth::{validate_nonce, NonceError, TransactionAuthError};
pub use batch::{batch_digest, validate_chain_batch, ChainTip, ChainValidationError};
pub use consensus::{
    meets_difficulty, mine_block, mine_genesis, mine_genesis_with_accounts,
    select_longest_valid_chain, select_longest_valid_chain_with_min_difficulty, validate_consensus,
    validate_consensus_with_min_difficulty, ConsensusError,
};
pub use hashing::{
    hash_header, hash_transaction, initial_accounts_root, sha256, validate_parent_linkage,
    ChainLinkError,
};
pub use merkle::{merkle_root, validate_merkle_roots, MerkleRootError};
pub use state::{LedgerState, StateTransitionError};
pub use types::{Account, Block, BlockHeader, Hash, PublicKeyBytes, SignatureBytes, Transaction};

#[cfg(feature = "std")]
pub use network::{fetch_chain, serve_chain, serve_static_chain, synchronize_chain, NetworkError};
#[cfg(feature = "std")]
pub use storage::{load_chain, save_chain, save_chain_if_tip_matches, StorageError};
