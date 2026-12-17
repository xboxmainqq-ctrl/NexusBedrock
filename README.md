# NEXUS BEDROCK

Android companion app and Minecraft Bedrock add-on project.

## Status

Early development. The Android app currently contains a Jetpack Compose UI prototype. Live integration with Minecraft Bedrock is not implemented yet.

## Project goals

- Android companion app built with Kotlin and Jetpack Compose
- HUD and crosshair customization previews
- World markers and add-on management
- A Bedrock behavior pack, with compatibility documented against supported Script API versions

## Important limitations

The app cannot directly read Minecraft's process memory or inject an arbitrary in-game overlay. Any app-to-world data exchange must use supported Android and Bedrock mechanisms and will be implemented only after compatibility is verified.
