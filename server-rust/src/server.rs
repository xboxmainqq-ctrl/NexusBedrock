use std::io;

pub const TARGET_GAME_VERSION: &str = "1.26.60";
pub const TARGET_PROTOCOL_VERSION: u32 = 2225;

/// Start the NexoraRust process.
///
/// This milestone establishes protocol constants and packet codec primitives.
/// It does not yet expose NetherNet signaling or accept game clients.
pub fn run() -> io::Result<()> {
    println!("NexoraRust v0.2.0");
    println!("Target: Minecraft Bedrock {TARGET_GAME_VERSION} (protocol {TARGET_PROTOCOL_VERSION})");
    println!("Transport: NetherNet/WebRTC is required for the 1.26.60 target.");
    println!("Status: protocol codec foundation; client connections are not implemented yet.");
    Ok(())
}
