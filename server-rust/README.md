# NexoraRust

An independent Minecraft Bedrock server implementation written in Rust.

## Status

Early development. NexoraRust currently has tested packet framing, Zlib and
Snappy compression, NetherNet data-channel framing, client identity
verification, and an optional authenticated HTTP/WebRTC signaling path.
Bedrock Login and gameplay are not implemented, so it does **not** yet replace
Nukkit MOT. Native LevelDB access and version-9 sub-chunk persistence primitives
are now present, but complete chunk loading, world metadata, and generation are
still unfinished.

## Target

- Game version: Minecraft Bedrock 1.26.60
- Protocol version: 2225
- Required gameplay transport: NetherNet over WebRTC

The project exposes authenticated GET/POST signaling when explicitly
configured, retains peer sessions, and removes failed/closed sessions. This is
transport plumbing only: Bedrock Login, encryption/session setup, worlds, and
gameplay packet handlers remain unfinished. Client compatibility is not
claimed.

## Build and run

Requires Rust stable:

```sh
cargo fmt --all -- --check
cargo check --all-targets
cargo test --all-targets
cargo run
```

With no signaling configuration, the diagnostic service listens only on
localhost:

- `http://127.0.0.1:19133/health`
- `http://127.0.0.1:19133/status`

To change its bind address, set `NEXORA_STATUS_ADDR`, for example:

```sh
NEXORA_STATUS_ADDR=0.0.0.0:19133 cargo run
```

## Optional NetherNet signaling configuration

The signaling listener starts only when **all** of these variables are set:

- `NEXORA_SIGNALING_ADDR`: HTTP bind address, for example `0.0.0.0:19134`.
- `NEXORA_AUTH_JWKS_FILE`: path to a trusted Minecraft authorization-service JWKS JSON file.
- `NEXORA_AUTH_ISSUER`: exact issuer expected in GameServerToken.
- `NEXORA_AUTH_AUDIENCE`: exact audience expected in GameServerToken.
- `NEXORA_IDENTITY_KEY_FILE`: path to the operator's P-384 PKCS#8 DER private key.
- `NEXORA_IDENTITY_DOMAIN`: identity-provider domain placed in the signed server identity.

Example (replace the trust values with the values for the trusted auth service
and provision both files outside Git):

```sh
export NEXORA_SIGNALING_ADDR=0.0.0.0:19134
export NEXORA_AUTH_JWKS_FILE=/secure/minecraft-auth-jwks.json
export NEXORA_AUTH_ISSUER='https://your-trusted-issuer/'
export NEXORA_AUTH_AUDIENCE='your-expected-audience'
export NEXORA_IDENTITY_KEY_FILE=/secure/nexora-identity-p384.der
export NEXORA_IDENTITY_DOMAIN=your-server-domain
cargo run
```

The HTTP handler enforces header/body limits, rejects ambiguous body framing,
accepts only `application/sdp` for POST, verifies the client JWT and detached
fingerprint signature, gathers a complete ICE answer, signs the server
identity, and stores the peer session. Failed and closed peer connections are
removed. Never commit the operator private key or trusted JWKS file to Git.

For production, put the HTTP signaling route behind HTTPS. The WebRTC UDP
candidate must also be reachable from clients; this build currently binds an
ephemeral UDP port and does not yet configure STUN/TURN or validate NAT
traversal. A successful signaling response therefore does not prove that a
remote Bedrock client can establish a usable connection. Login and gameplay
are still not implemented.

## Current modules

- `src/codec.rs`: unsigned VarInt, packet framing, and length-prefixed packet
  batches, with defensive packet, batch, and packet-count limits.
- `src/compression.rs`: bounded Zlib and raw Snappy batch compression.
- `src/network_settings.rs`: NetworkSettingsPacket 143 serialization and
  outgoing batch encoding for Zlib, Snappy, or no compression.
- `src/nethernet.rs`: NetherNet frame encoding/decoding and bounded reliable
  fragment reassembly.
- `src/sdp.rs`: bounded SDP and client identity parsing, fingerprint
  canonicalization, and detached ES384 fingerprint signature verification.
- `src/auth.rs`: RS256 GameServerToken verification against explicitly
  trusted JWKS, plus issuer/audience/time checks.
- `src/server_identity.rs`: persistent PKCS#8 P-384 operator key loading and
  self-signed ES384 server identity generation.
- `src/webrtc_transport.rs`: max-bundle WebRTC peers, authenticated SDP
  answer generation, ICE gathering, and the two NetherNet data channels.
- `src/signaling.rs`: bounded HTTP signaling routes and peer-session lifecycle.
- `src/sessions.rs`: bounded active peer-session registry.
- `src/status.rs`: diagnostic health and status endpoints when signaling is
  not configured.
- `src/bedrock_database.rs`: native LevelDB world database open/read/write,
  atomic batches, deletion, and flush operations.
- `src/chunk_section.rs`: Nukkit-MOT-style 16×16×16 section storage with two block layers and matching cell order.
- `src/level_dat.rs`: Nukkit-MOT-compatible level.dat header and little-endian
  NBT metadata codec, preserving unknown world fields.
- `src/subchunk.rs`: version-9 Bedrock sub-chunk envelope and persistent
  palette layer encoding and decoding.
- `src/world_storage.rs`: persists and decodes sub-chunks using Bedrock dimension
  keys and caller-provided block-state registry mappings.
- `src/server.rs`: target version/protocol constants and process startup.
- `docs/NETHERNET.md`: transport flow, identity requirements, and remaining
  implementation gates.

## Roadmap

1. Reproducible build and CI.
2. VarInt, packet framing, compression, and network settings.
3. NetherNet signaling and WebRTC data channel.
4. Bedrock encryption and Login/session handling.
5. Full sub-chunk palette/NBT decoding and block-state registry.
6. World metadata, chunk loading, saving, and generation.
7. Player identity, chunk streaming, and gameplay.

## Development principles

- Implement behavior from documented and independently verified specifications.
- Add packet-level tests before claiming client compatibility.
- Keep the server separate from the Android companion app in the parent repository.
- Do not use proprietary Minecraft source code.
