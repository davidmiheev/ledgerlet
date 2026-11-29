use sha2::{Digest, Sha256};

use crate::types::{Block, Hash};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChainTip {
    pub block_hash: Hash,
    pub height: u64,
}

impl ChainTip {
    pub fn empty() -> Self {
        Self {
            block_hash: [0; 32],
            height: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainValidationError {
    InvalidParent { expected: Hash, actual: Hash },
    InvalidHeight { expected: u64, actual: u64 },
    HeightOverflow,
}

pub fn validate_chain_batch(
    initial_tip: &ChainTip,
    blocks: &[Block],
) -> Result<ChainTip, ChainValidationError> {
    let mut tip = *initial_tip;
    for block in blocks {
        if block.header.previous_hash != tip.block_hash {
            return Err(ChainValidationError::InvalidParent {
                expected: tip.block_hash,
                actual: block.header.previous_hash,
            });
        }
        let expected_height = if tip == ChainTip::empty() && block.header.index == 0 {
            0
        } else {
            tip.height
                .checked_add(1)
                .ok_or(ChainValidationError::HeightOverflow)?
        };
        if block.header.index != expected_height {
            return Err(ChainValidationError::InvalidHeight {
                expected: expected_height,
                actual: block.header.index,
            });
        }
        tip = ChainTip {
            block_hash: block.hash(),
            height: block.header.index,
        };
    }
    Ok(tip)
}

pub fn batch_digest(blocks: &[Block]) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update(b"ledgerlet-batch-v1");
    hasher.update((blocks.len() as u64).to_be_bytes());
    for block in blocks {
        hasher.update(block.hash());
    }
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consensus::{mine_block, mine_genesis};

    #[test]
    fn empty_tip_accepts_a_complete_chain_from_genesis() {
        let genesis = mine_genesis(1, 0);
        let first = mine_block(&genesis, alloc::vec::Vec::new(), 2, 0);

        let tip = validate_chain_batch(&ChainTip::empty(), &[genesis, first.clone()]).unwrap();

        assert_eq!(tip.block_hash, first.hash());
        assert_eq!(tip.height, 1);
    }

    #[test]
    fn validates_batch_links_and_heights() {
        let genesis = mine_genesis(1, 0);
        let initial = ChainTip {
            block_hash: genesis.hash(),
            height: genesis.header.index,
        };
        let first = mine_block(&genesis, alloc::vec::Vec::new(), 2, 0);
        let second = mine_block(&first, alloc::vec::Vec::new(), 3, 0);

        let tip = validate_chain_batch(&initial, &[first, second.clone()]).unwrap();

        assert_eq!(tip.block_hash, second.hash());
        assert_eq!(tip.height, 2);
    }

    #[test]
    fn batch_digest_is_order_sensitive() {
        let genesis = mine_genesis(1, 0);
        let first = mine_block(&genesis, alloc::vec::Vec::new(), 2, 0);
        let second = mine_block(&first, alloc::vec::Vec::new(), 3, 0);

        assert_ne!(
            batch_digest(&[first.clone(), second.clone()]),
            batch_digest(&[second, first])
        );
    }
}
