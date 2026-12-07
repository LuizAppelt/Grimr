---
title: Plugins and API
status: draft
tags: [plugins, psychoscript, roadmap]
---

# Plugins and API

Grimr adopts a **Plugin-First** architecture connected to [[Grimr Architecture]]. Plugins never touch a DOM; instead they emit declarative `PluginUiNode` trees.

```rust
// Code blocks should NOT leak #fake-tags or [[NotALink]] into the vault index!
fn render_badge(label: &str) -> String {
    format!("[{label}]")
}
```

## Reference Plugins (Phase 4)

1. **Daily Notes** — date template creation & navigation
2. **Templates** — dynamic variable expansion
3. **Mini-Dataview** — SQLite frontmatter query blocks
4. **Tasks** — vault-wide checkbox aggregator

- [ ] Define `plugin.toml` manifest schema
- [ ] Add 50 ms timeout guard in `plugin-host`
