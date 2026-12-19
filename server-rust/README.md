# NexoraRust

An independent Minecraft Bedrock server implementation written in Rust.

## Status

Early scaffold only. The current program builds and prints its startup
information; it does **not** yet accept Bedrock clients or replace Nukkit MOT.

## Goals

- Bedrock client compatibility, targeting 1.26.60
- Correct transport and packet handling
- Player login and session management
- Chunks, worlds, blocks, entities, and persistence
- A documented extension/plugin API

## Build

Requires Rust stable:

```sh
cargo build --release
cargo run
```

## Development principles

- Implement protocol behavior from documented and independently verified
  specifications.
- Add packet-level tests before claiming client compatibility.
- Keep this server separate from the Android companion app in the parent
  repository.
- Do not use proprietary Minecraft source code.

## Roadmap

1. Reproducible build and CI
2. Bedrock transport research and implementation
3. Login handshake and protocol tests
4. Minimal client join
5. World and chunk delivery
6. Gameplay systems
