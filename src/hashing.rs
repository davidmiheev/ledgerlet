use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::types::{Account, Block, BlockHeader, Hash, Transaction};

pub fn sha256(bytes: &[u8]) -> Hash {
    Sha256::digest(bytes).into()
}

pub fn hash_serde<T: Serialize>(value: &T) -> Hash {
    let encoded = serde_json::to_vec(value).expect("ledger types must serialize");
    sha256(&encoded)
}

impl Transaction {
    pub fn hash(&self) -> Hash {
        let mut hasher = Sha256::new();
        hasher.update(b"ledgerlet-transaction-v1");
        hasher.update(self.signing_bytes());
        hasher.update(self.signature);
        hasher.finalize().into()
    }
}

pub fn hash_transaction(transaction: &Transaction) -> Hash {
    transaction.hash()
}

pub fn initial_accounts_root(accounts: &[Account]) -> Hash {
    if accounts.is_empty() {
        return [0; 32];
    }
    let mut canonical = accounts.to_vec();
    canonical.sort_by_key(|account| account.public_key);
    let encoded = serde_json::to_vec(&canonical).expect("accounts must serialize");
    let mut preimage = b"ledgerlet:initial-accounts:".to_vec();
    preimage.extend_from_slice(&encoded);
    sha256(&preimage)
}

pub fn hash_header(header: &BlockHeader) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(b"ledgerlet-header-v1");
    hasher.update(header.index.to_be_bytes());
    hasher.update(header.previous_hash);
    hasher.update(header.merkle_root);
    hasher.update(header.accounts_root);
    hasher.update(header.timestamp.to_be_bytes());
    hasher.update(header.nonce.to_be_bytes());
    hasher.update([header.difficulty]);
    hasher.finalize().into()
}

impl Block {
    pub fn hash(&self) -> Hash {
        hash_header(&self.header)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ChainLinkError {
    #[error("chain is empty")]
    EmptyChain,
    #[error("genesis block must have index 0")]
    InvalidGenesisIndex,
    #[error("genesis block must not reference a parent")]
    InvalidGenesisParent,
    #[error("block {index} has non-sequential index")]
    NonSequentialIndex { index: usize },
    #[error("block {index} does not link to its parent hash")]
    BrokenParentLink { index: usize },
}

pub fn validate_parent_linkage(chain: &[Block]) -> Result<(), ChainLinkError> {
    let genesis = chain.first().ok_or(ChainLinkError::EmptyChain)?;
    if genesis.header.index != 0 {
        return Err(ChainLinkError::InvalidGenesisIndex);
    }
    if genesis.header.previous_hash != [0; 32] {
        return Err(ChainLinkError::InvalidGenesisParent);
    }

    for index in 1..chain.len() {
        let previous = &chain[index - 1];
        let block = &chain[index];
        if block.header.index != previous.header.index + 1 {
            return Err(ChainLinkError::NonSequentialIndex { index });
        }
        if block.header.previous_hash != previous.hash() {
            return Err(ChainLinkError::BrokenParentLink { index });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child(parent: &Block) -> Block {
        Block {
            header: BlockHeader {
                index: parent.header.index + 1,
                previous_hash: parent.hash(),
                merkle_root: [0; 32],
                accounts_root: [0; 32],
                timestamp: parent.header.timestamp + 1,
                nonce: 0,
                difficulty: parent.header.difficulty,
            },
            transactions: Vec::new(),
            initial_accounts: Vec::new(),
        }
    }

    #[test]
    fn hashes_are_sha256_and_blocks_link_to_parents() {
        assert_eq!(
            sha256(b"abc"),
            [
                186, 120, 22, 191, 143, 1, 207, 234, 65, 65, 64, 222, 93, 174, 34, 35, 176, 3, 97,
                163, 150, 23, 122, 156, 180, 16, 255, 97, 242, 0, 21, 173
            ]
        );

        let genesis = Block::genesis(1, 0);
        let first = child(&genesis);
        let second = child(&first);
        let chain = vec![genesis, first, second];

        assert_eq!(chain[1].header.previous_hash, chain[0].hash());
        assert_eq!(chain[2].header.previous_hash, chain[1].hash());
        assert_eq!(validate_parent_linkage(&chain), Ok(()));
    }

    #[test]
    fn tampering_with_parent_hash_breaks_linkage() {
        let genesis = Block::genesis(1, 0);
        let mut first = child(&genesis);
        first.header.previous_hash[0] ^= 1;

        assert_eq!(
            validate_parent_linkage(&[genesis, first]),
            Err(ChainLinkError::BrokenParentLink { index: 1 })
        );
    }
}
