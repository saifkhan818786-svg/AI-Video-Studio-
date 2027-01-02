# AI Video Studio

AI Video Studio is a local-first desktop video-editing application. The V1 foundation uses a React/TypeScript interface, Tauri 2 desktop shell, and Rust/SQLite project core.

## Part 1 — Rust project foundation

The Rust core in \`ai-video-studio-core-v0.1.5/\` owns the authoritative \`.avs\` SQLite project state, command journal, undo/redo, project configuration, backup/restore, entity validation, media path validation, and integer timeline timebase.

## Part 2 — desktop UI and integration

The desktop app is under active integration:
- React editor workspace and media bin.
- Tauri 2 commands own project create/open/close/save, asset linking, track creation/renaming, clip creation/trim/move/split/deletion, undo/redo, and backup/restore.
- Clip deletion is journaled and can be undone; track renaming is persisted through the same Rust command path.
- Missing or moved media can be relinked to a new external file without recreating the asset.
- Mobile-width web layouts expose Media and Inspector panels through working top-bar toggles; desktop remains the primary Tauri target.
- The Save button and Ctrl+S explicitly flush the committed `.avs` database; each successful edit is already committed transactionally.
- The UI reads snapshots from Rust and never accesses SQLite or the filesystem directly.
- Timeline edits are submitted as integer frame positions; Rust converts them to the project's authoritative integer tick timebase.
- Timeline zoom adjusts the visible range and ruler; tracks are selectable for rename, and clip deletion is undoable.
- Media files are linked in place; this milestone does not copy them into the project.

## Build

Requires Node.js 20+, Rust 1.85.1+, and Tauri 2 platform prerequisites.

\`\`\`bash
npm install
npm run tauri dev
\`\`\`

Production desktop bundle:

\`\`\`bash
npm run tauri build
\`\`\`

## Current limitations

Media probing, thumbnail/waveform generation, preview playback, proxy generation, rendering/export, colour grading, transitions, and AI edit planning are not implemented by this milestone. The preview canvas is an explicit placeholder. Do not treat a successful shell build as evidence that these later features exist.

All edits that are implemented are committed through the Rust command engine to the local \`.avs\` database. The application does not require paid APIs or cloud runtime services.
