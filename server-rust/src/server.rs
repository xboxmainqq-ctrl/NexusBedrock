use std::error::Error;

pub const TARGET_GAME_VERSION: &str = "1.26.60";
pub const TARGET_PROTOCOL_VERSION: u32 = 2225;

/// Start the NexoraRust process. Signaling is enabled only when all trusted
/// authentication and persistent operator-identity settings are configured.
pub async fn run() -> Result<(), Box<dyn Error + Send + Sync>> {
    println!("NexoraRust v0.1.0");
    println!(
        "Target: Minecraft Bedrock {TARGET_GAME_VERSION} (protocol {TARGET_PROTOCOL_VERSION})"
    );

    if crate::signaling::run().await? {
        println!("NetherNet signaling is active; Bedrock login/gameplay are not implemented yet.");
        std::future::pending::<()>().await;
    } else {
        println!("Status: diagnostic HTTP endpoint only; game connections are not enabled.");
        tokio::task::spawn_blocking(crate::status::run).await??;
    }
    Ok(())
}
