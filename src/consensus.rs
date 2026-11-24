use thiserror::Error;

use crate::hashing::{initial_accounts_root, validate_parent_linkage, ChainLinkError};
use crate::merkle::{merkle_root, validate_merkle_roots, MerkleRootError};
use crate::state::{LedgerState, StateTransitionError};
use crate::types::{Account, Block, BlockHeader, Hash, Transaction};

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
    mine_genesis_with_accounts(timestamp, difficulty, Vec::new())
}

pub fn mine_genesis_with_accounts(
    timestamp: u64,
    difficulty: u8,
    mut initial_accounts: Vec<Account>,
) -> Block {
    initial_accounts.sort_by_key(|account| account.public_key);
    let mut block = Block::genesis(timestamp, difficulty);
    block.header.accounts_root = initial_accounts_root(&initial_accounts);
    block.initial_accounts = initial_accounts;
    mine_in_place(&mut block);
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
            accounts_root: [0; 32],
            timestamp,
            nonce: 0,
            difficulty,
        },
        transactions,
        initial_accounts: Vec::new(),
    };
    mine_in_place(&mut block);
    block
}

fn mine_in_place(block: &mut Block) {
    while !meets_difficulty(&block.hash(), block.header.difficulty) {
        block.header.nonce = block
            .header
            .nonce
            .checked_add(1)
            .expect("proof-of-work nonce overflowed");
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConsensusError {
    #[error(transparent)]
    Linkage(#[from] ChainLinkError),
    #[error(transparent)]
    MerkleRoot(#[from] MerkleRootError),
    #[error(transparent)]
    State(#[from] StateTransitionError),
    #[error("block at chain position {index} does not satisfy difficulty {difficulty}")]
    InvalidProofOfWork { index: usize, difficulty: u8 },
    #[error("block at chain position {index} uses difficulty {actual}, below required minimum {required}")]
    BelowMinimumDifficulty {
        index: usize,
        actual: u8,
        required: u8,
    },
    #[error("genesis block has incorrect initial accounts root")]
    IncorrectInitialAccountsRoot,
    #[error("block at chain position {index} must not contain initial accounts")]
    UnexpectedInitialAccounts { index: usize },
}

pub fn validate_consensus(chain: &[Block]) -> Result<(), ConsensusError> {
    validate_consensus_with_min_difficulty(chain, 0)
}

pub fn validate_consensus_with_min_difficulty(
    chain: &[Block],
    minimum_difficulty: u8,
) -> Result<(), ConsensusError> {
    validate_parent_linkage(chain)?;
    validate_merkle_roots(chain)?;
    validate_initial_account_commitments(chain)?;

    for (index, block) in chain.iter().enumerate() {
        if block.header.difficulty < minimum_difficulty {
            return Err(ConsensusError::BelowMinimumDifficulty {
                index,
                actual: block.header.difficulty,
                required: minimum_difficulty,
            });
        }
        if !meets_difficulty(&block.hash(), block.header.difficulty) {
            return Err(ConsensusError::InvalidProofOfWork {
                index,
                difficulty: block.header.difficulty,
            });
        }
    }

    LedgerState::validate_chain(chain)?;
    Ok(())
}

fn validate_initial_account_commitments(chain: &[Block]) -> Result<(), ConsensusError> {
    let genesis = chain
        .first()
        .expect("linkage validation rejects empty chains");
    if genesis.header.accounts_root != initial_accounts_root(&genesis.initial_accounts) {
        return Err(ConsensusError::IncorrectInitialAccountsRoot);
    }
    for (index, block) in chain.iter().enumerate().skip(1) {
        if !block.initial_accounts.is_empty() || block.header.accounts_root != [0; 32] {
            return Err(ConsensusError::UnexpectedInitialAccounts { index });
        }
    }
    Ok(())
}

pub fn select_longest_valid_chain<'a>(
    chains: impl IntoIterator<Item = &'a [Block]>,
) -> Option<&'a [Block]> {
    select_longest_valid_chain_with_min_difficulty(chains, 0)
}

pub fn select_longest_valid_chain_with_min_difficulty<'a>(
    chains: impl IntoIterator<Item = &'a [Block]>,
    minimum_difficulty: u8,
) -> Option<&'a [Block]> {
    chains
        .into_iter()
        .filter(|chain| validate_consensus_with_min_difficulty(chain, minimum_difficulty).is_ok())
        .max_by_key(|chain| chain.len())
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::types::Transaction;

    fn mined_chain(length: usize, difficulty: u8) -> Vec<Block> {
        let genesis = mine_genesis(1, difficulty);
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
    fn consensus_validation_enforces_configured_minimum_difficulty() {
        let chain = mined_chain(2, 0);

        assert_eq!(
            validate_consensus_with_min_difficulty(&chain, 1),
            Err(ConsensusError::BelowMinimumDifficulty {
                index: 0,
                actual: 0,
                required: 1,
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

    #[test]
    fn validates_genesis_accounts_and_transaction_state() {
        let alice_key = SigningKey::from_bytes(&[1; 32]);
        let alice = alice_key.verifying_key().to_bytes();
        let mut alice_account = Account::new(alice);
        alice_account.balance = 100;
        let genesis = mine_genesis_with_accounts(1, 0, vec![alice_account]);
        let transaction = Transaction::sign([2; 32], 30, 0, &alice_key);
        let first = mine_block(&genesis, vec![transaction], 2, 0);
        let chain = vec![genesis, first];

        assert_eq!(validate_consensus(&chain), Ok(()));
        let state = LedgerState::validate_chain(&chain).unwrap();
        assert_eq!(state.account(&alice).unwrap().balance, 70);
    }

    #[test]
    fn rejects_unauthorized_or_unfunded_transactions() {
        let alice_key = SigningKey::from_bytes(&[1; 32]);
        let alice = alice_key.verifying_key().to_bytes();
        let mut alice_account = Account::new(alice);
        alice_account.balance = 10;
        let genesis = mine_genesis_with_accounts(1, 0, vec![alice_account]);
        let transaction = Transaction::sign([2; 32], 30, 0, &alice_key);
        let first = mine_block(&genesis, vec![transaction], 2, 0);
        let chain = vec![genesis, first];

        assert!(matches!(
            validate_consensus(&chain),
            Err(ConsensusError::State(
                StateTransitionError::InsufficientFunds { .. }
            ))
        ));
    }

    #[test]
    fn rejects_incorrect_initial_accounts_root() {
        let mut chain = mined_chain(1, 0);
        chain[0].initial_accounts.push(Account::new([1; 32]));

        assert_eq!(
            validate_consensus(&chain),
            Err(ConsensusError::IncorrectInitialAccountsRoot)
        );
    }
}
