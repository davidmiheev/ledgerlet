use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::time::timeout;

use crate::consensus::{validate_consensus_with_min_difficulty, ConsensusError};
use crate::storage::{load_chain, save_chain_if_tip_matches, StorageError};
use crate::types::Block;

pub const MAX_CHAIN_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
pub const CHAIN_RESPONSE_TIMEOUT_SECONDS: u64 = 10;
pub const MAX_CONCURRENT_RESPONSES: usize = 32;

#[derive(Debug, Error)]
pub enum NetworkError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("chain encoding error: {0}")]
    Encoding(#[from] serde_json::Error),
    #[error("received chain is invalid: {0}")]
    Consensus(#[from] ConsensusError),
    #[error("local chain error: {0}")]
    Storage(#[from] StorageError),
    #[error("peer chain response exceeded {limit} bytes")]
    ResponseTooLarge { limit: u64 },
    #[error("timed out waiting for peer chain response")]
    ResponseTimeout,
    #[error("peer chain belongs to a different genesis history")]
    GenesisMismatch,
}

pub async fn serve_chain(
    listener: TcpListener,
    chain_path: impl AsRef<Path>,
) -> Result<(), NetworkError> {
    let chain_path = chain_path.as_ref().to_path_buf();
    let response_permits = Arc::new(Semaphore::new(MAX_CONCURRENT_RESPONSES));
    loop {
        let (socket, _) = listener.accept().await?;
        let permit = response_permits
            .clone()
            .acquire_owned()
            .await
            .expect("response semaphore is never closed");
        let path = chain_path.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let encoded = load_chain(path)
                .ok()
                .and_then(|chain| serde_json::to_vec(&chain).ok());
            if let Some(encoded) = encoded {
                let _ = timeout(response_write_timeout(), write_response(socket, encoded)).await;
            }
        });
    }
}

pub async fn serve_static_chain(
    listener: TcpListener,
    chain: Vec<Block>,
) -> Result<(), NetworkError> {
    let encoded = serde_json::to_vec(&chain)?;
    let response_permits = Arc::new(Semaphore::new(MAX_CONCURRENT_RESPONSES));
    loop {
        let (socket, _) = listener.accept().await?;
        let permit = response_permits
            .clone()
            .acquire_owned()
            .await
            .expect("response semaphore is never closed");
        let encoded = encoded.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = timeout(response_write_timeout(), write_response(socket, encoded)).await;
        });
    }
}

fn response_write_timeout() -> Duration {
    Duration::from_secs(CHAIN_RESPONSE_TIMEOUT_SECONDS)
}

async fn write_response(mut socket: TcpStream, encoded: Vec<u8>) {
    if socket.write_all(&encoded).await.is_ok() {
        let _ = socket.shutdown().await;
    }
}

pub async fn fetch_chain(
    address: &str,
    minimum_difficulty: u8,
) -> Result<Vec<Block>, NetworkError> {
    let response_timeout = Duration::from_secs(CHAIN_RESPONSE_TIMEOUT_SECONDS);
    let socket = timeout(response_timeout, TcpStream::connect(address))
        .await
        .map_err(|_| NetworkError::ResponseTimeout)??;

    let mut encoded = Vec::new();
    let mut limited = socket.take(MAX_CHAIN_RESPONSE_BYTES + 1);
    timeout(response_timeout, limited.read_to_end(&mut encoded))
        .await
        .map_err(|_| NetworkError::ResponseTimeout)??;
    if encoded.len() as u64 > MAX_CHAIN_RESPONSE_BYTES {
        return Err(NetworkError::ResponseTooLarge {
            limit: MAX_CHAIN_RESPONSE_BYTES,
        });
    }

    let chain: Vec<Block> = serde_json::from_slice(&encoded)?;
    validate_consensus_with_min_difficulty(&chain, minimum_difficulty)?;
    Ok(chain)
}

