use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::Serialize;
use thiserror::Error;

use crate::types::{PublicKeyBytes, Transaction};

#[derive(Serialize)]
struct UnsignedTransaction<'a> {
    from: &'a PublicKeyBytes,
    to: &'a PublicKeyBytes,
    amount: u64,
    nonce: u64,
}

impl Transaction {
    pub fn signing_payload(from: &PublicKeyBytes, to: &PublicKeyBytes, amount: u64, nonce: u64) -> Vec<u8> {
        serde_json::to_vec(&UnsignedTransaction {
            from,
            to,
            amount,
            nonce,
        })
        .expect("transaction payload must serialize")
    }

    pub fn payload_bytes(&self) -> Vec<u8> {
        Self::signing_payload(&self.from, &self.to, self.amount, self.nonce)
    }

    pub fn sign(
        to: PublicKeyBytes,
        amount: u64,
        nonce: u64,
        signing_key: &SigningKey,
    ) -> Self {
        let from = signing_key.verifying_key().to_bytes();
        let payload = Self::signing_payload(&from, &to, amount, nonce);
        let signature = signing_key.sign(&payload);
        Self {
            from,
            to,
            amount,
            nonce,
            signature: signature.to_bytes().to_vec(),
        }
    }

    pub fn verify_signature(&self) -> Result<(), TransactionAuthError> {
        let signature_bytes: [u8; 64] = self
            .signature
            .as_slice()
            .try_into()
            .map_err(|_| TransactionAuthError::MalformedSignature)?;
        let signature = Signature::from_bytes(&signature_bytes);
        let verifying_key = VerifyingKey::from_bytes(&self.from)
            .map_err(|_| TransactionAuthError::MalformedPublicKey)?;
        verifying_key
            .verify(&self.payload_bytes(), &signature)
            .map_err(|_| TransactionAuthError::InvalidSignature)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TransactionAuthError {
    #[error("transaction signature must be exactly 64 bytes")]
    MalformedSignature,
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
        let transaction = Transaction::sign([2; 32], 25, 0, &key);

        assert_eq!(transaction.from, key.verifying_key().to_bytes());
        assert_eq!(transaction.verify_signature(), Ok(()));
    }

    #[test]
    fn tampered_transaction_does_not_verify() {
        let key = signing_key(1);
        let mut transaction = Transaction::sign([2; 32], 25, 0, &key);
        transaction.amount += 1;

        assert_eq!(
            transaction.verify_signature(),
            Err(TransactionAuthError::InvalidSignature)
        );
    }

    #[test]
    fn malformed_signature_is_rejected() {
        let key = signing_key(1);
        let mut transaction = Transaction::sign([2; 32], 25, 0, &key);
        transaction.signature.truncate(63);

        assert_eq!(
            transaction.verify_signature(),
            Err(TransactionAuthError::MalformedSignature)
        );
    }

    #[test]
    fn nonce_must_match_sender_account_nonce() {
        let key = signing_key(1);
        let transaction = Transaction::sign([2; 32], 25, 0, &key);

        assert_eq!(validate_nonce(0, &transaction), Ok(()));
        assert_eq!(
            validate_nonce(1, &transaction),
            Err(NonceError::UnexpectedNonce {
                expected: 1,
                actual: 0,
            })
        );
    }
}
