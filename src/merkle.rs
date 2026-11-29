use alloc::vec::Vec;

use thiserror::Error;

use crate::hashing::{hash_transaction, sha256};
use crate::types::{Block, Hash, Transaction};

pub fn merkle_root(transactions: &[Transaction]) -> Hash {
    if transactions.is_empty() {
        return [0; 32];
    }

    let mut level: Vec<Hash> = transactions
        .iter()
        .map(|transaction| {
            let mut preimage = b"ledgerlet:leaf:".to_vec();
            preimage.extend_from_slice(&hash_transaction(transaction));
            sha256(&preimage)
        })
        .collect();
    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        for pair in level.chunks(2) {
            let left = pair[0];
            let right = *pair.get(1).unwrap_or(&left);
            let mut preimage = b"ledgerlet:node:".to_vec();
            preimage.extend_from_slice(&left);
            preimage.extend_from_slice(&right);
            next.push(sha256(&preimage));
        }
        level = next;
    }

    let mut preimage = b"ledgerlet:root:".to_vec();
    preimage.extend_from_slice(&(transactions.len() as u64).to_be_bytes());
    preimage.extend_from_slice(&level[0]);
    sha256(&preimage)
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum MerkleRootError {
    #[error("block {index} has incorrect merkle root")]
    IncorrectRoot { index: usize },
}

pub fn validate_merkle_roots(chain: &[Block]) -> Result<(), MerkleRootError> {
    for (index, block) in chain.iter().enumerate() {
        if block.header.merkle_root != merkle_root(&block.transactions) {
            return Err(MerkleRootError::IncorrectRoot { index });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Transaction;

    fn transaction(seed: u8) -> Transaction {
        Transaction {
            from: [seed; 32],
            to: [seed + 1; 32],
            amount: seed as u64,
            nonce: seed as u64,
            signature: [seed; 64],
        }
    }

    #[test]
    fn empty_merkle_root_is_zero() {
        assert_eq!(merkle_root(&[]), [0; 32]);
    }

    #[test]
    fn one_transaction_root_is_domain_separated() {
        let transaction = transaction(1);
        assert_ne!(
            merkle_root(std::slice::from_ref(&transaction)),
            hash_transaction(&transaction)
        );
    }

    #[test]
    fn merkle_root_commitment_includes_transaction_count() {
        let three = vec![transaction(1), transaction(2), transaction(3)];
        let padded_equivalent = vec![
            transaction(1),
            transaction(2),
            transaction(3),
            transaction(3),
        ];

        assert_ne!(merkle_root(&three), merkle_root(&padded_equivalent));
    }

    #[test]
    fn merkle_root_changes_when_a_transaction_changes() {
        let transactions = vec![transaction(1), transaction(3), transaction(5)];
        let mut tampered = transactions.clone();
        tampered[1].amount += 1;

        assert_ne!(merkle_root(&transactions), merkle_root(&tampered));
    }

    #[test]
    fn validate_merkle_roots_accepts_correct_root_and_rejects_tampering() {
        let transactions = vec![transaction(1), transaction(3), transaction(5)];
        let mut block = Block::genesis(1, 0);
        block.transactions = transactions;
        block.header.merkle_root = merkle_root(&block.transactions);
        let chain = vec![block];

        assert_eq!(validate_merkle_roots(&chain), Ok(()));

        let mut tampered_chain = chain;
        tampered_chain[0].transactions[0].amount += 1;
        assert_eq!(
            validate_merkle_roots(&tampered_chain),
            Err(MerkleRootError::IncorrectRoot { index: 0 })
        );
    }
}
