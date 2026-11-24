use ledgerlet::{
    load_chain, mine_block, mine_genesis, serve_static_chain, synchronize_chain, NetworkError,
};
use tokio::net::TcpListener;

fn mined_chain(length: usize) -> Vec<ledgerlet::Block> {
    let mut chain = vec![mine_genesis(1, 0)];
    while chain.len() < length {
        let previous = chain.last().unwrap().clone();
        let timestamp = previous.header.timestamp + 1;
        chain.push(mine_block(&previous, Vec::new(), timestamp, 0));
    }
    chain
}

async fn spawn_node(chain: Vec<ledgerlet::Block>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let _ = serve_static_chain(listener, chain).await;
    });
    address
}

#[tokio::test]
async fn nodes_agree_and_tampering_with_old_block_is_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let node_one_chain = mined_chain(3);
    let node_two_path = directory.path().join("node-two-chain.json");

    let node_one = spawn_node(node_one_chain.clone()).await;
    let length = synchronize_chain(&node_one, &node_two_path, 0)
        .await
        .unwrap();
    assert_eq!(length, 3);
    assert_eq!(load_chain(&node_two_path).unwrap(), node_one_chain);

    let mut tampered = node_one_chain;
    tampered[1].header.timestamp += 1;
    let malicious_node = spawn_node(tampered).await;

    let result = synchronize_chain(&malicious_node, &node_two_path, 0).await;
    assert!(matches!(result, Err(NetworkError::Consensus(_))));
    assert_eq!(load_chain(&node_two_path).unwrap().len(), 3);
}
