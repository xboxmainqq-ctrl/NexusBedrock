# NexoraRust

An independent Minecraft Bedrock server implementation written in Rust.

## Status

Early development. The project currently contains unsigned VarInt primitives,
packet encoding/decoding, and length-prefixed packet-batch framing with unit
tests. It does **not** yet accept Minecraft clients and cannot replace Nukkit MOT.

## Target

- Game version: Minecraft Bedrock 1.26.60
- Protocol version: 2225 (target constant; verify against the exact client build before networking work)
- Transport target: NetherNet/WebRTC research is required before implementation.

The target transport and protocol details must be verified against reliable,
version-specific specifications. No client compatibility is claimed yet.

## Build

Requires Rust stable:

```sh
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo run
```

## Current modules

- `src/codec.rs`: unsigned VarInt, packet framing, and length-prefixed packet-batch payload framing.
- `src/server.rs`: target version/protocol constants and startup status.

The packet-batch helpers operate on an already decompressed payload. They do
not implement compression, encryption, login packets, transport, or sessions.

## Roadmap

1. Reproducible build and CI
2. VarInt, packet framing, and packet-batch payload primitives (current)
3. Verify and implement the transport required by the target Bedrock release
4. Batch compression and encryption
5. Login handshake and authenticated sessions
6. Minimal client join, then worlds/chunks/gameplay

## Development principles

- Implement behavior from documented and independently verified specifications.
- Add packet-level tests before claiming client compatibility.
- Keep the server separate from the Android companion app in the parent repository.
- Do not use proprietary Minecraft source code.
