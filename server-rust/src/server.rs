use std::io;

/// Start the NexoraRust process.
///
/// The first milestone verifies that the Rust project builds and starts.
/// Bedrock networking is intentionally not claimed yet.
pub fn run() -> io::Result<()> {
    println!("NexoraRust v0.1.0");
    println!("Target: Minecraft Bedrock 1.26.60");
    println!("Status: scaffold only; Bedrock transport is not implemented yet.");
    println!("Next milestone: implement and test the Bedrock transport layer.");
    Ok(())
}
