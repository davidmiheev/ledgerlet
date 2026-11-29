#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_big_array::BigArray;
use sha2::{Digest, Sha256};

pub type Hash = [u8; 32];
pub type PublicKey = [u8; 32];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub public_key: PublicKey,
    pub balance: u64,
    pub nonce: u64,
}

impl Account {
    pub fn new(public_key: PublicKey, balance: u64) -> Self {
        Self {
            public_key,
            balance,
            nonce: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub from: PublicKey,
    pub to: PublicKey,
    pub amount: u64,
    pub nonce: u64,
    #[serde(with = "BigArray")]
    pub signature: [u8; 64],
}

impl Transaction {
    pub const SIGNING_LEN: usize = 32 + 32 + 8 + 8;

    pub fn signing_bytes(&self) -> [u8; Self::SIGNING_LEN] {
        let mut bytes = [0u8; Self::SIGNING_LEN];
        bytes[..32].copy_from_slice(&self.from);
        bytes[32..64].copy_from_slice(&self.to);
        bytes[64..72].copy_from_slice(&self.amount.to_be_bytes());
        bytes[72..80].copy_from_slice(&self.nonce.to_be_bytes());
        bytes
    }

    pub fn hash(&self) -> Hash {
        let mut hasher = Sha256::new();
        hasher.update(b"ledgerlet-transaction-v1");
        hasher.update(self.signing_bytes());
        hasher.update(self.signature);
        hasher.finalize().into()
    }

    pub fn verify_signature(&self) -> bool {
        let Ok(key) = VerifyingKey::from_bytes(&self.from) else {
            return false;
        };
        let signature = Signature::from_bytes(&self.signature);
        key.verify_strict(&self.signing_bytes(), &signature).is_ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockHeader {
    pub parent_hash: Hash,
    pub height: u64,
    pub timestamp: u64,
    pub merkle_root: Hash,
}

impl BlockHeader {
    pub fn hash(&self) -> Hash {
        let mut hasher = Sha256::new();
        hasher.update(b"ledgerlet-header-v1");
        hasher.update(self.parent_hash);
        hasher.update(self.height.to_be_bytes());
        hasher.update(self.timestamp.to_be_bytes());
        hasher.update(self.merkle_root);
        hasher.finalize().into()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    pub header: BlockHeader,
    pub transactions: Vec<Transaction>,
}

impl Block {
    pub fn new(
        parent_hash: Hash,
        height: u64,
        timestamp: u64,
        transactions: Vec<Transaction>,
    ) -> Self {
        let merkle_root = merkle_root(&transactions);
        Self {
            header: BlockHeader {
                parent_hash,
                height,
                timestamp,
                merkle_root,
            },
            transactions,
        }
    }

    pub fn hash(&self) -> Hash {
        self.header.hash()
    }

    pub fn has_valid_merkle_root(&self) -> bool {
        self.header.merkle_root == merkle_root(&self.transactions)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerState {
    pub accounts: BTreeMap<PublicKey, Account>,
}

impl LedgerState {
    pub fn apply_block(&self, block: &Block) -> Result<Self, ApplyError> {
        if !block.has_valid_merkle_root() {
            return Err(ApplyError::InvalidMerkleRoot);
        }

        let mut next = self.clone();
        for transaction in &block.transactions {
            next.apply_transaction(transaction)?;
        }
        Ok(next)
    }

    pub fn apply_transaction(&mut self, transaction: &Transaction) -> Result<(), ApplyError> {
        if !transaction.verify_signature() {
            return Err(ApplyError::InvalidSignature);
        }

        let Some((sender_balance, sender_nonce)) = self
            .accounts
            .get(&transaction.from)
            .map(|sender| (sender.balance, sender.nonce))
        else {
            return Err(ApplyError::UnknownSender);
        };

        let expected_nonce = sender_nonce
            .checked_add(1)
            .ok_or(ApplyError::NonceOverflow)?;
        if transaction.nonce != expected_nonce {
            return Err(ApplyError::InvalidNonce {
                expected: expected_nonce,
                actual: transaction.nonce,
            });
        }
        if sender_balance < transaction.amount {
            return Err(ApplyError::InsufficientBalance);
        }

        let is_self_transfer = transaction.from == transaction.to;
        if !is_self_transfer {
            let recipient_balance = self
                .accounts
                .get(&transaction.to)
                .map(|recipient| recipient.balance)
                .unwrap_or(0);
            recipient_balance
                .checked_add(transaction.amount)
                .ok_or(ApplyError::BalanceOverflow)?;
        }

        let sender = self
            .accounts
            .get_mut(&transaction.from)
            .expect("sender exists");
        sender.nonce = expected_nonce;
        if is_self_transfer {
            return Ok(());
        }

        sender.balance -= transaction.amount;
        let recipient = self
            .accounts
            .entry(transaction.to)
            .or_insert_with(|| Account::new(transaction.to, 0));
        recipient.balance += transaction.amount;
        Ok(())
    }

    pub fn account(&self, public_key: &PublicKey) -> Option<&Account> {
        self.accounts.get(public_key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
        if block.header.parent_hash != tip.block_hash {
            return Err(ChainValidationError::InvalidParent {
                expected: tip.block_hash,
                actual: block.header.parent_hash,
            });
        }
        let expected_height = tip
            .height
            .checked_add(1)
            .ok_or(ChainValidationError::HeightOverflow)?;
        if block.header.height != expected_height {
            return Err(ChainValidationError::InvalidHeight {
                expected: expected_height,
                actual: block.header.height,
            });
        }
        tip = ChainTip {
            block_hash: block.hash(),
            height: block.header.height,
        };
    }
    Ok(tip)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyError {
    InvalidMerkleRoot,
    InvalidSignature,
    UnknownSender,
    InvalidNonce { expected: u64, actual: u64 },
    InsufficientBalance,
    NonceOverflow,
    BalanceOverflow,
}

pub fn merkle_root(transactions: &[Transaction]) -> Hash {
    let tree_root = if transactions.is_empty() {
        Sha256::digest(b"ledgerlet-empty-merkle-v1").into()
    } else {
        let mut level: Vec<Hash> = transactions
            .iter()
            .map(|tx| leaf_hash(&tx.hash()))
            .collect();
        while level.len() > 1 {
            let mut next = Vec::with_capacity((level.len() + 1) / 2);
            for pair in level.chunks(2) {
                let left = pair[0];
                let right = pair.get(1).copied().unwrap_or(left);
                next.push(node_hash(&left, &right));
            }
            level = next;
        }
        level[0]
    };

    let mut hasher = Sha256::new();
    hasher.update(b"ledgerlet-merkle-root-v1");
    hasher.update((transactions.len() as u64).to_be_bytes());
    hasher.update(tree_root);
    hasher.finalize().into()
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

fn leaf_hash(transaction_hash: &Hash) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update([0]);
    hasher.update(transaction_hash);
    hasher.finalize().into()
}

fn node_hash(left: &Hash, right: &Hash) -> Hash {
    let mut hasher = Sha256::new();
    hasher.update([1]);
    hasher.update(left);
    hasher.update(right);
    hasher.finalize().into()
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use alloc::vec;
    use ed25519_dalek::{Signer, SigningKey};

    fn signing_key(byte: u8) -> SigningKey {
        SigningKey::from_bytes(&[byte; 32])
    }

    fn signed_transfer(from: &SigningKey, to: &SigningKey, amount: u64, nonce: u64) -> Transaction {
        let mut transaction = Transaction {
            from: from.verifying_key().to_bytes(),
            to: to.verifying_key().to_bytes(),
            amount,
            nonce,
            signature: [0; 64],
        };
        transaction.signature = from.sign(&transaction.signing_bytes()).to_bytes();
        transaction
    }

    fn block_with_transactions(transactions: Vec<Transaction>) -> Block {
        Block::new([0; 32], 1, 1, transactions)
    }

    #[test]
    fn applies_signed_transfers_and_nonces() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let mut state = LedgerState::default();
        state.accounts.insert(
            alice.verifying_key().to_bytes(),
            Account::new(alice.verifying_key().to_bytes(), 100),
        );

        let first = signed_transfer(&alice, &bob, 30, 1);
        let second = signed_transfer(&alice, &bob, 20, 2);
        let block = block_with_transactions(vec![first, second]);
        let next = state.apply_block(&block).unwrap();

        assert_eq!(
            next.account(&alice.verifying_key().to_bytes())
                .unwrap()
                .balance,
            50
        );
        assert_eq!(
            next.account(&alice.verifying_key().to_bytes())
                .unwrap()
                .nonce,
            2
        );
        assert_eq!(
            next.account(&bob.verifying_key().to_bytes())
                .unwrap()
                .balance,
            50
        );
    }

    #[test]
    fn rejects_bad_signature_without_mutating_state() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let mut state = LedgerState::default();
        state.accounts.insert(
            alice.verifying_key().to_bytes(),
            Account::new(alice.verifying_key().to_bytes(), 100),
        );

        let mut transaction = signed_transfer(&alice, &bob, 30, 1);
        transaction.signature[0] ^= 1;
        let block = block_with_transactions(vec![transaction]);
        assert_eq!(state.apply_block(&block), Err(ApplyError::InvalidSignature));
        assert_eq!(
            state
                .account(&alice.verifying_key().to_bytes())
                .unwrap()
                .balance,
            100
        );
    }

    #[test]
    fn recipient_overflow_does_not_mutate_sender() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let mut state = LedgerState::default();
        state.accounts.insert(
            alice.verifying_key().to_bytes(),
            Account::new(alice.verifying_key().to_bytes(), 100),
        );
        state.accounts.insert(
            bob.verifying_key().to_bytes(),
            Account::new(bob.verifying_key().to_bytes(), u64::MAX),
        );

        let transaction = signed_transfer(&alice, &bob, 1, 1);
        assert_eq!(
            state.apply_transaction(&transaction),
            Err(ApplyError::BalanceOverflow)
        );
        let sender = state.account(&alice.verifying_key().to_bytes()).unwrap();
        assert_eq!(sender.balance, 100);
        assert_eq!(sender.nonce, 0);
    }

    #[test]
    fn self_transfer_only_advances_nonce() {
        let alice = signing_key(1);
        let mut state = LedgerState::default();
        state.accounts.insert(
            alice.verifying_key().to_bytes(),
            Account::new(alice.verifying_key().to_bytes(), 100),
        );

        let transaction = signed_transfer(&alice, &alice, 30, 1);
        state.apply_transaction(&transaction).unwrap();
        let account = state.account(&alice.verifying_key().to_bytes()).unwrap();
        assert_eq!(account.balance, 100);
        assert_eq!(account.nonce, 1);
    }

    #[test]
    fn rejects_nonce_gap() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let mut state = LedgerState::default();
        state.accounts.insert(
            alice.verifying_key().to_bytes(),
            Account::new(alice.verifying_key().to_bytes(), 100),
        );

        let transaction = signed_transfer(&alice, &bob, 30, 2);
        let block = block_with_transactions(vec![transaction]);
        assert_eq!(
            state.apply_block(&block),
            Err(ApplyError::InvalidNonce {
                expected: 1,
                actual: 2
            })
        );
    }

    #[test]
    fn validates_chain_batch_links() {
        let first = Block::new([0; 32], 1, 1, vec![]);
        let second = Block::new(first.hash(), 2, 2, vec![]);

        let tip = validate_chain_batch(&ChainTip::empty(), &[first, second.clone()]).unwrap();

        assert_eq!(tip.block_hash, second.hash());
        assert_eq!(tip.height, 2);
    }

    #[test]
    fn rejects_chain_batch_with_wrong_parent() {
        let first = Block::new([0; 32], 1, 1, vec![]);
        let second = Block::new([9; 32], 2, 2, vec![]);

        assert_eq!(
            validate_chain_batch(&ChainTip::empty(), &[first.clone(), second]),
            Err(ChainValidationError::InvalidParent {
                expected: first.hash(),
                actual: [9; 32],
            })
        );
    }

    #[test]
    fn rejects_chain_batch_with_wrong_height() {
        let first = Block::new([0; 32], 1, 1, vec![]);
        let second = Block::new(first.hash(), 3, 2, vec![]);

        assert_eq!(
            validate_chain_batch(&ChainTip::empty(), &[first, second]),
            Err(ChainValidationError::InvalidHeight {
                expected: 2,
                actual: 3,
            })
        );
    }

    #[test]
    fn rejects_chain_height_overflow() {
        let initial = ChainTip {
            block_hash: [1; 32],
            height: u64::MAX,
        };
        let block = Block::new([1; 32], 0, 1, vec![]);

        assert_eq!(
            validate_chain_batch(&initial, &[block]),
            Err(ChainValidationError::HeightOverflow)
        );
    }

    #[test]
    fn rejects_changed_transaction_through_merkle_root() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let transaction = signed_transfer(&alice, &bob, 30, 1);
        let mut block = block_with_transactions(vec![transaction]);
        block.transactions[0].amount = 31;

        assert!(!block.has_valid_merkle_root());
        assert_eq!(
            LedgerState::default().apply_block(&block),
            Err(ApplyError::InvalidMerkleRoot)
        );
    }

    #[test]
    fn merkle_root_is_order_sensitive() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let carol = signing_key(3);
        let first = signed_transfer(&alice, &bob, 30, 1);
        let second = signed_transfer(&alice, &carol, 10, 2);

        assert_ne!(
            merkle_root(&[first.clone(), second.clone()]),
            merkle_root(&[second, first])
        );
    }

    #[test]
    fn merkle_root_commits_to_transaction_count() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let carol = signing_key(3);
        let first = signed_transfer(&alice, &bob, 30, 1);
        let second = signed_transfer(&alice, &carol, 10, 2);
        let third = signed_transfer(&bob, &carol, 5, 1);

        assert_ne!(
            merkle_root(&[first.clone(), second.clone(), third.clone()]),
            merkle_root(&[first, second, third.clone(), third])
        );
    }

    #[test]
    fn batch_digest_is_order_sensitive() {
        let alice = signing_key(1);
        let bob = signing_key(2);
        let carol = signing_key(3);
        let first = block_with_transactions(vec![signed_transfer(&alice, &bob, 30, 1)]);
        let second = block_with_transactions(vec![signed_transfer(&alice, &carol, 10, 2)]);

        assert_ne!(
            batch_digest(&[first.clone(), second.clone()]),
            batch_digest(&[second, first])
        );
    }
}
