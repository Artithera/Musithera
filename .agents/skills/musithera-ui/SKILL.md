---
name: musithera-ui
description: Implement or review Musithera Compose, Songs, Editor, settings, playback controls, layouts, and native egui interactions while preserving their shared design language.
---

# Musithera UI

1. Inspect `src/studio.rs`, `src/studio/create.rs`, and `src/studio/panels.rs` for the existing state and styling. Read timeline, roll, or artwork modules only as needed.
2. Keep Compose the default creation surface, with the centered prompt, session navigation, and separate Songs page. Preserve the secondary Editor and its audio tools.
3. Reuse existing style helpers, colors, spacing, and controls. Avoid introducing a separate design system or extra features.
4. Use shared application state for controls present in multiple views. Distinguish app preferences from project settings and keep persistence independent of undo and exports.
5. Check empty, active, loading, error, and playback states, including narrow supported window sizes. Verify live behavior in the native app where possible.
