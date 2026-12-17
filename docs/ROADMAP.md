# NEXUS BEDROCK — roadmap

## Phase 1: Android companion foundation
- [x] Kotlin + Jetpack Compose project scaffold
- [x] Main navigation and feature preview screens
- [x] Persistent local settings for modules and HUD
- [x] Crosshair Studio with editable preview
- [x] Android screen-overlay prototype for showing the configured crosshair over other apps (requires user permission; device/game compatibility still needs testing)
- [ ] Export/import of app configuration

## Phase 2: In-game companion features
- [ ] Test crosshair overlay on physical Android devices with Minecraft Bedrock in foreground
- [ ] Add overlay lifecycle/status handling and document Android permission steps
- [ ] Implement world marker export/import and a supported handoff into Bedrock

## Phase 3: Bedrock add-on
- [ ] Select and pin a supported Minecraft Bedrock Script API version
- [ ] Implement world-side coordinates and marker commands
- [ ] Package and validate a .mcpack
- [ ] Test import and behavior on Android Bedrock

## Phase 4: Interoperability
- [ ] Evaluate supported Android file handoff and Bedrock world export/import
- [ ] Document exact user steps and platform/version limits
- [ ] Only then consider a relay or live companion connection

## Non-goals
No process-memory reading, arbitrary game injection, anti-cheat bypass, or claims of an in-game overlay without a supported implementation.
