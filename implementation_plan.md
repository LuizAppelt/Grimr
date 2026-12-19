# Plano de Arquitetura e Implementação — Grimr (Rust + Rune)

## Objetivo

Projetar e construir o **Grimr**, em implementação ***clean-room*** (do zero, sem engenharia reversa), um aplicativo de notas *local-first* compatível com os formatos abertos do Obsidian (`.md`, `[[wikilinks]]`, `#tags`, YAML *frontmatter*, *Callouts* e JSON Canvas `.canvas`), porém drasticamente mais leve e fluido:

- **Renderização nativa na GPU:** construído sobre o framework [**`anomalyco/rune`**](https://github.com/anomalyco/rune) (Metal no macOS, DX12/Vulkan via `wgpu` no Windows/Linux, WebGPU na web), eliminando o peso do Electron/Chromium.
- **Processamento multithread fora da UI:** leitura de disco, *file watching*, parsing de Markdown, grafo de links e busca *full-text* rodam em *worker threads* em Rust — a *thread* da interface nunca bloqueia.
- **Arquitetura *Plugin-First*:** projetado desde o Dia 1 com contratos limpos de eventos, comandos, consultas ao índice e *slots* declarativos de UI, permitindo recriar plugins populares (estilo *Dataview*, *Daily Notes*, *Templates*, *Tasks*, *Kanban*) sem acesso livre ao DOM e sem degradar o *startup* nem a fluidez.

### Metas de Performance (Referência)

| Métrica | Meta no Projeto (Rust + Rune) | Referência típica (Electron) |
| :--- | :--- | :--- |
| Tempo de abertura (*cold start*) | < 150 ms | 1,5 s – 6 s (com plugins) |
| Uso de RAM (Vault de 1.000 notas) | < 80 MB | 300 MB – 900+ MB |
| Indexação incremental ao salvar 1 nota | < 5 ms | 20 ms – 200 ms |
| Busca *full-text* em 10.000 notas | < 20 ms | 100 ms – 1.000 ms |
| Taxa de quadros (scroll / Graph View) | 60 – 120 fps constantes | Oscilante sob carga |

---

## Revisão do Usuário Necessária

> [!IMPORTANT]
> **Dependência pré-release (`anomalyco/rune`):** O Rune está em desenvolvimento ativo (pré-release) e exige fixar um commit específico (`rev`) no `Cargo.toml`, além de replicar o bloco `[patch.crates-io]` do repositório do Rune na raiz do workspace. Na **Fase 0**, o primeiro passo deve ser inspecionar o `Cargo.toml` mais recente de `anomalyco/rune` (ou rodar `rune new`) para copiar o `rev` e os *patches* exatos daquele momento.

> [!NOTE]
> **Recursos que o próprio Rune já entrega prontos:**
> - `rune-edit`: edição de texto *rich text* (`TextEdit`), múltiplas seleções (*multi-caret*), histórico de *undo/redo* e pontes nativas de IME (Windows/macOS/Linux).
> - `rune-kit`: biblioteca de componentes tematizáveis com `feature = "markdown"` (CommonMark + tabelas GFM + *syntax highlight* para ~80 linguagens) e `feature = "mermaid"` (diagramas Mermaid nativos na GPU via `rune-mermaid`).
> - `rune-psychoscript`: integração de *scripting* JS *sandboxed* com *hot-reload* (`--plugin-hot`), além de modo *headless* (`--snap`, `--tree`, `--script`) para testes visuais automatizados.

---

## Decisões de Arquitetura Definidas

- **Nome do projeto e convenções:** **Grimr** (binário `grimr`, diretório de metadados/cache/plugins dentro do Vault em `.grimr/`).
- **Identidade visual e idioma:** tema **Forge Mono** (alta densidade estilo IDE, rail lateral estreito, acento esmeralda `#34D399`/`#059669`, modos Escuro e Claro) com **i18n nativo EN + PT-BR**.
- **Leveza e mídia (Ponytail `full` em `AGENTS.md`):** `rune` configurado com `default-features = false` (cortando `audio-decode`, `ogg-audio`, `web-video`, `hunspell`) e suporte nativo a **JPEG XL (`.jxl`)** via `rune-image/jxl` (`jxl-oxide`), além de `png`/`jpeg`/`webp`/`svg`.
- **Separação Core vs. Plugins:**
  - **Core nativo em Rust (`vault-core`, `vault-index`):** parser Markdown/YAML, *file watcher*, cache/índice SQLite FTS5 (`rusqlite` `bundled`), busca, grafo de links e persistência atômica.
  - **Plugins em `rune-psychoscript` (`plugin-api`, `plugin-host`):** UI customizada declarativa, comandos, eventos de nota, automações e integrações consumindo exclusivamente as APIs expostas pelo core (com a *trait* `PluginRuntime` desacoplada caso se deseje adicionar WASM no futuro).
- **Estratégia do Editor:** iniciado na **Fase 1** com **Modo Fonte + Preview / Split View** (`rune_kit::CodeEditor` + `rune_kit::Markdown` + `mermaid`) e evoluindo para **Live Preview híbrido** na **Fase 3B**.
- **Alvo inicial de plataforma:** Windows Desktop primeiro (DX12/Vulkan via `wgpu`), mantendo o código 100% portátil para macOS e Linux.
- **Fluxo Git:** branches por fase/feature e *Conventional Commits* atômicos em inglês conforme [CONTRIBUTING.md](CONTRIBUTING.md).

---

## Arquitetura do Sistema

### 1. Visão Geral das Camadas (Cargo Workspace)

O projeto será estruturado como um **Cargo Workspace** modular, separando estritamente o domínio/dados da camada gráfica do Rune:

```mermaid
flowchart TD
    UI["grimr-app (Rune GPU App)"]
    PH["plugin-host (rune-psychoscript + Scheduler)"]
    PA["plugin-api (Contratos, Eventos, Slots de UI)"]
    VI["vault-index (SQLite FTS5 + Grafo em Memoria)"]
    VC["vault-core (FS, Watcher notify, Parser MD/YAML)"]
    FS["Disco Local (Pasta do Vault: .md, .canvas, anexos)"]

    UI --> VC
    UI --> VI
    UI --> PH
    PH --> PA
    PH --> VI
    PH --> VC
    VI --> VC
    VC --> FS
```

### 2. Modelo de Concorrência (Zero Travamento na UI)

Toda operação de I/O, parsing, busca e execução de plugin acontece fora da *thread* de renderização:

```mermaid
sequenceDiagram
    participant User as Usuario (GPU UI Thread)
    participant Core as Worker Pool (Tokio / Rayon)
    participant Index as SQLite FTS5 + Grafo
    participant Plugin as Plugin Host (Thread Isolada)

    User->>Core: Edita nota e salva (debounce 300ms)
    Core->>Core: Grava .md atomicamente no disco
    Core->>Index: Re-parseia apenas a nota alterada
    Index-->>User: Envia Delta (novos links, backlinks, outline)
    Core->>Plugin: Dispara evento on_file_save (assincrono)
    Plugin->>Index: Consulta indice (somente leitura)
    Plugin-->>User: Retorna estado declarativo do Slot UI
    User->>User: Rune reconcilia view() a 60-120 fps
```

### 3. Decisões Técnicas por Camada

| Camada | Crate / Tecnologia | Por que escolher esta opção |
| :--- | :--- | :--- |
| **UI & GPU** | `rune`, `rune-kit`, `rune-edit` | Renderização direta na GPU, componentes tematizáveis, Markdown/Mermaid prontos e testes *headless*. |
| **Parsing Markdown** | `pulldown-cmark` + parser leve de `[[wikilinks]]` e `#tags` | Extremamente rápido, *zero-copy* onde possível, fácil de extrair AST de cabeçalhos, links, tarefas e blocos de código. |
| **Frontmatter (Properties)** | `serde_yaml` (ou `yaml-rust2`) | Compatibilidade direta com o formato de *Properties* do Obsidian. |
| **Watcher de Disco** | `notify` + `notify-debouncer-mini` | Detecta mudanças feitas fora do app (Git, Syncthing, editor externo) em tempo real. |
| **Índice, Busca & Queries** | `rusqlite` (com `bundled` + `FTS5`) + `petgraph` (ou mapa de adjacência) | Arquivo único de cache (`.grimr/cache.db`) descartável e reconstruível; FTS5 entrega busca *full-text* instantânea e SQL serve de motor nativo para queries estilo Dataview. |
| **Paralelismo** | `rayon` (CPU/indexação inicial) + `tokio` ou `crossbeam-channel` (eventos assíncronos) | Indexação inicial de 10.000 notas em paralelo usando todos os núcleos da CPU. |
| **JSON Canvas** | `serde` + `serde_json` (spec `jsoncanvas.org` v1.0) | Compatibilidade aberta com arquivos `.canvas` do Obsidian. |

---

## Mudanças Propostas (Estrutura do Novo Projeto)

Abaixo está o layout completo de arquivos e módulos para ser criado no novo repositório.

### Raiz do Workspace

#### [NEW] `Cargo.toml`
Define o workspace com todas as crates e concentra o *pin* do `anomalyco/rune` e os `[patch.crates-io]` exigidos pelo Cargo:

```toml
[workspace]
resolver = "2"
members = [
    "crates/vault-core",
    "crates/vault-index",
    "crates/plugin-api",
    "crates/plugin-host",
    "crates/grimr-app",
]

[workspace.dependencies]
serde = { version = "1", features = ["derive"] }
serde_json = "1"
serde_yaml = "0.9"
thiserror = "2"
tracing = "0.1"
crossbeam-channel = "0.5"
rayon = "1"
pulldown-cmark = "0.13"
notify = "8"
rusqlite = { version = "0.33", features = ["bundled", "fts5"] }

# Fixar o commit exato obtido na Fase 0 a partir de anomalyco/rune
rune = { git = "https://github.com/anomalyco/rune", rev = "<RUNE_REV>" }
rune-kit = { git = "https://github.com/anomalyco/rune", rev = "<RUNE_REV>", features = ["markdown", "mermaid"] }
rune-edit = { git = "https://github.com/anomalyco/rune", rev = "<RUNE_REV>" }

# Na Fase 0, copiar exatamente o bloco [patch.crates-io] do Cargo.toml do anomalyco/rune
# (ex.: winit, parley_engine, wgpu-hal, naga, accesskit_*, etc.)
```

---

### Camada 1 — `crates/vault-core` (Domínio, Arquivos e Parsing)

Responsável por tudo que envolve o sistema de arquivos e a gramática compatível com Obsidian, sem nenhuma dependência de UI.

#### [NEW] `crates/vault-core/src/lib.rs`
Exporta os módulos principais: `vault`, `document`, `parser`, `watcher`, `canvas`.

#### [NEW] `crates/vault-core/src/document.rs`
Modelos imutáveis/serializáveis de uma nota:

```rust
use std::path::PathBuf;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NoteId(pub String); // Caminho relativo normalizado com '/' (ex.: "projetos/ideias.md")

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedNote {
    pub id: NoteId,
    pub abs_path: PathBuf,
    pub title: String,
    pub content_hash: u64,
    pub modified_unix_ms: i64,
    pub frontmatter: serde_json::Value, // YAML convertido para JSON normalizado
    pub tags: Vec<String>,
    pub wikilinks: Vec<WikiLink>,
    pub headings: Vec<Heading>,
    pub tasks: Vec<TaskItem>,
    pub code_blocks: Vec<CodeBlock>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WikiLink {
    pub target: String,        // ex.: "Outra Nota"
    pub subpath: Option<String>, // ex.: "#Seção" ou "#^bloco"
    pub alias: Option<String>, // ex.: "texto exibido"
    pub is_embed: bool,        // ![[...]]
    pub byte_range: (usize, usize),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub byte_offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskItem {
    pub line: usize,
    pub checked: bool,
    pub text: String,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeBlock {
    pub language: String,      // ex.: "dataview", "kanban", "mermaid", "rust"
    pub content: String,
    pub byte_range: (usize, usize),
}
```

#### [NEW] `crates/vault-core/src/parser.rs`
- Extração de YAML *frontmatter* (`--- ... ---` no início do arquivo).
- Parsing com `pulldown-cmark` habilitando tabelas, *strikethrough* e *tasklists*.
- Scanner dedicado para `[[wikilinks]]`, `![[embeds]]`, `#tags` (ignorando texto dentro de blocos de código) e *Callouts* (`> [!tipo]`).

#### [NEW] `crates/vault-core/src/watcher.rs`
- Envolve `notify` com *debounce* (150–300 ms) para emitir eventos `VaultFsEvent::{Created, Modified, Removed, Renamed}` para o canal do indexador.
- Ignora pastas ocultas como `.git/`, `.obsidian/` (lida apenas quando necessário para compatibilidade) e `.grimr/`.

#### [NEW] `crates/vault-core/src/canvas.rs`
- Estruturas `serde` seguindo a especificação aberta **JSON Canvas 1.0** (`nodes`: text/file/link/group; `edges`: fromNode/toNode/label/color).

---

### Camada 2 — `crates/vault-index` (Banco de Cache, FTS5 e Grafo)

Mantém o índice rápido em `<vault>/.grimr/cache.db` (100% descartável — a fonte da verdade continua sendo os arquivos `.md`).

#### [NEW] `crates/vault-index/src/schema.sql`

```sql
CREATE TABLE IF NOT EXISTS notes (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    content_hash INTEGER NOT NULL,
    modified_ms INTEGER NOT NULL,
    frontmatter_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS links (
    source_id TEXT NOT NULL,
    target_raw TEXT NOT NULL,
    resolved_target_id TEXT,
    is_embed INTEGER NOT NULL,
    FOREIGN KEY (source_id) REFERENCES notes(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS tags (
    note_id TEXT NOT NULL,
    tag TEXT NOT NULL,
    FOREIGN KEY (note_id) REFERENCES notes(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS tasks (
    note_id TEXT NOT NULL,
    line_num INTEGER NOT NULL,
    checked INTEGER NOT NULL,
    text TEXT NOT NULL,
    FOREIGN KEY (note_id) REFERENCES notes(id) ON DELETE CASCADE
);

CREATE VIRTUAL TABLE IF NOT EXISTS notes_fts USING fts5(
    id UNINDEXED,
    title,
    body,
    tags,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE INDEX IF NOT EXISTS idx_links_source ON links(source_id);
CREATE INDEX IF NOT EXISTS idx_links_target ON links(resolved_target_id);
CREATE INDEX IF NOT EXISTS idx_tags_tag ON tags(tag);
```

#### [NEW] `crates/vault-index/src/lib.rs`
- **Indexação inicial paralela:** lê arquivos modificados comparando `(modified_ms, content_hash)` com `rayon`, e persiste em uma única transação SQLite.
- **Resolução de `[[wikilinks]]`:** algoritmo compatível com o Obsidian (match por caminho exato -> caminho mais curto único -> busca *case-insensitive*).
- **Consultas prontas para UI e Plugins:**
  - `search_full_text(query, limit)` (usa `FTS5` com *snippets* e ranking BM25)
  - `quick_switch(fuzzy_query, limit)` (busca por título/caminho)
  - `backlinks_of(note_id)` e `outgoing_links_of(note_id)`
  - `graph_snapshot()` (retorna nós + arestas + grau de conexões para o *Graph View* na GPU)
  - `query_notes(filter)` (base nativa para queries estilo *Dataview*)

---

### Camada 3 — `crates/plugin-api` (Contratos Estáveis de Extensão)

Crate leve e sem lógica pesada que define tudo o que um plugin pode declarar, consultar e renderizar.

#### [NEW] `crates/plugin-api/src/manifest.rs`
Formato do `plugin.toml` dentro de `<vault>/.grimr/plugins/<plugin-id>/`:

```toml
id = "daily-notes"
name = "Daily Notes"
version = "0.1.0"
api_version = 1
runtime = "psychoscript" # ou "wasm" no futuro
entry = "main.js"
permissions = [
    "vault:read",
    "vault:write",
    "index:query",
    "ui:sidebar",
    "ui:commands",
]
```

#### [NEW] `crates/plugin-api/src/ui_schema.rs`
Em vez de manipular DOM, o plugin devolve uma árvore declarativa simples que o `grimr-app` traduz em elementos nativos do Rune:

```rust
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PluginUiNode {
    Column { gap: f32, children: Vec<PluginUiNode> },
    Row { gap: f32, children: Vec<PluginUiNode> },
    Text { value: String, tone: Option<String> },
    Button { label: String, action_id: String, payload: serde_json::Value },
    Checkbox { label: String, checked: bool, action_id: String, payload: serde_json::Value },
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
    NoteLink { note_id: String, label: String },
    Badge { text: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum UiSlot {
    LeftSidebar { panel_id: String, title: String, icon: String },
    RightSidebar { panel_id: String, title: String, icon: String },
    StatusBar { item_id: String, priority: i32 },
    CodeBlock { language: String }, // ex.: "dataview", "kanban", "tasks"
    Modal { modal_id: String, title: String },
}
```

#### [NEW] `crates/plugin-api/src/events.rs`
- `PluginCommand { id, title, default_shortcut }`
- `PluginEvent`: `VaultLoaded`, `NoteOpened(NoteId)`, `NoteSaved(NoteId)`, `CommandInvoked(String)`, `UiActionTriggered { action_id, payload }`, `RenderCodeBlock { language, source, note_id }`.
- `HostRequest` (o que o plugin pode pedir ao host, validado por `permissions`): `ReadNote`, `WriteNote`, `CreateNote`, `QueryIndex`, `OpenNote`, `ShowNotice`.

---

### Camada 4 — `crates/plugin-host` (Isolamento, Permissões e Runtimes)

#### [NEW] `crates/plugin-host/src/lib.rs`
- **Descoberta e carregamento:** lê `.grimr/plugins/*/plugin.toml`, verifica `api_version` e permissões.
- **Execução isolada:** roda em *thread(s)* dedicada(s) com *timeout* por chamada (ex.: 50 ms para renderização de bloco) para que um plugin travado jamais congele a interface.
- **Métricas integradas:** mede automaticamente o tempo de *startup* e tempo médio de resposta de cada plugin (exibido no painel de configurações).
- **Trait `PluginRuntime`:**
  - Implementação principal: `PsychoscriptRuntime` (via `rune-psychoscript`, com *hot-reload* para UI customizada, comandos, eventos de nota, automações e integrações) + `NativePlugin` para módulos *built-in* em Rust.
  - Extensão opcional futura: `WasmRuntime` (`wasmtime` / `extism`), sem alterar os contratos da `plugin-api`.

---

### Camada 5 — `crates/grimr-app` (Interface GPU no Rune)

#### [NEW] `crates/grimr-app/src/state.rs`
Estado reativo central da aplicação (`AppState`), seguindo o modelo declarativo `UI = f(state)` do Rune:
- `vault_path: Option<PathBuf>`
- `file_tree: FileTreeState` (pastas colapsáveis + filtro)
- `tabs: Vec<TabState>` + `active_tab: usize`
- `editor_mode: EditorMode` (`Source`, `Split`, `Reading`, e futuramente `LivePreview`)
- `active_editor: TextEdit` (`rune-edit`)
- `right_panel: RightPanelTab` (`Backlinks`, `Outline`, `Plugin(panel_id)`)
- `quick_switcher: Option<QuickSwitcherState>` (`Ctrl+O`)
- `command_palette: Option<CommandPaletteState>` (`Ctrl+P`)
- `global_search: SearchState` (`Ctrl+Shift+F`)
- `graph_view: GraphViewState` (posições dos nós, câmera pan/zoom, simulação de forças)
- `plugin_slots: HashMap<UiSlotKey, PluginUiNode>`

#### [NEW] `crates/grimr-app/src/main.rs` e `crates/grimr-app/src/views/`
Divisão limpa das telas em submódulos:
- `views/shell.rs`: layout principal (barra lateral esquerda redimensionável, área de abas/editor no centro, barra lateral direita, barra de status).
- `views/file_tree.rs`: árvore virtualizada de arquivos do Vault.
- `views/editor.rs`: integração do `rune-edit::TextEdit` + `rune-kit::Markdown` (com `mermaid` e *syntax highlighting*).
- `views/overlays.rs`: *Quick Switcher*, *Command Palette* e busca global.
- `views/graph.rs`: visualização de grafo renderizada direto na GPU (quads/círculos e linhas com *pan*, *zoom* e clique para abrir nota).
- `views/plugin_renderer.rs`: tradutor de `PluginUiNode` -> elementos nativos do Rune (`col()`, `row()`, `text()`, botões do `rune-kit`).

---

## Roadmap Faseado de Implementação (Otimizado)

Cada fase termina com um software compilando, testável (`cargo test --workspace`) e verificável via snapshots *headless* do Rune. A ordem abaixo prioriza **uso diário real** e **reaproveitamento de infraestrutura** (evitando retrabalho entre fases).

### Fase 0 — Bootstrap do Ambiente e Prova de Compilação do Rune ✅ Concluída
- [x] Toolchain Rust + MSVC validada no Windows.
- [x] Cargo Workspace com 5 crates criado e `anomalyco/rune` pinado (`620abe04`) com `[patch.crates-io]` e `[profile.dev]` otimizado.
- [x] Snapshot *headless* DX12/wgpu validado + `tests/fixtures/sample-vault` completo.

### Fase 1 — MVP Editor de Vault (Forge Mono + i18n) ✅ Concluída
- [x] `vault-core`: árvore de arquivos, proteção contra *path traversal*, salvamento atômico (arquivo temporário + `sync_all` + rename), parser de YAML/wikilinks/tags/headings/tasks, modelo JSON Canvas 1.0 e *watcher* `notify`.
- [x] `grimr-app`: shell **Forge Mono** (Claro/Escuro), **i18n EN + PT-BR**, múltiplas abas, `CodeEditor` com números de linha e destaque de `[[wikilinks]]`, modos **Fonte / Split / Preview** com tabelas GFM, Mermaid nativo na GPU e checkboxes clicáveis, inspetor direito (Sumário / Propriedades / Backlinks).

### Fase 2 — O "Coração" do Obsidian + Build Enxuto + Grafo Base ✅ Concluída
- [x] Corte de features ociosas do `rune` (`default-features = false`) + habilitação nativa de **JPEG XL (`jxl`)** — binário *release* medido em **35,81 MB**.
- [x] `vault-index`: SQLite FTS5 (`rusqlite` `bundled`), indexação paralela com `rayon`, resolução de `[[wikilinks]]` compatível com Obsidian, sincronização incremental via `notify` e snapshot de grafo em memória (sem `petgraph`/`tokio`).
- [x] Benchmark sintético de **10.000 notas / 40.000 links** validado: `rebuild_full = 1.07s`, `incremental_apply = 17.18ms`, `search_full_text = 324µs`, `graph_snapshot = 54.16ms`.
- [x] Overlays Forge Mono fora da UI thread: **Quick Switcher (`Ctrl+O`)**, **Command Palette (`Ctrl+P`)**, **Busca Global (`Ctrl+Shift+F`)** com *snippets* e criação de notas ao clicar em `[[wikilink]]` inexistente.
- [x] **Graph View "Constelação Forge" (v1)** adiantado da Fase 3: física *force-directed* própria em Rust com *auto-sleep*, `rune::canvas_with` (fundo pontilhado, nós reais escalados por grau, nós fantasmas tracejados, hover `#34D399`, drag/pan/zoom/duplo-clique e modo foco `Ctrl+G`).

---

### Marco de Consolidação (Antes da Fase 3A) ✅ Concluído
- [x] Revisar/limpar os 3 avisos de `dead_code` em `crates/grimr-app/src/graph.rs` e fazer merge da `feat/phase-2-constelacao-forge` na `main` (mantendo `main` verde).

### Fase 3A — Experiência de Uso Diário (Daily-Driver Essentials) ✅ Concluída
> *Por que vem primeiro:* transforma o Grimr em substituto diário real do Obsidian reaproveitando imediatamente o `vault-index` já pronto, antes de adicionar complexidade de plugins ou motores 2D extras.

- [x] **Persistência de sessão (`.grimr/state.json` + config global do último Vault):**
   - Lembrar último Vault aberto, abas abertas, aba ativa, modo do editor (`Source`/`LivePreview`/`Split`/`Reading`), tema (Escuro/Claro), idioma (`EN`/`PT-BR`) e estado/largura das barras laterais.
- [x] **CRUD de arquivos na árvore + Rename inteligente:**
   - Criar nota, criar pasta, deletar com confirmação e renomear nota direto pela árvore/atalho `F2`.
   - **Link-update automático no rename:** reescrever `[[wikilinks]]` afetados usando escrita atômica (`vault-core`), preservando `#subpath`, `|alias` e ignorando trechos de código.
- [x] **Navegação e ergonomia do workspace:**
   - **Outline clicável:** clicar em um heading no inspetor posiciona o cursor no trecho correspondente.
   - **Painéis redimensionáveis:** divisores arrastáveis para ajustar largura das sidebars esquerda/direita e proporção do Split View.
- [x] **Autocomplete inline de `[[wikilinks]]` e `#tags`:**
   - Barra leve ancorada ao editor ao digitar `[[` ou `#` (clique ou `Tab`), sem bloquear a UI thread.
- [x] **Callouts estilizados + Mídia real (`.jxl`/anexos) + Transclusão `![[Nota#Seção]]`:**
   - Renderização de `> [!note]`, `> [!tip]`, `> [!warning]`, `> [!danger]` e cards `[EMBED]` via `Markdown::quote_frame` no estilo Forge Mono.
   - Resolução segura de imagens (`.jxl`, `.png`, `.webp`, `.svg`) via `ImageCache::file` e transclusão real de `![[Nota#Seção]]`.
- **Critério de pronto (Fase 3A):** validado com testes automatizados (`vault-core`, `grimr-app` headless) e snapshot GPU `phase3a_split.png`.

### Fase 3B — Recursos Avançados na GPU (Live Preview, Canvas 2D e Grafo 2k+) ✅ Concluída
> *Por que vem depois da 3A:* reaproveita a infraestrutura de câmera/canvas do Constelação Forge e do parser/transclusão da 3A.

- [x] **Live Preview híbrido (`Ctrl+4`):** esconder sintaxe Markdown fora da linha ativa do cursor (`# `, `**`, `*`, `` ` ``, `[[`/`]]`, `target|`) e revelar a sintaxe crua ao entrar na linha (`crates/grimr-app/src/live_preview.rs`).
- [x] **JSON Canvas (`.canvas`) 2D na GPU:** quadro interativo em `rune::canvas_with` com grade pontilhada, auto-fit de câmera, pan/zoom, grupos, arestas com setas e rótulos, cartões arrastáveis com salvamento atômico fiel à spec JSON Canvas 1.0, `+ Card` e duplo clique em nós `File` (`crates/grimr-app/src/views/canvas.rs`).
- [x] **Escala do Graph View para 2.000+ nós + filtro por `#tag`/pasta:** repulsão `O(N²)` substituída por **Barnes-Hut (quadtree em arena plana em Rust puro)** acima de 64 nós + suporte a `#tag` e `path:<pasta>` na busca flutuante (`crates/grimr-app/src/graph.rs`, `views/graph.rs`).
- **Critério de pronto (Fase 3B):** validado com teste Barnes-Hut 2.000 nós, teste headless Live Preview + Canvas 2D e snapshots GPU `phase3b_live_preview.png` e `phase3b_canvas_2d.png`.

### Fase 4 — Sistema de Plugins e Recriação dos Essenciais ✅ Infraestrutura Concluída *(4 plugins de referência adiados conforme pedido do usuário)*
- [x] Finalizar `plugin-api` (`plugin.toml`/`plugin.json`, permissões, eventos `VaultLoaded`/`NoteOpened`/`NoteSaved`/`RenderCodeBlock`, `PluginUiNode`) e `plugin-host` (execução isolada por *worker* com *timeout* de 50 ms, hot-reload e telemetria por plugin).
- [x] Conectar `views/plugin_renderer.rs` para traduzir `PluginUiNode` em elementos nativos do Rune (`Sidebar`, `StatusBar`, `Modal`, `CodeBlock`) com ativação/desativação em tempo real no inspetor.
- [ ] *(Adiado conforme pedido do usuário)* Implementar **4 plugins de referência** validando toda a API:
  1. **Daily Notes** (comandos + criação por template de data);
  2. **Templates** (inserção de variáveis dinâmicas no editor);
  3. **Query / Mini-Dataview** (bloco ```` ```query ```` consultando o SQLite de *frontmatter* já existente e renderizando `PluginUiNode::Table`);
  4. **Tasks** (painel lateral + bloco agregando checkboxes `- [ ]` de todo o Vault com clique para marcar concluído).
- **Critério de pronto (Fase 4 — Infraestrutura):** validado com testes unitários e de integração (`plugin-api`, `plugin-host`) e teste headless `headless_plugin_renderer_and_live_toggle` (instalar/desabilitar/recarregar plugin sem reiniciar o app e sem travar a UI).

### Fase 5 — Escala Extrema, Estabilidade e Empacotamento ✅ Concluída
- [x] **Virtualização da árvore de arquivos:** `views/file_tree.rs` virtualizado com cache reativo (`FileTreeCache` / janelamento de linhas visíveis), validado com 10.000 entradas (`virtualized_file_tree_handles_10k_entries_fast_and_bounded`).
- [x] **Otimização de binário e memória:** perfil `[profile.release]` enxuto (`opt-level = "s"`, `lto = "thin"`, `strip = true`, `codegen-units = 1`, `panic = "abort"`) — binário final `target\release\grimr.exe` medido em **22,72 MB** (meta < 25 MB, abaixo dos 35,81 MB da Fase 2).
- [x] **Distribuição:** ícone nativo do aplicativo (`assets/grimr.ico`) embutido no `.exe` do Windows via `crates/grimr-app/build.rs`.

---

## Plano de Verificação

### Testes Automatizados (CLI & CI)

1. **Testes unitários e de integração do Core e Índice:**
   ```powershell
   cargo test --workspace
   ```
   - Cobertura obrigatória para: parser de YAML *frontmatter*, `[[wikilinks]]` (com aliases, subpaths e embeds), `#tags` dentro vs. fora de blocos de código, resolução de caminhos relativos, sincronização incremental do `notify` e queries FTS5.

2. **Testes de regressão visual e interação via Rune Headless:**
   ```powershell
   cargo run -p grimr-app -- --headless --vault tests/fixtures/sample-vault --snap target/snaps/initial.png --tree target/snaps/tree.json
   ```
   - Valida que a árvore de elementos contém a barra lateral, editor e painel de backlinks sem pânico ou overflow de layout, e gera screenshots verificáveis em cada fase.

3. **Benchmark de performance (Fase 2 e Fase 5):**
   ```powershell
   cargo test -p vault-index --release -- --ignored bench_10k_notes --nocapture
   ```
   - Verifica tempo de indexação inicial, tempo de busca FTS5 e consumo de memória em Vault sintético de 10.000 notas.

### Verificação Manual

- Abrir uma cópia de um Vault real do Obsidian no app e conferir:
  - Integridade dos arquivos `.md` após edição e salvamento (nenhuma perda de YAML ou formatação);
  - Navegação fluida entre notas via `Ctrl+O` e cliques em `[[wikilinks]]`;
  - Abertura paralela do mesmo Vault no Obsidian e no novo app testando a detecção automática de alterações externas;
  - Ativação/desativação dos plugins de referência na Fase 4 e conferência do monitor de tempo de inicialização.

---

## Sequência Otimizada de Branches (Próximas Entregas)

| Ordem | Branch sugerida | Escopo principal |
| :--- | :--- | :--- |
| 0 | `main` (merge de `feat/phase-2-constelacao-forge`) | Consolidar Fases 0–2 + Constelação Forge v1 + limpar 3 warnings |
| 1 | `feat/phase-3a-daily-driver` | Sessão persistente, CRUD/rename com link-update, Outline clicável, painéis redimensionáveis, autocomplete `[[`/`#`, Callouts, imagens `.jxl` e transclusão |
| 2 | `feat/phase-3b-gpu-advanced` | Live Preview híbrido, JSON Canvas 2D na GPU, Graph View Barnes-Hut (2k+ nós) + filtro por `#tag`/pasta |
| 3 | `feat/phase-4-plugin-system` | `plugin-api`, `plugin-host` (worker isolado + timeout 50 ms + telemetria), `plugin_renderer` (4 plugins de referência adiados) |
| 4 | `feat/phase-5-scale-packaging` | `FileTree` virtualizado (10k+ notas), perfil *release* enxuto (`22,72 MB` < 25 MB) e ícone nativo Windows (`grimr.ico`) |
