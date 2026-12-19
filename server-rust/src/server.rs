use std::io;

pub const TARGET_GAME_VERSION: &str = "1.26.60";
pub const TARGET_PROTOCOL_VERSION: u32 = 2225;

/// Start the NexoraRust process.
///
/// The diagnostic HTTP endpoint is not a NetherNet signaling endpoint and
/// does not accept Minecraft clients. It is a safe foundation for status and
/// health checks while the real WebRTC transport is being implemented.
pub fn run() -> io::Result<()> {
    println!("NexoraRust v0.1.0");
    println!(
        "Target: Minecraft Bedrock {TARGET_GAME_VERSION} (protocol {TARGET_PROTOCOL_VERSION})"
    );
    println!("Transport: NetherNet/WebRTC is required for the 1.26.60 target.");
    println!("Status: diagnostic HTTP endpoint only; game connections are not implemented.");

    crate::status::run()
}
