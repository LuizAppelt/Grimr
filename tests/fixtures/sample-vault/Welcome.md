---
title: Welcome to Grimr
tags: [grimr, guide, local-first]
status: active
created: 2026-12-06
---

# Welcome to Grimr

**Grimr** is a native GPU-rendered, *local-first* Markdown knowledge workspace built in Rust on top of `anomalyco/rune`.

Start exploring this sample vault:
- [[Grimr Architecture|Architecture Overview]]
- [[2026-12-06|Today's Daily Note]]
- [[Plugins and API]]
- [[Performance Targets]]

> [!tip] Instant Native GPU Rendering
> No Electron, no Chromium DOM overhead — pure Rust + DX12/Vulkan/Metal via `wgpu`.

## Quick Architecture

```mermaid
flowchart LR
    UI["grimr-app (Rune GPU)"] --> Core["vault-core"]
    Core --> Index[("vault-index (SQLite FTS5)")]
    Core --> Plugins["plugin-host"]
```

## MVP Checklist

- [x] Pin `anomalyco/rune` and bootstrap workspace
- [x] Build atomic Markdown save & file tree scanner
- [ ] Split view editor with native Mermaid preview
- [ ] Switchable Dark / Light Forge Mono theme
- [ ] Bilingual UI (EN / PT-BR)
