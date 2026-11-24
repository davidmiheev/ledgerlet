use std::fs;
use std::path::Path;

use thiserror::Error;

use crate::consensus::{validate_consensus, ConsensusError};
use crate::types::Block;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("chain encoding error: {0}")]
    Encoding(#[from] serde_json::Error),
    #[error("stored chain is invalid: {0}")]
    Consensus(#[from] ConsensusError),
}

pub fn save_chain(path: impl AsRef<Path>, chain: &[Block]) -> Result<(), StorageError> {
    validate_consensus(chain)?;
    if let Some(parent) = path.as_ref().parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let encoded = serde_json::to_vec_pretty(chain)?;
    fs::write(path, encoded)?;
    Ok(())
}

pub fn load_chain(path: impl AsRef<Path>) -> Result<Vec<Block>, StorageError> {
    let encoded = fs::read(path)?;
    let chain: Vec<Block> = serde_json::from_slice(&encoded)?;
    validate_consensus(&chain)?;
    Ok(chain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consensus::{mine_block, mine_genesis};

    #[test]
    fn saves_and_loads_valid_chain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        let genesis = mine_genesis(1, 0);
        let first = mine_block(&genesis, Vec::new(), 2, 0);
        let chain = vec![genesis, first];

        save_chain(&path, &chain).unwrap();
        assert_eq!(load_chain(&path).unwrap(), chain);
    }

    #[test]
    fn refuses_to_save_invalid_chain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        let mut chain = vec![mine_genesis(1, 0)];
        chain[0].header.difficulty = 32;

        assert!(save_chain(&path, &chain).is_err());
        assert!(!path.exists());
    }
}
