use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use fs2::FileExt;
use tempfile::NamedTempFile;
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
    let path = canonical_chain_path(path.as_ref());
    with_chain_lock(&path, || write_chain_atomically(&path, chain))
}

pub fn save_chain_if_tip_matches(
    path: impl AsRef<Path>,
    chain: &[Block],
    expected_tip: Option<Hash>,
) -> Result<(), StorageError> {
    let path = canonical_chain_path(path.as_ref());
    validate_consensus(chain)?;
    with_chain_lock(&path, || {
        let current_exists = path.exists();
        match (current_exists, expected_tip) {
            (true, Some(expected)) => {
                let current = load_chain(&path)?;
                if current.last().map(Block::hash) != Some(expected) {
                    return Err(StorageError::ConcurrentUpdate);
                }
            }
            (false, None) => {}
            _ => return Err(StorageError::ConcurrentUpdate),
        }
        write_chain_atomically(&path, chain)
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
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let existing_permissions = fs::metadata(path)
        .ok()
        .map(|metadata| metadata.permissions());
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(&encoded)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path).map_err(std::io::Error::from)?;

    if let Some(permissions) = existing_permissions {
        fs::set_permissions(path, permissions)?;
    } else {
        set_new_chain_permissions(path)?;
    }
    Ok(())
}

#[cfg(unix)]
fn set_new_chain_permissions(path: &Path) -> Result<(), StorageError> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o644))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_new_chain_permissions(_path: &Path) -> Result<(), StorageError> {
    Ok(())
}

fn canonical_chain_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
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

    #[test]
    fn save_does_not_clobber_chain_stored_at_legacy_tmp_path() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        let neighboring_chain_path = directory.path().join("chain.json.tmp");
        let neighboring_chain = chain(2);
        save_chain(&neighboring_chain_path, &neighboring_chain).unwrap();

        save_chain(&path, &chain(1)).unwrap();

        assert_eq!(
            load_chain(&neighboring_chain_path).unwrap(),
            neighboring_chain
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_through_symlink_updates_target_without_replacing_link() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target-chain.json");
        let link = directory.path().join("chain-link.json");
        save_chain(&target, &chain(2)).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        save_chain(&link, &chain(3)).unwrap();

        assert!(std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(load_chain(&target).unwrap().len(), 3);
        assert_eq!(load_chain(&link).unwrap().len(), 3);
    }

    #[cfg(unix)]
    #[test]
    fn saves_preserve_existing_permissions_and_make_new_chains_readable() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let existing = directory.path().join("existing-chain.json");
        save_chain(&existing, &chain(2)).unwrap();
        std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o640)).unwrap();

        save_chain(&existing, &chain(3)).unwrap();

        assert_eq!(
            std::fs::metadata(&existing).unwrap().permissions().mode() & 0o777,
            0o640
        );

        let new_chain = directory.path().join("new-chain.json");
        save_chain(&new_chain, &chain(1)).unwrap();
        assert_eq!(
            std::fs::metadata(&new_chain).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }
}
