# AI Video Studio

React + TypeScript + Vite first-run editor workspace shell.

## Development

Requires Node.js 20 or newer.

```bash
npm install
npm run dev
```

Create a production build:

```bash
npm run build
npm run preview
```

## Current scope

The shell contains the Media Bin, Preview canvas, Inspector empty state, visual timeline, and optional AI Assistant panel. The AI panel starts closed. Layout and panel interactions are present.

Media import, playback, timeline editing, AI planning, project persistence, and export are intentionally disabled or labelled as not connected. This UI does not yet connect to Tauri or the Rust/SQLite core and must not be described as a usable video editor.

The Rust core remains authoritative for project state and timeline time arithmetic. This frontend is presentation-only.

## Accessibility

Visible keyboard focus, accessible labels for icon controls, responsive narrow layouts, and reduced-motion support are included in the initial shell.
