//! Reads this Mac's Tailscale and lists the environments it finds, as the
//! desk's choosing screen will: `cargo run -p galata-desk-core --example discover`.
//! It only reads.

use galata_desk_core::discovery::{Discovery, none_because};
use galata_desk_core::tailscale::{self, Tailscale};

#[tokio::main]
async fn main() {
    let state = tokio::task::spawn_blocking(|| tailscale::read(tailscale::WAIT))
        .await
        .expect("the read finishes");
    let tailnet = match state {
        Tailscale::Running(tailnet) => tailnet,
        other => {
            println!("{}", other.cause().unwrap_or("Tailscale is not running."));
            return;
        }
    };
    println!(
        "Signed in. Asking {} of your devices.",
        tailnet.to_ask().len()
    );
    let list = Discovery::new().read(&tailnet).await;
    for environment in &list {
        println!(
            "- {}: trades real accounts: {:?}; {:?}",
            environment.label(),
            environment.trades_real_accounts,
            environment.standing
        );
    }
    if let Some(why) = none_because(&list) {
        println!("{}", why.words());
    }
}
