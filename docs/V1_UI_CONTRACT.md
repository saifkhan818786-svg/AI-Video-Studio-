# V1 Desktop UI Contract (Planning Baseline)

Status: planning contract only. This document does not claim that a React, Vite, or Tauri UI exists yet.

## 1. V1 product boundary

V1 is a dependable desktop cut-editing foundation with text-first AI command preparation. It is not a full DaVinci Resolve or After Effects replacement. The first runnable UI must be a navigable editor shell; controls that are not backed by implemented core behavior must be visibly marked as unavailable or prototype-only, never presented as working.

Supported target platforms: Windows, macOS, and Linux. The project remains local-first and must not require paid APIs, subscriptions, telemetry, or runtime cloud AI services.

## 2. Workspace layout

- **Top application bar:** project name, save/dirty indicator, undo/redo availability, and primary project actions.
- **Left Media Bin:** imported asset list, search/filter, media status, and add-media entry point. Until media scanning/probing exists, use explicit empty/demo states; do not fake successful imports.
- **Center Preview:** preview surface with transport controls. Until a playback backend exists, show a clear placeholder and disabled transport controls.
- **Right Inspector:** selected asset/clip/track properties. Empty selection has a helpful empty state.
- **Bottom Timeline:** track headers, clip blocks, time ruler, selection, and scroll/zoom affordances. The first shell may render a non-editable empty timeline; editing controls stay disabled until wired to Rust commands.
- **AI Chat Board:** closed by default; may open on the right, bottom, or as a floating panel. Do not place it on the left. Suggestions should be reviewable before application; the future target is to show all 12 suggestions together with markers and before/after context.

Panels must resize without hiding critical controls. The initial layout should support a desktop workspace and a narrower responsive layout without horizontal page overflow.

## 3. Ownership and data flow

- Rust core is authoritative for project state, commands, revisions, validation, and all timeline tick arithmetic.
- SQLite in the .avs project is the authoritative persisted state. Do not introduce a parallel authoritative JSON project file.
- React/TypeScript is presentation and interaction orchestration only. It must not read/write project database files directly or implement timeline timebase math.
- UI actions call typed Tauri commands (once bindings exist); Rust returns typed snapshots/receipts/errors. The UI renders returned state and never assumes a mutation succeeded before receiving the result.
- Keep preview/media processing behind replaceable interfaces. Do not make the UI depend on a specific preview backend.
- No AI provider API, plugin system, telemetry, or network dependency is part of V1 runtime.

## 4. Interaction states

Every panel/control must define: idle, loading, empty, selected, disabled/unavailable, success, and error states as applicable. Errors must be actionable and must not silently discard project state.

For destructive or multi-entity operations, require a review/confirmation step and show the proposed effect before applying. AI-proposed edits must use a dry-run/review flow before commit.

## 5. Accessibility and usability baseline

- All interactive controls must be keyboard reachable and have visible focus.
- Use semantic labels for icon-only controls and tooltips where useful.
- Maintain readable contrast and do not communicate status by color alone.
- Support keyboard navigation between major panels; avoid focus traps.
- Avoid clipped menus, timeline controls, and inspector content at narrower widths.
- Respect reduced-motion preferences for non-essential animation.

## 6. First runnable-shell acceptance

A first UI shell is acceptable only when:
1. The app launches in the cloud build/test environment on the supported frontend target.
2. The five workspace regions render with stable empty/placeholder states.
3. Panels can be opened/closed/resized where specified without layout breakage.
4. AI Chat Board starts closed and opens only in the approved placements.
5. Keyboard focus is visible and all visible controls have accessible names.
6. Unimplemented functions are clearly disabled or labelled; no fake media import, playback, editing, or export behavior.
7. The shell does not add paid services, runtime network dependencies, or direct SQLite access from TypeScript.

## 7. Implementation order

1. Confirm Rust core API contracts and error/snapshot shapes.
2. Establish Tauri 2 shell and React/TypeScript build with cloud CI.
3. Implement static workspace layout and accessible panel state.
4. Add typed Tauri bindings for project creation/open and read-only state.
5. Wire Media Bin and timeline mutations only after the corresponding Rust commands are tested.
6. Add preview, playback, and export only behind replaceable backend contracts.
7. Add AI Chat Board review/dry-run flow after deterministic planner contracts exist.

## 8. QA handoff

Independent visual QA begins only after a runnable frontend preview exists. QA receives an exact branch, commit SHA, start command, and list of expected-working versus placeholder controls. QA is read-only: no repository edits, commits, or pushes. Findings must include severity, reproducible steps, expected/actual behavior, viewport, and screenshot evidence.
