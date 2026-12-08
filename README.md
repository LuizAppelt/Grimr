# Grimr

> **Status: Em desenvolvimento ativo (Alpha / WIP)**
> O Grimr está em construção e ainda não possui versão de produção estável. Algumas camadas (como sistema de plugins, Live Preview híbrido e editor visual de `.canvas`) estão em progresso ou planejadas.

**Grimr** é um aplicativo de notas *local-first* escrito em **Rust** do zero (*clean-room*), compatível com os formatos abertos do Obsidian (`.md`, `[[wikilinks]]`, `#tags`, YAML *frontmatter*, *Callouts* e JSON Canvas `.canvas`), mas construído com renderização nativa na GPU via [**`anomalyco/rune`**](https://github.com/anomalyco/rune) — sem Electron nem Chromium.

---

## Por que o Grimr?

- **Renderização nativa na GPU:** DX12/Vulkan via `wgpu` no Windows/Linux e Metal no macOS, usando o tema **Forge Mono** (claro e escuro) e suporte a **EN / PT-BR**.
- **Zero travamento na UI:** leitura de disco, *file watching* (`notify`), parsing Markdown/YAML, SQLite FTS5 e resolução de grafo rodam em *worker threads* dedicadas fora da thread gráfica.
- **Seus arquivos são seus:** 100% *local-first* em arquivos `.md` comuns no disco, com salvamento atômico (arquivo temporário + rename) e cache descartável em `<vault>/.grimr/cache.db`.
- **Graph View nativo ("Constelação Forge"):** física *force-directed* própria em Rust rodando a 60–120 fps no `rune::canvas_with`, com repouso automático (0% CPU parado) e Modo Foco em tela inteira.

### Metas de Performance (Referência)

| Métrica | Meta no Grimr (Rust + Rune) | Referência típica (Electron) |
| :--- | :--- | :--- |
| Tempo de abertura (*cold start*) | `< 150 ms` | `1,5 s – 6 s` |
| Uso de RAM (Vault de 1.000 notas) | `< 80 MB` | `300 MB – 900+ MB` |
| Indexação incremental ao salvar 1 nota | `< 5 ms` | `20 ms – 200 ms` |
| Busca *full-text* em 10.000 notas | `< 20 ms` | `100 ms – 1.000 ms` |
| Fluidez (scroll / Graph View) | `60 – 120 fps` constantes | Oscilante sob carga |

---

## Arquitetura do Workspace

O projeto é organizado como um **Cargo Workspace** separando domínio, índice, plugins e interface gráfica:

```text
Grimr/
├── crates/
│   ├── vault-core/      # FS, salvamento atômico, watcher (notify), parser MD/YAML/wikilinks/tags/canvas
│   ├── vault-index/     # SQLite FTS5 (.grimr/cache.db), indexação paralela (rayon), resolução de links e grafo
│   ├── plugin-api/      # Contratos de plugins (manifest, eventos, UI declarativa) — [Fase 4]
│   ├── plugin-host/     # Isolamento, permissões e runtime sandboxed — [Fase 4]
│   └── grimr-app/       # Interface GPU em Rune (Forge Mono, editor, overlays, Graph View)
├── tests/fixtures/
│   └── sample-vault/    # Vault de exemplo usado nos testes e na execução padrão
└── implementation_plan.md
```

---

## Checklist de Desenvolvimento

Baseada no guia de arquitetura em [`implementation_plan.md`](implementation_plan.md):

### Fase 0 — Bootstrap do Ambiente e Prova de Compilação do Rune
- [x] Toolchain Rust + MSVC configurada no Windows
- [x] `anomalyco/rune` fixado com bloco `[patch.crates-io]` no `Cargo.toml`
- [x] Cargo Workspace criado com as 5 crates (`vault-core`, `vault-index`, `plugin-api`, `plugin-host`, `grimr-app`)
- [x] Janela nativa GPU + execução em modo *headless* (`Runtime` / `--scene`)

### Fase 1 — MVP Editor de Vault
- [x] Leitura de pasta local e árvore de arquivos em `vault-core` + `views/file_tree.rs`
- [x] Abertura, edição e salvamento atômico off-thread com *debounce* (300 ms) via `TextEdit`
- [x] Modos **Source**, **Split** e **Reading/Preview** (`rune-kit::Markdown` + `mermaid`)
- [x] Múltiplas abas, tema claro/escuro (**Forge Mono**) e troca de idioma (**EN / PT-BR**)

### Fase 2 — Índice, Links, Busca e Backlinks
- [x] Parser completo de YAML *frontmatter*, `[[wikilinks]]`, `![[embeds]]`, `#tags`, *headings* e *tasks* (`vault-core`)
- [x] Índice SQLite FTS5 com indexação paralela (`rayon`) e sincronização incremental via `notify` (`vault-index`)
- [x] **Quick Switcher (`Ctrl+O`)** com criação rápida de nota inexistente
- [x] **Command Palette (`Ctrl+P`)**
- [x] **Busca Global (`Ctrl+Shift+F`)** com *snippets* destacados via FTS5
- [x] **Inspector direito** com *Outline*, *Properties* e *Links* (backlinks + links de saída)
- [x] Navegação por `[[wikilinks]]` (no preview e `Ctrl+Click` no editor) com criação automática de notas inexistentes

### Fase 3 — Recursos Avançados na GPU *(em andamento)*
- [x] **Graph View nativo na GPU ("Constelação Forge"):** física *force-directed* própria em Rust, `rune::canvas_with`, pan/zoom no cursor, arrastar nós, hover destacando vizinhos em `#34D399`, nós fantasmas tracejados, busca/filtros de órfãos e fantasmas, e **Modo Foco** em tela inteira
- [x] **Callouts básicos (`> [!tip]`, etc.):** reescrita no preview Markdown
- [ ] **Callouts estilizados:** componente visual dedicado por tipo (`note`, `warning`, `tip`, etc.)
- [ ] **Filtro por tag/pasta no Graph View** e aceleração espacial (Barnes-Hut / grid) para 2.000+ nós
- [ ] **Live Preview híbrido:** ocultar sintaxe Markdown fora da linha ativa do cursor
- [ ] **JSON Canvas (`.canvas`) interativo:** visualizador e editor na GPU *(parse em `vault-core` já implementado)*

### Fase 4 — Sistema de Plugins
- [ ] Contratos finais de `plugin-api` (`manifest.rs`, `ui_schema.rs`, `events.rs`)
- [ ] `plugin-host` isolado em thread separada com permissões, *timeout* e métricas de startup/latência
- [ ] Tradutor `views/plugin_renderer.rs` (`PluginUiNode` -> elementos nativos do Rune)
- [ ] Runtime *sandboxed* (`rune-psychoscript` com *hot-reload*, mantendo interface pronta para WASM)
- [ ] 4 plugins de referência: **Daily Notes**, **Templates**, **Query / Mini-Dataview** e **Tasks**

### Fase 5 — Benchmarks, Estabilidade e Empacotamento
- [x] Benchmark sintético `bench_10k_notes` em `vault-index`
- [ ] Otimização de memória, virtualização de listas longas e anexos/imagens grandes
- [ ] Empacotamento de binário *release* (`.exe`/instalador Windows, `.app` macOS, AppImage Linux)

### Visão Futura (Em Exploração)
- [ ] **Cérebro IA Local via MCP (`grimr mcp`):** expor o Vault, o grafo (Graph-RAG local) e skills centralizadas via Model Context Protocol para agentes de IA, sem precisar reinstalar skills em cada repositório.

---

## Como Rodar e Testar

### Pré-requisitos
- Rust (edition 2024) e Cargo instalados
- No Windows: Build Tools / MSVC (para compilação nativa e DX12/wgpu)

### Executar o aplicativo
```powershell
# Abre com o vault de exemplo (tests/fixtures/sample-vault)
cargo run -p grimr-app

# Abre um Vault específico do Obsidian
cargo run -p grimr-app -- --vault "C:\caminho\para\seu-vault"
```

### Rodar testes automatizados
```powershell
# Todos os testes unitários, de integração e UI headless
cargo test --workspace

# Benchmark de 10.000 notas (release)
cargo test -p vault-index --release -- --ignored bench_10k_notes --nocapture
```

---

## Atalhos Principais

| Atalho | Ação |
| :--- | :--- |
| `Ctrl+O` | Quick Switcher (abrir ou criar nota) |
| `Ctrl+P` | Command Palette |
| `Ctrl+Shift+F` | Busca Global (FTS5) |
| `Ctrl+G` | Alternar Graph View ("Constelação Forge") |
| `Escape` | Sair do Modo Foco / fechar Graph View ou overlay |
| `Ctrl+S` | Salvar nota ativa imediatamente |
| `Ctrl+N` | Nova nota |
| `Ctrl+W` | Fechar aba ativa |
| `Ctrl+B` | Alternar barra lateral de arquivos |
| `Ctrl+1` / `2` / `3` | Alternar modo Source / Split / Preview |
| `Ctrl+Shift+T` | Alternar tema escuro / claro |

---

## Licença

Distribuído sob a licença **Apache-2.0**. Veja [`LICENSE`](LICENSE) para mais detalhes.
