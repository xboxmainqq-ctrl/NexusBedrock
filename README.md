# NEXUS BEDROCK

An Android companion app for Minecraft Bedrock, built with Kotlin and Jetpack Compose.

## Current status

The repository now contains the first Android application scaffold and a working-in-progress UI prototype. It is **not yet a launcher**, does not install or start Minecraft, and does not currently synchronize live game state.

### Included in this commit series

- Android Gradle project configuration (AGP 8.7.3, Kotlin 2.0.21, Compose)
- Dark NEXUS interface with Home, Modules, HUD, Worlds, and Settings sections
- Interactive module toggles with local persistence
- HUD preview controls with saved scale and opacity
- Crosshair Studio with four styles, color presets, size and thickness controls
- Local world marker list with create, copy coordinates and delete actions
- Crosshair Studio with four styles, color presets, size and thickness controls
- Project roadmap and integration constraints

## Open in Android Studio

1. Open this repository as an existing Gradle project.
2. Use JDK 17.
3. Allow Android Studio to sync the Gradle project.
4. Run the `:app` configuration on an Android 8.0+ device or emulator.

The Gradle wrapper is not included yet; use an installed Gradle distribution or generate the wrapper from Android Studio/Gradle before command-line builds.

## Planned work

See [docs/ROADMAP.md](docs/ROADMAP.md).

## Minecraft Bedrock integration

The Android app cannot freely inspect Minecraft's process memory or inject an arbitrary in-game HUD. Bedrock scripting runs in a sandbox, so the exact supported APIs and Android file-handoff workflow must be validated before promising live synchronization.

The Behavior Pack is not included yet. It will be added after its manifest and Script API dependency are checked against a specific Bedrock release.

## License

No license has been selected yet. All rights reserved by the repository owner unless a license is added.
