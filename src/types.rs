use alloc::vec::Vec;

use serde::{Deserialize, Serialize};
use serde_big_array::BigArray;

use crate::merkle::merkle_root;

pub type Hash = [u8; 32];
pub type PublicKeyBytes = [u8; 32];
pub type SignatureBytes = [u8; 64];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub public_key: PublicKeyBytes,
    pub balance: u64,
    pub nonce: u64,
}

impl Account {
    pub fn new(public_key: PublicKeyBytes, balance: u64) -> Self {
        Self {
            public_key,
            balance,
            nonce: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub from: PublicKeyBytes,
    pub to: PublicKeyBytes,
    pub amount: u64,
    pub nonce: u64,
    #[serde(with = "BigArray")]
    pub signature: SignatureBytes,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockHeader {
    pub index: u64,
    pub previous_hash: Hash,
    pub merkle_root: Hash,
    pub accounts_root: Hash,
    pub timestamp: u64,
    pub nonce: u64,
    pub difficulty: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub header: BlockHeader,
    pub transactions: Vec<Transaction>,
    pub initial_accounts: Vec<Account>,
}

impl Block {
    pub fn genesis(timestamp: u64, difficulty: u8) -> Self {
        Self {
            header: BlockHeader {
                index: 0,
                previous_hash: [0; 32],
                merkle_root: merkle_root(&[]),
                accounts_root: [0; 32],
                timestamp,
                nonce: 0,
                difficulty,
            },
            transactions: Vec::new(),
            initial_accounts: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_types_serde_round_trip() {
        let account = Account::new([1; 32], 0);
        let transaction = Transaction {
            from: account.public_key,
            to: [2; 32],
            amount: 10,
            nonce: 1,
            signature: [3; 64],
        };
        let mut block = Block::genesis(123, 1);
        block.transactions.push(transaction);

        let encoded = serde_json::to_vec(&block).unwrap();
        let decoded: Block = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded, block);
    }
}
