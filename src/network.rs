use std::path::Path;

use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::consensus::{select_longest_valid_chain, validate_consensus, ConsensusError};
use crate::storage::{load_chain, save_chain, StorageError};
use crate::types::Block;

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
}

pub async fn serve_chain(listener: TcpListener, chain: Vec<Block>) -> Result<(), NetworkError> {
    let encoded = serde_json::to_vec(&chain)?;
    loop {
        let (mut socket, _) = listener.accept().await?;
        socket.write_all(&encoded).await?;
        socket.shutdown().await?;
    }
}

pub async fn fetch_chain(address: &str) -> Result<Vec<Block>, NetworkError> {
    let mut socket = TcpStream::connect(address).await?;
    let mut encoded = Vec::new();
    socket.read_to_end(&mut encoded).await?;
    let chain: Vec<Block> = serde_json::from_slice(&encoded)?;
    validate_consensus(&chain)?;
    Ok(chain)
}

pub async fn synchronize_chain(
    peer_address: &str,
    chain_path: impl AsRef<Path>,
) -> Result<usize, NetworkError> {
    let peer_chain = fetch_chain(peer_address).await?;
    let path = chain_path.as_ref();

    if !path.exists() {
        save_chain(path, &peer_chain)?;
        return Ok(peer_chain.len());
    }

    let local_chain = load_chain(path)?;
    let selected = select_longest_valid_chain([local_chain.as_slice(), peer_chain.as_slice()])
        .expect("both chains were validated");
    if selected.len() == peer_chain.len() && selected.last() == peer_chain.last() {
        save_chain(path, &peer_chain)?;
    }
    Ok(selected.len())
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

    async fn spawn_server(chain: Vec<Block>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let _ = serve_chain(listener, chain).await;
        });
        address
    }

    #[tokio::test]
    async fn fetches_chain_over_tcp() {
        let expected = chain(2);
        let address = spawn_server(expected.clone()).await;

        assert_eq!(fetch_chain(&address).await.unwrap(), expected);
    }

    #[tokio::test]
    async fn synchronizes_longer_peer_chain_to_disk() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        save_chain(&path, &chain(2)).unwrap();
        let peer_chain = chain(3);
        let address = spawn_server(peer_chain).await;

        let length = synchronize_chain(&address, &path).await.unwrap();

        assert_eq!(length, 3);
        assert_eq!(load_chain(&path).unwrap().len(), 3);
    }

    #[tokio::test]
    async fn keeps_longer_local_chain() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("chain.json");
        save_chain(&path, &chain(3)).unwrap();
        let address = spawn_server(chain(2)).await;

        let length = synchronize_chain(&address, &path).await.unwrap();

        assert_eq!(length, 3);
        assert_eq!(load_chain(&path).unwrap().len(), 3);
    }

    #[tokio::test]
    async fn rejects_tampered_chain_from_peer() {
        let mut tampered = chain(2);
        tampered[0].header.timestamp = 99;
        let address = spawn_server(tampered).await;

        assert!(matches!(
            fetch_chain(&address).await,
            Err(NetworkError::Consensus(_))
        ));
    }
}
