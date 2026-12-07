---
title: Grimr Architecture
status: active
tags:
  - rust
  - rune
  - architecture
updated: 2026-12-06
---

# Grimr Architecture

Grimr separates disk I/O, parsing, indexing, and plugin execution strictly from the GPU render thread. See [[Performance Targets#Benchmarks]] for latency budgets.

![[Welcome#Quick Architecture]]

## Layer Breakdown

| Crate | Responsibility | Thread |
| :--- | :--- | :--- |
| `vault-core` | Filesystem, atomic writes, Markdown/YAML parser, `notify` watcher | Worker |
| `vault-index` | SQLite FTS5 search + in-memory link graph | Worker |
| `plugin-api` | Stable manifest, event & `PluginUiNode` schemas | Shared |
| `plugin-host` | Sandboxed `rune-psychoscript` execution & telemetry | Isolated |
| `grimr-app` | Forge Mono GPU interface in Rune | UI (60–120 fps) |

## Rendering Pipeline

```mermaid
sequenceDiagram
    participant U as User (UI Thread)
    participant C as vault-core (Worker)
    participant D as Local Disk (.md)
    U->>C: Edit note (300ms debounce)
    C->>D: Write temp file + atomic rename
    C-->>U: Saved confirmation + updated metadata
```

## Open Tasks

- [x] Define `NoteId` normalized `/` path convention #rust
- [x] Implement atomic write helper with temp file + rename
- [ ] Wire live file watcher debounce events #phase2
