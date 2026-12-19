# NexoraRust

An independent Minecraft Bedrock server implementation written in Rust.

## Status

Early development. The project currently contains protocol constants and
unit-tested VarInt/packet framing primitives. It does **not** yet accept
Minecraft clients and cannot replace Nukkit MOT.

## Target

- Game version: Minecraft Bedrock 1.26.60
- Protocol version: 2225
- Required transport target: NetherNet over WebRTC

Bedrock 1.26.60 deprecates the legacy RakNet connection path. The current
implementation plan therefore prioritizes NetherNet rather than building a
RakNet-only server.

## Build

Requires Rust stable:

```sh
cargo fmt --all -- --check
cargo test --all-targets
cargo run
```

## Current modules

- `src/codec.rs`: dependency-free unsigned VarInt and packet framing primitives.
- `src/server.rs`: target version/protocol constants and startup status.

The codec does not yet implement Bedrock batch compression, encryption,
login packets, or transport.

## Roadmap

1. Reproducible build and CI
2. VarInt and packet framing primitives (current)
3. NetherNet HTTP signaling and WebRTC data channel
4. Bedrock batch compression and encryption
5. Login handshake and authenticated sessions
6. Minimal client join, then worlds/chunks/gameplay

## Development principles

- Implement behavior from documented and independently verified specifications.
- Add packet-level tests before claiming client compatibility.
- Keep the server separate from the Android companion app in the parent repository.
- Do not use proprietary Minecraft source code.
