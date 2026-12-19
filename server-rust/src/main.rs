//! NexoraRust — an independent Bedrock server implementation.
//!
//! This is the initial project scaffold. It does not yet accept Minecraft
//! clients; transport and Bedrock protocol support will be implemented next.

mod server;

fn main() {
    if let Err(error) = server::run() {
        eprintln!("NexoraRust failed: {error}");
        std::process::exit(1);
    }
}
