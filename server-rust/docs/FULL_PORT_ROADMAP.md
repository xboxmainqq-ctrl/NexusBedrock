# NexoraRust — Full Nukkit-MOT Port Roadmap

## Goal

Build a standalone Minecraft Bedrock Dedicated Server core in Rust, using Nukkit-MOT as the behavioral and protocol reference. Nukkit-MOT is a reference implementation, not a runtime dependency: the finished server must not launch a JVM, embed Nukkit, or delegate gameplay to Java.

Target compatibility: Bedrock 1.26.60 first. Protocol, login, world format, and gameplay behavior must be verified against real clients and reference fixtures rather than inferred from names or packet IDs alone.

## Scope reality

The upstream Nukkit-MOT tree contains roughly 4,000 Java source files. A faithful port is a substantial multi-stage engineering project, not a one-shot language conversion. The Rust implementation will be organized around stable subsystems and tested continuously. A subsystem is not complete merely because its types compile.

## Porting rules

1. Rust is the implementation language for the server core.
2. Keep Android companion-app code separate; it is not part of this server port.
3. Use Nukkit-MOT source to understand behavior and compatibility, but redesign internals where Rust ownership, async I/O, and safety require it.
4. Preserve required upstream attribution and comply with Nukkit-MOT's LGPL-3.0 license for any derivative code. Keep license notices with copied or adapted portions and publish corresponding source under the applicable terms.
5. Do not claim compatibility until there are fixtures, unit/integration tests, and real Bedrock-client tests.
6. Prefer deterministic, bounded parsers and explicit resource limits for all untrusted network and world data.

## Completion gates

### Gate 0 — Build and protocol foundation
- [x] Rust workspace and CI skeleton
- [x] Bedrock packet framing and unsigned VarInts
- [x] Zlib/Snappy batch compression primitives
- [x] NetherNet reliable/unreliable framing primitives
- [x] WebRTC signaling and SDP identity verification foundations
- [x] Login packet parsing and partial certificate-chain validation
- [ ] Verify all protocol constants and packet layouts against 1.26.60 fixtures
- [ ] Complete modern multiplayer-token validation and end-to-end login response

### Gate 1 — World storage and block registry
- [x] Chunk coordinate and sparse block primitives
- [x] Bedrock LevelDB key encoders
- [x] Packed palette-index primitives
- [x] Little-endian NBT codec foundation
- [ ] Confirm NBT variants and exact on-disk fixtures against Nukkit-MOT
- [ ] Decode persistent block palettes
- [ ] Build canonical block-state registry and runtime-ID mapping
- [ ] Serialize and deserialize complete sub-chunks, biomes, heightmaps, block entities
- [ ] Integrate a LevelDB implementation proven compatible with Bedrock worlds
- [ ] Load, save, reopen, and migrate real Bedrock worlds without data loss

### Gate 2 — World simulation
- [ ] Seeded terrain generation and dimension providers
- [ ] Chunk request scheduling, population, caching, unload and save lifecycle
- [ ] Lighting, heightmaps, biomes, random ticks and scheduled ticks
- [ ] Block placement/breaking, collision and block updates
- [ ] World border, time, weather and dimension transitions

### Gate 3 — Players and gameplay
- [ ] Complete login handshake and StartGame sequence
- [ ] Player profiles, permissions, settings and persistent data
- [ ] Movement, authoritative validation, teleport and respawn
- [ ] Inventory, item stacks, equipment, crafting and containers
- [ ] Entities, mobs, AI, damage, effects, projectiles and vehicles
- [ ] Interactions, events, scoreboards, boss bars and forms
- [ ] Commands, command parsing, permissions and console

### Gate 4 — Server operations and extension API
- [ ] Configuration, logging, metrics and graceful shutdown
- [ ] Resource packs and experiments/game rules
- [ ] Rust-native plugin API with lifecycle, events, commands and permissions
- [ ] Plugin isolation, versioning and compatibility policy
- [ ] Admin/RCON or a documented remote management interface

### Gate 5 — Release acceptance
- [ ] Clean build and complete automated test suite
- [ ] Protocol tests for supported Bedrock 1.26.60 clients
- [ ] Real Android/Windows Bedrock client can discover, join, authenticate and remain connected
- [ ] Multiple players can move, interact, chat and see each other
- [ ] World survives restart and can be reopened by a compatible Bedrock server
- [ ] Load, soak, malformed-packet and crash-recovery tests
- [ ] Documented installation and hosting instructions

## Current implementation status

The existing Rust code is an early foundation, not a playable server. Networking/signaling, authentication primitives, NBT, palettes, chunk/world data structures and LevelDB key codecs exist in partial form. Full gameplay, real LevelDB persistence, world generation, and end-to-end Bedrock client login are still outstanding.

## Work order

Prioritize correctness in this order:

1. Make CI green and keep it green.
2. Validate protocol/authentication against authoritative 1.26.60 fixtures.
3. Finish the block-state registry and persistent sub-chunk codec.
4. Add real Bedrock-compatible LevelDB persistence.
5. Implement world generation and chunk delivery.
6. Complete player login and the minimal playable loop.
7. Expand gameplay systems toward Nukkit-MOT feature parity.
8. Add Rust-native extension APIs and production hardening.

This roadmap is the acceptance checklist for calling NexoraRust a finished core.