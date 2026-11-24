use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use ledgerlet::{
    load_chain, mine_block, mine_genesis, save_chain, save_chain_if_tip_matches, serve_chain,
    synchronize_chain, validate_consensus,
};

#[derive(Parser)]
#[command(about = "Mine and inspect a small ledgerlet chain")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Init {
        #[arg(long, default_value = "chain.json")]
        chain: PathBuf,
        #[arg(long, default_value_t = 8)]
        difficulty: u8,
        #[arg(long)]
        force: bool,
    },
    Mine {
        #[arg(long, default_value = "chain.json")]
        chain: PathBuf,
        #[arg(long, default_value_t = 1)]
        count: u64,
        #[arg(long, default_value_t = 8)]
        difficulty: u8,
    },
    Validate {
        #[arg(long, default_value = "chain.json")]
        chain: PathBuf,
    },
    Serve {
        #[arg(long, default_value = "chain.json")]
        chain: PathBuf,
        #[arg(long, default_value = "127.0.0.1:9000")]
        listen: String,
    },
    Sync {
        #[arg(long, default_value = "chain.json")]
        chain: PathBuf,
        #[arg(long)]
        peer: String,
        #[arg(long, default_value_t = 8)]
        min_difficulty: u8,
    },
}

fn unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock is before unix epoch")
        .as_secs()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    match cli.command {
        Command::Init {
            chain,
            difficulty,
            force,
        } => {
            if chain.exists() && !force {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    format!(
                        "chain {} already exists; pass --force to replace it",
                        chain.display()
                    ),
                )
                .into());
            }
            let genesis = mine_genesis(unix_timestamp(), difficulty);
            let chain_slice = std::slice::from_ref(&genesis);
            if force {
                save_chain(&chain, chain_slice)?;
            } else {
                save_chain_if_tip_matches(&chain, chain_slice, None)?;
            }
            println!(
                "initialized {} with genesis hash {}",
                chain.display(),
                hex::encode(genesis.hash())
            );
        }
        Command::Mine {
            chain,
            count,
            difficulty,
        } => {
            let mut blocks = load_chain(&chain)?;
            let expected_tip = blocks.last().map(|block| block.hash());
            for _ in 0..count {
                let previous = blocks.last().expect("loaded chains are non-empty").clone();
                let block = mine_block(&previous, Vec::new(), unix_timestamp(), difficulty);
                println!(
                    "mined block {} {}",
                    block.header.index,
                    hex::encode(block.hash())
                );
                blocks.push(block);
            }
            save_chain_if_tip_matches(&chain, &blocks, expected_tip)?;
        }
        Command::Validate { chain } => {
            let blocks = load_chain(&chain)?;
            validate_consensus(&blocks)?;
            let tip = blocks.last().expect("loaded chains are non-empty");
            println!(
                "valid chain: {} blocks, tip {}",
                blocks.len(),
                hex::encode(tip.hash())
            );
        }
        Command::Serve { chain, listen } => {
            let blocks = load_chain(&chain)?;
            let listener = tokio::net::TcpListener::bind(&listen).await?;
            println!("serving {} blocks on {}", blocks.len(), listen);
            serve_chain(listener, &chain).await?;
        }
        Command::Sync {
            chain,
            peer,
            min_difficulty,
        } => {
            let length = synchronize_chain(&peer, &chain, min_difficulty).await?;
            println!("synchronized chain from {}: {} blocks", peer, length);
        }
    }
    Ok(())
}
