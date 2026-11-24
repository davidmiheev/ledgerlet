use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use fs2::FileExt;
use thiserror::Error;

use crate::consensus::{validate_consensus, ConsensusError};
use crate::types::{Block, Hash};

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("chain encoding error: {0}")]
    Encoding(#[from] serde_json::Error),
    #[error("stored chain is invalid: {0}")]
    Consensus(#[from] ConsensusError),
    #[error("chain changed while operation was in progress")]
    ConcurrentUpdate,
}

pub fn save_chain(path: impl AsRef<Path>, chain: &[Block]) -> Result<(), StorageError> {
    validate_consensus(chain)?;
    with_chain_lock(path.as_ref(), || {
        write_chain_atomically(path.as_ref(), chain)
    })
}

pub fn save_chain_if_tip_matches(
    path: impl AsRef<Path>,
    chain: &[Block],
    expected_tip: Option<Hash>,
) -> Result<(), StorageError> {
    let path = path.as_ref();
    validate_consensus(chain)?;
    with_chain_lock(path, || {
        let current_exists = path.exists();
        match (current_exists, expected_tip) {
            (true, Some(expected)) => {
                let current = load_chain(path)?;
                if current.last().map(Block::hash) != Some(expected) {
                    return Err(StorageError::ConcurrentUpdate);
                }
            }
            (false, None) => {}
            _ => return Err(StorageError::ConcurrentUpdate),
        }
        write_chain_atomically(path, chain)
    })
}

pub fn load_chain(path: impl AsRef<Path>) -> Result<Vec<Block>, StorageError> {
    let encoded = fs::read(path)?;
    let chain: Vec<Block> = serde_json::from_slice(&encoded)?;
    validate_consensus(&chain)?;
    Ok(chain)
}

fn with_chain_lock<T>(
    path: &Path,
    operation: impl FnOnce() -> Result<T, StorageError>,
) -> Result<T, StorageError> {
    ensure_parent_directory(path)?;
    let lock_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(auxiliary_path(path, "lock"))?;
    lock_file.lock_exclusive()?;
    operation()
}

fn write_chain_atomically(path: &Path, chain: &[Block]) -> Result<(), StorageError> {
    ensure_parent_directory(path)?;
    let encoded = serde_json::to_vec_pretty(chain)?;
    let temporary_path = auxiliary_path(path, "tmp");
    {
        let mut temporary = File::create(&temporary_path)?;
        temporary.write_all(&encoded)?;
        temporary.sync_all()?;
    }
    fs::rename(&temporary_path, path)?;
    Ok(())
}

fn ensure_parent_directory(path: &Path) -> Result<(), StorageError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    Ok(())
}

fn auxiliary_path(path: &Path, extension: &str) -> PathBuf {
    let mut auxiliary = path.as_os_str().to_os_string();
    auxiliary.push(format!(".{extension}"));
    PathBuf::from(auxiliary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::consensus::{mine_block, mine_genesis};

    fn chain(length: usize) -> Vec<Block> {
        let mut blocks = vec![mine_genesis(1, 0)];
        while blocks.len() < length {
            let previous = blocks.last().unwrap().clone();
            let timestamp = previous.header.timestamp + 1;
            blocks.push(mine_block(&previous, Vec::new(), timestamp, 0));
        }
        blocks
    }

    #[test]
    fn saves_and_loads_valid_chain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        let chain = chain(2);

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

    #[test]
    fn rejects_stale_tip_update_without_overwriting_committed_chain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        let original = chain(2);
        let original_tip = original.last().unwrap().hash();
        save_chain(&path, &original).unwrap();

        let committed = chain(3);
        save_chain(&path, &committed).unwrap();
        let result = save_chain_if_tip_matches(&path, &original, Some(original_tip));

        assert!(matches!(result, Err(StorageError::ConcurrentUpdate)));
        assert_eq!(load_chain(&path).unwrap(), committed);
    }

    #[test]
    fn accepts_update_when_expected_tip_is_current() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        let original = chain(2);
        let original_tip = original.last().unwrap().hash();
        let extended = chain(3);
        save_chain(&path, &original).unwrap();

        save_chain_if_tip_matches(&path, &extended, Some(original_tip)).unwrap();

        assert_eq!(load_chain(&path).unwrap(), extended);
    }

    #[test]
    fn rejects_create_when_chain_file_appeared_during_operation() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        save_chain(&path, &chain(1)).unwrap();

        let result = save_chain_if_tip_matches(&path, &chain(1), None);

        assert!(matches!(result, Err(StorageError::ConcurrentUpdate)));
    }
}
