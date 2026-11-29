# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack
Existing codebase: Rust workspace (`nexus-core` library, `nexus-cli` binary, `src-tauri`) with a Tauri 2 desktop shell around a React 19 + Vite + TypeScript UI in `app/`. Plain CSS with light/dark via `prefers-color-scheme`. The UI is one custom web design shown in a desktop window (min 800x520), the same on macOS and Windows.

## Users
Today: one person (the author) on one Mac, cleaning up project folders and Downloads. Intended later: a public release, so strangers will eventually meet the app cold. They are cautious by default because the app moves their files.

## Product Purpose
NEXUS scans folders the user picks explicitly and shows where the clutter is: true duplicate files, duplicate folders, similar-name candidates (`_v2`, `(1)`, `final`, `copy`), discovered projects, and files with sensitive-looking names. The user can then archive selected files into `~/NEXUS_Archive`, apply auto-organize rules, and undo any batch from History. Success is that the user frees space and clears clutter without ever fearing they lost something.

## Positioning
Duplicate claims are only made on a full content hash match, never on name or size. NEXUS never deletes: it moves to an archive, always previews first and can undo every run. Performance is a stated priority (Rust core, parallel hashing, SQLite cache keyed on path + size + mtime).

## Operating Context
Local-only and read-only scanning of folders the user selects (default: none). Archiving, rules and undo are the only actions that write, and each is preview-then-confirm. A CLI (`nexus scan | dupes | projects | secrets`) shares the same core. Long scans show progress and can be cancelled.

## Capabilities and Constraints
- Tabs: True duplicates, Duplicate folders, Similar names, Projects, Sensitive names, Rules, History.
- Similar-name results are candidates only; the app never claims which copy is authoritative or newest.
- Sensitive names are flagged by filename only; contents are never read or shown.
- Symlinks are never followed out of an approved folder.
- No delete, no AI, no Outlook/Slack/Teams access (pending a written IBM policy answer).
- Open: whether a public release has accounts, auto-update or telemetry is undecided.

## Brand Commitments
Name: NEXUS (letter-spaced wordmark in the header), with an "N" logo app icon. No other voice or identity commitments confirmed.

## Evidence on Hand
Design spec at `docs/superpowers/specs/2026-11-29-v0.1-scanner-design.md`. The existing UI is `app/src/` (`App.tsx`, `RulesTab.tsx`, `styles.css`). There are no testimonials, user numbers or benchmarks recorded; do not invent any.

## Product Principles
1. Trust before speed of action: every destructive-feeling step is a preview first, and every run can be undone.
2. Never over-claim: say "identical content" only for hash matches, and "candidate" for everything else.
3. Show evidence and let the user decide; the app never picks the "right" copy.
4. Stay read-only unless the user confirms an archive.
5. Fast and legible with large result sets.

## Accessibility & Inclusion
No product-specific standard established. Light and dark themes already follow the OS setting; keyboard and screen-reader use should be treated as baseline for a public release.
