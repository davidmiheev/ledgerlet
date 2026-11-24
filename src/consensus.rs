use thiserror::Error;

use crate::hashing::{validate_parent_linkage, ChainLinkError};
use crate::merkle::{merkle_root, validate_merkle_roots, MerkleRootError};
use crate::types::{Block, BlockHeader, Hash, Transaction};

pub fn meets_difficulty(hash: &Hash, difficulty: u8) -> bool {
    let zero_bits = hash.iter().take_while(|byte| **byte == 0).count() * 8
        + hash
            .iter()
            .find(|byte| **byte != 0)
            .map(|byte| byte.leading_zeros() as usize)
            .unwrap_or(0);
    zero_bits >= difficulty as usize
}

pub fn mine_genesis(timestamp: u64, difficulty: u8) -> Block {
    let mut block = Block::genesis(timestamp, difficulty);
    while !meets_difficulty(&block.hash(), difficulty) {
        block.header.nonce = block
            .header
            .nonce
            .checked_add(1)
            .expect("proof-of-work nonce overflowed");
    }
    block
}

pub fn mine_block(
    previous: &Block,
    transactions: Vec<Transaction>,
    timestamp: u64,
    difficulty: u8,
) -> Block {
    let merkle_root = merkle_root(&transactions);
    let mut block = Block {
        header: BlockHeader {
            index: previous.header.index + 1,
            previous_hash: previous.hash(),
            merkle_root,
            timestamp,
            nonce: 0,
            difficulty,
        },
        transactions,
    };

    while !meets_difficulty(&block.hash(), difficulty) {
        block.header.nonce = block
            .header
            .nonce
            .checked_add(1)
            .expect("proof-of-work nonce overflowed");
    }
    block
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConsensusError {
    #[error(transparent)]
    Linkage(#[from] ChainLinkError),
    #[error(transparent)]
    MerkleRoot(#[from] MerkleRootError),
    #[error("block at chain position {index} does not satisfy difficulty {difficulty}")]
    InvalidProofOfWork { index: usize, difficulty: u8 },
}

pub fn validate_consensus(chain: &[Block]) -> Result<(), ConsensusError> {
    validate_parent_linkage(chain)?;
    validate_merkle_roots(chain)?;
    for (index, block) in chain.iter().enumerate() {
        if !meets_difficulty(&block.hash(), block.header.difficulty) {
            return Err(ConsensusError::InvalidProofOfWork {
                index,
                difficulty: block.header.difficulty,
            });
        }
    }
    Ok(())
}

pub fn select_longest_valid_chain<'a>(
    chains: impl IntoIterator<Item = &'a [Block]>,
) -> Option<&'a [Block]> {
    chains
        .into_iter()
        .filter(|chain| validate_consensus(chain).is_ok())
        .max_by_key(|chain| chain.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mined_chain(length: usize, difficulty: u8) -> Vec<Block> {
        let genesis = Block::genesis(1, difficulty);
        let mut chain = vec![genesis];
        while chain.len() < length {
            let previous = chain.last().unwrap();
            let timestamp = previous.header.timestamp + 1;
            chain.push(mine_block(previous, Vec::new(), timestamp, difficulty));
        }
        chain
    }

    #[test]
    fn mined_block_meets_difficulty() {
        let genesis = Block::genesis(1, 8);
        let block = mine_block(&genesis, Vec::new(), 2, 8);

        assert!(meets_difficulty(&block.hash(), 8));
    }

    #[test]
    fn consensus_validation_rejects_insufficient_work() {
        let mut chain = mined_chain(2, 0);
        chain[1].header.difficulty = 32;

        assert_eq!(
            validate_consensus(&chain),
            Err(ConsensusError::InvalidProofOfWork {
                index: 1,
                difficulty: 32,
            })
        );
    }

    #[test]
    fn longest_valid_chain_wins() {
        let short = mined_chain(2, 0);
        let long = mined_chain(3, 0);

        let selected = select_longest_valid_chain([short.as_slice(), long.as_slice()]).unwrap();
        assert_eq!(selected.len(), 3);
    }

    #[test]
    fn invalid_longer_chain_does_not_win() {
        let short = mined_chain(2, 0);
        let mut invalid_long = mined_chain(3, 0);
        invalid_long[2].header.previous_hash[0] ^= 1;

        let selected =
            select_longest_valid_chain([short.as_slice(), invalid_long.as_slice()]).unwrap();
        assert_eq!(selected.len(), 2);
    }
}
