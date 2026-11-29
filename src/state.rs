use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::auth::{validate_nonce, NonceError, TransactionAuthError};
use crate::merkle::{merkle_root, MerkleRootError};
use crate::types::{Account, Block, PublicKeyBytes};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LedgerState {
    accounts: BTreeMap<PublicKeyBytes, Account>,
}

impl Serialize for LedgerState {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;

        let mut state = serializer.serialize_struct("LedgerState", 1)?;
        let accounts: Vec<&Account> = self.accounts.values().collect();
        state.serialize_field("accounts", &accounts)?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for LedgerState {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error;

        #[derive(Deserialize)]
        struct LedgerStateHelper {
            accounts: Vec<Account>,
        }

        let helper = LedgerStateHelper::deserialize(deserializer)?;
        let mut accounts = BTreeMap::new();
        for account in helper.accounts {
            if accounts.insert(account.public_key, account).is_some() {
                return Err(D::Error::custom("duplicate account public key"));
            }
        }
        Ok(Self { accounts })
    }
}

impl LedgerState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_account(mut self, public_key: PublicKeyBytes, balance: u64) -> Self {
        self.accounts
            .insert(public_key, Account::new(public_key, balance));
        self
    }

    pub fn accounts(&self) -> &BTreeMap<PublicKeyBytes, Account> {
        &self.accounts
    }

    pub fn account(&self, public_key: &PublicKeyBytes) -> Option<&Account> {
        self.accounts.get(public_key)
    }

    pub fn from_genesis(block: &Block) -> Result<Self, StateTransitionError> {
        if block.header.index != 0 {
            return Err(StateTransitionError::MissingGenesis);
        }
        let mut state = Self::new();
        for account in &block.initial_accounts {
            if state
                .accounts
                .insert(account.public_key, account.clone())
                .is_some()
            {
                return Err(StateTransitionError::DuplicateInitialAccount);
            }
        }
        Ok(state)
    }

    pub fn validate_chain(chain: &[Block]) -> Result<Self, StateTransitionError> {
        let genesis = chain.first().ok_or(StateTransitionError::MissingGenesis)?;
        Self::from_genesis(genesis)?.apply_chain(chain)
    }

    pub fn apply_block(&self, block: &Block) -> Result<Self, StateTransitionError> {
        if block.header.merkle_root != merkle_root(&block.transactions) {
            return Err(StateTransitionError::MerkleRoot(
                MerkleRootError::IncorrectRoot {
                    index: block.header.index as usize,
                },
            ));
        }

        let mut next = self.clone();
        for transaction in &block.transactions {
            transaction.verify_signature()?;
            next.apply_transaction(transaction)?;
        }
        Ok(next)
    }

    pub fn apply_chain(&self, chain: &[Block]) -> Result<Self, StateTransitionError> {
        let mut state = self.clone();
        for block in chain {
            state = state.apply_block(block)?;
        }
        Ok(state)
    }

    fn apply_transaction(
        &mut self,
        transaction: &crate::types::Transaction,
    ) -> Result<(), StateTransitionError> {
        let sender_nonce = self
            .accounts
            .get(&transaction.from)
            .ok_or(StateTransitionError::UnknownSender)?
            .nonce;
        let expected_nonce = sender_nonce
            .checked_add(1)
            .ok_or(StateTransitionError::NonceOverflow)?;
        validate_nonce(expected_nonce, transaction)?;

        let sender_balance = self.accounts[&transaction.from].balance;
        if sender_balance < transaction.amount {
            return Err(StateTransitionError::InsufficientFunds {
                available: sender_balance,
                required: transaction.amount,
            });
        }

        if transaction.from == transaction.to {
            let sender = self
                .accounts
                .get_mut(&transaction.from)
                .expect("sender existence checked");
            sender.nonce = expected_nonce;
            return Ok(());
        }

        let recipient_balance = self
            .accounts
            .get(&transaction.to)
            .map(|recipient| recipient.balance)
            .unwrap_or(0);
        recipient_balance
            .checked_add(transaction.amount)
            .ok_or(StateTransitionError::BalanceOverflow)?;

        let sender = self
            .accounts
            .get_mut(&transaction.from)
            .expect("sender existence checked");
        sender.balance -= transaction.amount;
        sender.nonce = expected_nonce;

        let recipient = self
            .accounts
            .entry(transaction.to)
            .or_insert_with(|| Account::new(transaction.to, 0));
        recipient.balance += transaction.amount;
        Ok(())
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum StateTransitionError {
    #[error(transparent)]
    MerkleRoot(#[from] MerkleRootError),
    #[error(transparent)]
    Signature(#[from] TransactionAuthError),
    #[error(transparent)]
    Nonce(#[from] NonceError),
    #[error("transaction sender account does not exist")]
    UnknownSender,
    #[error("insufficient funds: available {available}, required {required}")]
    InsufficientFunds { available: u64, required: u64 },
    #[error("account nonce overflow")]
    NonceOverflow,
    #[error("account balance overflow")]
    BalanceOverflow,
    #[error("chain does not start with a genesis block")]
    MissingGenesis,
    #[error("genesis contains the same account twice")]
    DuplicateInitialAccount,
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::types::Transaction;

    fn signing_key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    fn block_with(transactions: Vec<Transaction>) -> Block {
        let mut block = Block::genesis(1, 0);
        block.header.merkle_root = merkle_root(&transactions);
        block.transactions = transactions;
        block
    }

    #[test]
    fn applies_signed_transfer_and_increments_nonce() {
        let alice_key = signing_key(1);
        let alice = alice_key.verifying_key().to_bytes();
        let bob = [9; 32];
        let state = LedgerState::new().with_account(alice, 100);
        let transaction = Transaction::sign(bob, 30, 1, &alice_key);
        let block = block_with(vec![transaction]);

        let next = state.apply_block(&block).unwrap();

        assert_eq!(next.account(&alice).unwrap().balance, 70);
        assert_eq!(next.account(&alice).unwrap().nonce, 1);
        assert_eq!(next.account(&bob).unwrap().balance, 30);
    }

    #[test]
    fn transactions_apply_sequentially_within_block() {
        let alice_key = signing_key(1);
        let alice = alice_key.verifying_key().to_bytes();
        let state = LedgerState::new().with_account(alice, 100);
        let first = Transaction::sign([2; 32], 20, 1, &alice_key);
        let second = Transaction::sign([3; 32], 30, 2, &alice_key);
        let block = block_with(vec![first, second]);

        let next = state.apply_block(&block).unwrap();

        assert_eq!(next.account(&alice).unwrap().balance, 50);
        assert_eq!(next.account(&alice).unwrap().nonce, 2);
    }

    #[test]
    fn applies_chain_in_order_and_rejects_out_of_order_nonce() {
        let alice_key = signing_key(1);
        let alice = alice_key.verifying_key().to_bytes();
        let state = LedgerState::new().with_account(alice, 100);
        let first = Transaction::sign([2; 32], 20, 1, &alice_key);
        let second = Transaction::sign([3; 32], 30, 2, &alice_key);
        let chain = vec![block_with(vec![first.clone()]), block_with(vec![second])];

        let next = state.apply_chain(&chain).unwrap();
        assert_eq!(next.account(&alice).unwrap().balance, 50);
        assert_eq!(next.account(&alice).unwrap().nonce, 2);

        let out_of_order = vec![chain[1].clone(), chain[0].clone()];
        assert!(matches!(
            state.apply_chain(&out_of_order),
            Err(StateTransitionError::Nonce(_))
        ));
    }

    #[test]
    fn rejects_bad_nonce_insufficient_funds_and_bad_signature() {
        let alice_key = signing_key(1);
        let alice = alice_key.verifying_key().to_bytes();
        let state = LedgerState::new().with_account(alice, 10);

        let bad_nonce = block_with(vec![Transaction::sign([2; 32], 1, 2, &alice_key)]);
        assert!(matches!(
            state.apply_block(&bad_nonce),
            Err(StateTransitionError::Nonce(_))
        ));

        let insufficient = block_with(vec![Transaction::sign([2; 32], 11, 1, &alice_key)]);
        assert_eq!(
            state.apply_block(&insufficient),
            Err(StateTransitionError::InsufficientFunds {
                available: 10,
                required: 11,
            })
        );

        let mut invalid_sig_tx = Transaction::sign([2; 32], 1, 1, &alice_key);
        invalid_sig_tx.amount = 2;
        let invalid_sig = block_with(vec![invalid_sig_tx]);
        assert!(matches!(
            state.apply_block(&invalid_sig),
            Err(StateTransitionError::Signature(_)) | Err(StateTransitionError::MerkleRoot(_))
        ));
    }

    #[test]
    fn rejects_block_with_tampered_transaction_set() {
        let alice_key = signing_key(1);
        let alice = alice_key.verifying_key().to_bytes();
        let state = LedgerState::new().with_account(alice, 100);
        let transaction = Transaction::sign([2; 32], 30, 1, &alice_key);
        let mut block = block_with(vec![transaction]);
        block.transactions[0].amount = 31;
        block.header.merkle_root = merkle_root(&block.transactions);

        assert!(matches!(
            state.apply_block(&block),
            Err(StateTransitionError::Signature(_))
        ));
    }

    #[test]
    fn populated_state_json_round_trip_preserves_accounts() {
        let state = LedgerState::new()
            .with_account([1; 32], 100)
            .with_account([2; 32], 50);

        let encoded = serde_json::to_string(&state).unwrap();
        let decoded: LedgerState = serde_json::from_str(&encoded).unwrap();

        assert_eq!(decoded, state);
    }
}
