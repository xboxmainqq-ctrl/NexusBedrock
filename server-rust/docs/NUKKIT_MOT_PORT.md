# Nukkit-MOT to NexoraRust porting roadmap

NexoraRust is intended to reproduce the server-side behavior and feature coverage of Nukkit-MOT in Rust, while retaining Bedrock protocol compatibility. This is a staged port, not a claim that the current network prototype is already a playable server.

## Reference project

- Upstream: https://github.com/MemoriesOfTime/Nukkit-MOT
- Reference version target: Bedrock 1.26.60 (protocol 2225), with version-specific behavior isolated where possible.
- Nukkit-MOT is the behavioral and architectural reference for server features: players, worlds, chunks, block states, generation, entities, inventories, commands, events, plugins, and persistence.
- The Rust implementation must use independent Rust APIs and data structures; do not mechanically translate Java syntax or preserve Java-specific architecture where Rust ownership, async I/O, or data-oriented design is better.

## Porting rules

1. Build a feature inventory from the upstream source before implementing each subsystem.
2. Record packet IDs, field order, serialization rules, limits, and lifecycle transitions in protocol tests.
3. Port behavior in small vertical slices, with tests before declaring a feature complete.
4. Keep Bedrock protocol/version data separate from gameplay logic.
5. Keep world storage behind a storage interface so LevelDB details do not leak into gameplay code.
6. Treat untrusted client input, NBT, chunk data, and plugin calls as bounded inputs.
7. Do not claim compatibility until a real Bedrock client can exercise the feature end to end.

## Target Rust architecture

| Nukkit-MOT subsystem | NexoraRust subsystem | Scope |
| --- | --- | --- |
| Server bootstrap/configuration | `server/`, `config/` | Startup, shutdown, settings, diagnostics |
| Network interfaces and packet codecs | `network/`, existing codec/NetherNet modules | NetherNet transport, batches, packet registry |
| Player/Login/Player data | `player/`, `login/` | Authentication, player lifecycle, movement and state |
| Level/Chunk/ChunkManager | `world/`, `chunk/` | World lifecycle, chunk coordinates, block storage and ticking |
| LevelDB/level formats | `storage/` | Persistent world metadata, chunks and player data |
| Generator/Biome/Populator | `generation/` | Seeded terrain, biomes, caves, ores and structures |
| Block/BlockState/Item | `blocks/`, `items/` | Registries, states, interactions, inventory stacks |
| Entity/Creature/AI | `entity/`, `ai/` | Entity lifecycle, movement, damage, mobs |
| Scheduler/Events | `scheduler/`, `events/` | Main tick, scheduled work, cancellable events |
| CommandMap/Permissions | `commands/`, `permissions/` | Built-in commands, roles and access checks |
| PluginManager | `plugins/` | Rust-native plugin ABI/API and lifecycle |

The table is a target module map, not a statement that these modules already exist.

## Implementation stages

### Stage 1 — Network and login foundation
- Finish NetherNet/WebRTC signaling and authenticated peer lifecycle.
- Complete the Bedrock login sequence and player identity model.
- Implement packet dispatch, negotiated compression, disconnect handling, and protocol-version gates.
- Verify with captured/constructed protocol fixtures and then a real Bedrock client.

### Stage 2 — Minimal playable server
- Add StartGame/PlayStatus and required initialization packets.
- Add a server tick loop and player session lifecycle.
- Implement spawn position, movement validation, chunk radius, and chunk delivery.
- First milestone: one authenticated player can join, see a generated spawn area, move, and disconnect cleanly.

### Stage 3 — Worlds, chunks, and persistence
- Implement world manager and independent named worlds.
- Define chunk/subchunk/block-state representations and palette serialization.
- Add LevelDB-compatible Bedrock world storage behind a storage trait.
- Save/load world metadata, chunks, and player data; test restart persistence.

### Stage 4 — Generation
- Implement deterministic seed handling and dimension settings.
- Add surface terrain, height maps, biome selection, caves, ores, and structures in stages.
- Add Nether and End generators after the Overworld pipeline is stable.
- Test deterministic output and chunk-border continuity.

### Stage 5 — Gameplay systems
- Blocks and block interactions, items, inventory and containers.
- Health, hunger, damage, effects, experience and equipment.
- Entities, mob spawning, movement and AI.
- Time, weather, lighting, physics and scheduled world updates.

### Stage 6 — Server platform
- Commands, permissions, events and configuration.
- Plugin lifecycle and a documented Rust plugin API/ABI.
- Resource packs, forms, scoreboards, boss bars and other server features.
- Performance profiling, fuzzing, load tests and compatibility matrix.

## Definition of done

A subsystem is complete only when it has:
- documented behavior and protocol/storage formats;
- unit tests for normal and malformed inputs;
- integration tests with neighboring subsystems;
- bounded memory and work limits for client-controlled data;
- an end-to-end Bedrock-client test when the feature is client-visible.

## Licensing and attribution

Nukkit-MOT is distributed under LGPL-3.0. Before copying or translating upstream implementation code, review the applicable license obligations and preserve required notices/source availability. Prefer implementing documented behavior independently; when code is derived from upstream, track the exact files and comply with the license for that derivative work.
