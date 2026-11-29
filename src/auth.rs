use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use thiserror::Error;

use crate::types::{PublicKeyBytes, Transaction};

impl Transaction {
    pub const SIGNING_LEN: usize = 32 + 32 + 8 + 8;

    pub fn signing_payload(
        from: &PublicKeyBytes,
        to: &PublicKeyBytes,
        amount: u64,
        nonce: u64,
    ) -> [u8; Self::SIGNING_LEN] {
        let mut bytes = [0; Self::SIGNING_LEN];
        bytes[..32].copy_from_slice(from);
        bytes[32..64].copy_from_slice(to);
        bytes[64..72].copy_from_slice(&amount.to_be_bytes());
        bytes[72..80].copy_from_slice(&nonce.to_be_bytes());
        bytes
    }

    pub fn signing_bytes(&self) -> [u8; Self::SIGNING_LEN] {
        Self::signing_payload(&self.from, &self.to, self.amount, self.nonce)
    }

    pub fn sign(to: PublicKeyBytes, amount: u64, nonce: u64, signing_key: &SigningKey) -> Self {
        let from = signing_key.verifying_key().to_bytes();
        let payload = Self::signing_payload(&from, &to, amount, nonce);
        let signature = signing_key.sign(&payload);
        Self {
            from,
            to,
            amount,
            nonce,
            signature: signature.to_bytes(),
        }
    }

    pub fn verify_signature(&self) -> Result<(), TransactionAuthError> {
        let signature = Signature::from_bytes(&self.signature);
        let verifying_key = VerifyingKey::from_bytes(&self.from)
            .map_err(|_| TransactionAuthError::MalformedPublicKey)?;
        verifying_key
            .verify_strict(&self.signing_bytes(), &signature)
            .map_err(|_| TransactionAuthError::InvalidSignature)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TransactionAuthError {
    #[error("transaction sender public key is malformed")]
    MalformedPublicKey,
    #[error("transaction signature is invalid")]
    InvalidSignature,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum NonceError {
    #[error("transaction nonce {actual} does not match expected account nonce {expected}")]
    UnexpectedNonce { expected: u64, actual: u64 },
}

pub fn validate_nonce(expected: u64, transaction: &Transaction) -> Result<(), NonceError> {
    if transaction.nonce == expected {
        Ok(())
    } else {
        Err(NonceError::UnexpectedNonce {
            expected,
            actual: transaction.nonce,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signing_key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    #[test]
    fn signed_transaction_verifies() {
        let key = signing_key(1);
        let transaction = Transaction::sign([2; 32], 25, 1, &key);

        assert_eq!(transaction.from, key.verifying_key().to_bytes());
        assert_eq!(transaction.verify_signature(), Ok(()));
    }

    #[test]
    fn tampered_transaction_does_not_verify() {
        let key = signing_key(1);
        let mut transaction = Transaction::sign([2; 32], 25, 1, &key);
        transaction.amount += 1;

        assert_eq!(
            transaction.verify_signature(),
            Err(TransactionAuthError::InvalidSignature)
        );
    }

    #[test]
    fn nonce_must_match_expected_nonce() {
        let key = signing_key(1);
        let transaction = Transaction::sign([2; 32], 25, 1, &key);

        assert_eq!(validate_nonce(1, &transaction), Ok(()));
        assert_eq!(
            validate_nonce(2, &transaction),
            Err(NonceError::UnexpectedNonce {
                expected: 2,
                actual: 1,
            })
        );
    }
}
