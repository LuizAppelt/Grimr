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
- **Separação Core vs. Plugins:**
  - **Core nativo em Rust (`vault-core`, `vault-index`):** parser Markdown/YAML, *file watcher*, cache/índice SQLite FTS5, busca, grafo de links e persistência atômica.
  - **Plugins em `rune-psychoscript` (`plugin-api`, `plugin-host`):** UI customizada declarativa, comandos, eventos de nota, automações e integrações consumindo exclusivamente as APIs expostas pelo core (com a *trait* `PluginRuntime` desacoplada caso se deseje adicionar WASM no futuro).
- **Estratégia do Editor:** iniciar na **Fase 1** com **Modo Fonte + Preview / Split View** (aproveitando `rune-edit` + `rune-kit::Markdown` + `mermaid` para entregar o MVP rapidamente) e evoluir para **Live Preview híbrido** na **Fase 3**.
- **Alvo inicial de plataforma:** Windows Desktop primeiro (DX12/Vulkan via `wgpu`), mantendo o código 100% portátil para macOS e Linux.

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

## Roadmap Faseado de Implementação

Cada fase termina com um software compilando, testável e utilizável.

### Fase 0 — Bootstrap do Ambiente e Prova de Compilação do Rune
- Verificar toolchain Rust (`rustc`, `cargo`) e MSVC no Windows.
- Inspecionar o repositório `anomalyco/rune` mais recente (ou instalar `rune-cli` e rodar `rune new`) para obter o `rev` atual e o bloco `[patch.crates-io]`.
- Criar o Cargo Workspace do **Grimr** com as 5 crates vazias e uma janela "Hello Grimr" no `grimr-app`.
- **Critério de pronto:** `cargo build` passa, janela abre renderizando na GPU e `--snap` / `--tree` em modo *headless* gera PNG válido.

### Fase 1 — MVP Editor de Vault (Uso Diário Básico)
- Implementar leitura de pasta local e árvore de arquivos em `vault-core` + `views/file_tree.rs`.
- Abrir, editar e salvar arquivos `.md` usando `rune-edit::TextEdit` com *debounce* e salvamento atômico (escrever em arquivo temporário + rename para nunca corromper notas).
- Alternar entre modos **Fonte**, **Preview** (via `rune-kit::Markdown` + `mermaid`) e **Split View**.
- Suporte a múltiplas abas e temas claro/escuro usando os tokens de design do `rune-kit`.
- **Critério de pronto:** você consegue abrir um Vault real do Obsidian, navegar nas pastas, editar notas, visualizar tabelas/blocos de código/Mermaid e salvar sem alterar nada indevido nos arquivos.

### Fase 2 — O "Coração" do Obsidian (Índice, Links, Busca e Backlinks)
- Implementar o parser completo de YAML *frontmatter*, `[[wikilinks]]`, `![[embeds]]`, `#tags`, *headings* e *tasks* em `vault-core`.
- Implementar `vault-index` (SQLite + FTS5 + indexação paralela com `rayon` + *watcher* incremental via `notify`).
- Adicionar na UI:
  - **Quick Switcher (`Ctrl+O`)** com busca *fuzzy* instantânea;
  - **Command Palette (`Ctrl+P`)**;
  - **Busca Global (`Ctrl+Shift+F`)** com *snippets*;
  - **Painel direito** com *Backlinks*, *Links de saída* e *Outline* (sumário da nota);
  - Clique em `[[wikilink]]` para navegar (ou criar nota se ainda não existir).
- **Critério de pronto:** abrir um Vault de 5.000+ notas com indexação em menos de 1 segundo e busca instantânea enquanto digita.

### Fase 3 — Recursos Avançados na GPU (Live Preview, Callouts, Graph View e Canvas)
- **Graph View nativo na GPU:** algoritmo *force-directed* (Barnes-Hut ou Verlet simplificado), *pan/zoom* suave a 60–120 fps, filtro por tag/pasta e destaque de vizinhos ao passar o mouse.
- **Callouts (`> [!note]`, `> [!warning]`, etc.):** componente estilizado no renderizador Markdown.
- **Live Preview híbrido:** esconder sintaxe Markdown fora da linha ativa do cursor e revelar ao posicionar o cursor na linha (usando spans/atributos do `rune-edit`).
- **JSON Canvas (`.canvas`):** visualizador e editor básico compatível com arquivos `.canvas` do Obsidian.
- **Critério de pronto:** Graph View fluido com 2.000+ nós e leitura/escrita fiel de arquivos `.canvas`.

### Fase 4 — Sistema de Plugins e Recriação dos Essenciais
- Finalizar `plugin-api` e `plugin-host` com isolamento em *thread* separada, sistema de permissões e telemetria de tempo de execução.
- Conectar `views/plugin_renderer.rs` para renderizar `PluginUiNode` em *Sidebar*, *StatusBar*, *Modal* e *CodeBlock*.
- Integrar runtime *sandboxed* (`rune-psychoscript` JS com `--plugin-hot`, preparando interface para WASM).
- Recriar **4 plugins de referência** para validar toda a API na prática:
  1. **Daily Notes** (comandos + criação por template de data);
  2. **Templates** (inserção de variáveis dinâmicas no editor);
  3. **Query / Mini-Dataview** (bloco ```` ```query ```` consultando o SQLite de *frontmatter* e renderizando `PluginUiNode::Table`);
  4. **Tasks** (painel lateral + bloco agregando checkboxes `- [ ]` de todo o Vault com clique para marcar concluído).
- **Critério de pronto:** instalar/desabilitar/recarregar um plugin sem reiniciar o app, sem travar a UI e sem alterar o código do `grimr-app`.

### Fase 5 — Benchmarks, Estabilidade e Empacotamento
- Gerador de Vault sintético (10.000 notas, 50.000 links) para testes de carga automatizados.
- Otimização de memória, virtualização de listas longas e tratamento de anexos/imagens grandes.
- Empacotamento de binário *release* (`.exe` / instalador no Windows, `.app` no macOS, AppImage no Linux).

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

## Como Usar Este Plano na Nova Conversa

Quando você abrir o novo projeto e iniciar uma nova conversa, basta:
1. Copiar este arquivo para a raiz do novo repositório como `ARCHITECTURE_PLAN.md` (ou referenciar diretamente o caminho dele).
2. Começar a nova conversa com algo como:
   > *"Leia o `ARCHITECTURE_PLAN.md` do projeto **Grimr** e vamos iniciar a **Fase 0** (verificar o ambiente Rust/MSVC, puxar o `rev` e os patches atuais do `anomalyco/rune` e subir o workspace compilando com o primeiro teste headless)."*
