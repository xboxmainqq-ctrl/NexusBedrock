# NexoraRust

An independent Minecraft Bedrock server implementation written in Rust.

## Status

Early development. NexoraRust currently has tested VarInt, packet framing,
Zlib and Snappy batch compression, NetworkSettingsPacket serialization,
NetherNet data-channel framing, and a small diagnostic HTTP service. It does
**not** yet accept Minecraft clients and cannot replace Nukkit MOT.

## Target

- Game version: Minecraft Bedrock 1.26.60
- Protocol version: 2225
- Required gameplay transport: NetherNet over WebRTC

The protocol reference lists 1.26.60 as protocol 2225. The official NetherNet
onboarding guide describes the HTTP signaling exchange and WebRTC data channel.
The project now contains an authenticated SDP-answer helper, but the HTTP
signaling route and full Bedrock session are not wired up, so it does not claim
Bedrock client compatibility.

## Build and run

Requires Rust stable:

```sh
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo run
```

By default, the diagnostic service listens only on localhost:

- `http://127.0.0.1:19133/health`
- `http://127.0.0.1:19133/status`

To change its bind address, set `NEXORA_STATUS_ADDR`, for example:

```sh
NEXORA_STATUS_ADDR=0.0.0.0:19133 cargo run
```

This is a diagnostic endpoint only. It intentionally does not return success
from `/v1/join`, because Bedrock interprets that endpoint as proof of
NetherNet support. Returning success before WebRTC signaling is ready would
make clients attempt a connection that cannot complete.

## Current modules

- `src/codec.rs`: unsigned VarInt, packet framing, and length-prefixed
  packet-batch payload framing, with 2 MiB per-packet, 8 MiB per-batch, and
  65,536-packet defensive limits.
- `src/compression.rs`: bounded Zlib and raw Snappy batch compression,
  including the one-byte batch algorithm header.
- `src/network_settings.rs`: packet 143 serialization, including the
  1.26.60 uint16 compression algorithm values, plus outgoing batch encoding
  driven by the negotiated Zlib, Snappy, or no-compression setting.
- `src/webrtc_transport.rs`: WebRTC peer builder plus handlers for the two
  NetherNet data channels. It validates channel labels, decodes reliable /
  unreliable framing, decompresses batches, and parses packet boundaries.
  It can validate a client identity, negotiate an SDP answer, wait for full
  ICE gathering, and sign the server answer identity. The helper is not yet
  exposed through an HTTP signaling endpoint. Login and gameplay handlers are
  not implemented.
- `src/status.rs`: bounded, localhost-by-default HTTP health and status
  endpoints. It does not expose a game listener.
- `src/nethernet.rs`: one-byte NetherNet data-channel frame encoding/decoding
  and reliable-channel fragment reassembly with size and ordering checks.
- `src/server.rs`: target version/protocol constants and process startup.
- `src/server_identity.rs`: persistent PKCS#8 P-384 operator key loading and self-signed ES384 JWT / detached SDP fingerprint assertions. The private key must be provisioned outside Git.
- `docs/NETHERNET.md`: verified transport flow, identity requirements, and implementation gates.

The operator-identity signing primitive and authenticated SDP-answer helper
are implemented and covered by unit tests. They are not yet connected to an
HTTP signaling route or persistent session manager. These modules do not yet
implement compression negotiation with a connected client, encryption, login
packets, NetherNet HTTP signaling, authenticated sessions, worlds, or gameplay.

## Roadmap

1. Reproducible build and CI
2. VarInt, packet framing, compression, and network settings
3. NetherNet signaling and WebRTC data channel
4. Encryption and authenticated sessions
5. Minimal client join, then worlds/chunks/gameplay

## Development principles

- Implement behavior from documented and independently verified specifications.
- Add packet-level tests before claiming client compatibility.
- Keep the server separate from the Android companion app in the parent repository.
- Do not use proprietary Minecraft source code.
