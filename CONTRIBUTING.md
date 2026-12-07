# Contributing to Grimr

## Branch Naming Convention

Keep `main` always buildable and passing `cargo test --workspace`. Create a dedicated branch for every phase, feature, or fix:

| Prefix | Purpose | Example |
| :--- | :--- | :--- |
| `feat/` | New features or roadmap phases | `feat/phase-2-vault-index` |
| `fix/` | Bug fixes | `fix/wikilink-subpath-resolution` |
| `docs/` | Documentation & architecture plans | `docs/plugin-api-spec` |
| `chore/` | Tooling, workspace, Rune pin bumps | `chore/bump-rune-rev` |
| `perf/` | Performance optimizations & benchmarks | `perf/fts5-batch-indexing` |
| `refactor/` | Internal code restructuring | `refactor/editor-pane-split` |

## Commit Message Standard (Conventional Commits)

Use English, imperative mood, and keep commits atomic (one clear responsibility per commit):

```text
<type>(<scope>): <short imperative summary>

[optional body explaining why and key design decisions]
```

### Types
- `feat` — new user-facing or crate capability
- `fix` — bug fix
- `refactor` — code restructuring without behavior change
- `test` — adding or updating unit, integration, or headless UI tests
- `docs` — documentation changes
- `chore` — workspace config, dependencies, maintenance
- `perf` — performance improvements
- `build` / `ci` — build scripts or CI workflows

### Scopes
- `workspace` — root `Cargo.toml`, `Cargo.lock`, `.gitignore`, Rune `[patch.crates-io]`
- `vault-core` — filesystem, atomic writes, Markdown/YAML parser, watcher, JSON Canvas
- `vault-index` — SQLite FTS5 index, link resolution, graph snapshots
- `plugin-api` — plugin manifests, events, `PluginUiNode` contracts
- `plugin-host` — sandboxed runtime, permissions, telemetry
- `app` — `grimr-app` state, theming, i18n, worker orchestration
- `ui` — Rune views, Forge Mono components, shortcuts, layouts
- `fixtures` — `tests/fixtures/` sample vaults and test data
- `plan` / `docs` — architecture plans and contributor guides

## Verification Before Merging

```powershell
cargo test --workspace
```

For UI changes, also verify headless rendering with Rune's `--snap` / `--tree` flags.