pub async fn synchronize_chain(
    peer_address: &str,
    chain_path: impl AsRef<Path>,
    minimum_difficulty: u8,
) -> Result<usize, NetworkError> {
    let peer_chain = fetch_chain(peer_address, minimum_difficulty).await?;
    let path = chain_path.as_ref();

    if !path.exists() {
        save_chain_if_tip_matches(path, &peer_chain, None)?;
        return Ok(peer_chain.len());
    }

    let local_chain = load_chain(path)?;
    if local_chain.first().map(Block::hash) != peer_chain.first().map(Block::hash) {
        return Err(NetworkError::GenesisMismatch);
    }

    if peer_chain.len() > local_chain.len() {
        let expected_tip = local_chain.last().map(Block::hash);
        save_chain_if_tip_matches(path, &peer_chain, expected_tip)?;
        return Ok(peer_chain.len());
    }
    Ok(local_chain.len())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::consensus::{mine_block, mine_genesis};
    use crate::storage::save_chain;

    fn chain(length: usize) -> Vec<Block> {
        chain_with_seed(length, 1)
    }

    fn chain_with_seed(length: usize, seed: u64) -> Vec<Block> {
        let mut blocks = vec![mine_genesis(seed, 0)];
        while blocks.len() < length {
            let previous = blocks.last().unwrap().clone();
            let timestamp = previous.header.timestamp + 1;
            blocks.push(mine_block(&previous, Vec::new(), timestamp, 0));
        }
        blocks
    }

    async fn spawn_static_server(chain: Vec<Block>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let _ = serve_static_chain(listener, chain).await;
        });
        address
    }

    async fn spawn_file_server(path: PathBuf) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let _ = serve_chain(listener, path).await;
        });
        address
    }

    #[tokio::test]
    async fn fetches_chain_over_tcp() {
        let expected = chain(2);
        let address = spawn_static_server(expected.clone()).await;

        assert_eq!(fetch_chain(&address, 0).await.unwrap(), expected);
    }

    #[tokio::test]
    async fn synchronizes_longer_peer_chain_to_disk() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        save_chain(&path, &chain(2)).unwrap();
        let peer_chain = chain(3);
        let address = spawn_static_server(peer_chain).await;

        let length = synchronize_chain(&address, &path, 0).await.unwrap();

        assert_eq!(length, 3);
        assert_eq!(load_chain(&path).unwrap().len(), 3);
    }

    #[tokio::test]
    async fn keeps_longer_or_equal_local_chain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        save_chain(&path, &chain(3)).unwrap();
        let address = spawn_static_server(chain(2)).await;

        let length = synchronize_chain(&address, &path, 0).await.unwrap();

        assert_eq!(length, 3);
        assert_eq!(load_chain(&path).unwrap().len(), 3);
    }

    #[tokio::test]
    async fn rejects_tampered_chain_from_peer() {
        let mut tampered = chain(2);
        tampered[0].header.timestamp = 99;
        let address = spawn_static_server(tampered).await;

        assert!(matches!(
            fetch_chain(&address, 0).await,
            Err(NetworkError::Consensus(_))
        ));
    }

    #[tokio::test]
    async fn rejects_chain_below_configured_difficulty() {
        let address = spawn_static_server(chain(2)).await;

        assert!(matches!(
            fetch_chain(&address, 1).await,
            Err(NetworkError::Consensus(
                ConsensusError::BelowMinimumDifficulty { .. }
            ))
        ));
    }

    #[tokio::test]
    async fn valid_longer_peer_can_replace_local_blocks_below_sync_minimum() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        let genesis = mine_genesis(1, 1);
        let local_low_difficulty = mine_block(&genesis, Vec::new(), 2, 0);
        save_chain(&path, &[genesis.clone(), local_low_difficulty]).unwrap();

        let peer_first = mine_block(&genesis, Vec::new(), 2, 1);
        let peer_second = mine_block(&peer_first, Vec::new(), 3, 1);
        let address = spawn_static_server(vec![genesis, peer_first, peer_second]).await;

        let length = synchronize_chain(&address, &path, 1).await.unwrap();

        assert_eq!(length, 3);
        assert_eq!(load_chain(&path).unwrap().len(), 3);
    }

    #[tokio::test]
    async fn rejects_chain_from_unrelated_genesis_history() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        save_chain(&path, &chain_with_seed(2, 1)).unwrap();
        let address = spawn_static_server(chain_with_seed(3, 2)).await;

        assert!(matches!(
            synchronize_chain(&address, &path, 0).await,
            Err(NetworkError::GenesisMismatch)
        ));
        assert_eq!(load_chain(&path).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn file_server_reads_updated_chain_for_each_connection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        save_chain(&path, &chain(2)).unwrap();
        let address = spawn_file_server(path.clone()).await;

        assert_eq!(fetch_chain(&address, 0).await.unwrap().len(), 2);
        save_chain(&path, &chain(3)).unwrap();
        assert_eq!(fetch_chain(&address, 0).await.unwrap().len(), 3);
    }
}
