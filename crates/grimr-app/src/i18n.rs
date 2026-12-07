//! Bilingual localization (English + Brazilian Portuguese) for Grimr.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    #[default]
    En,
    PtBr,
}

impl Locale {
    pub fn toggle(self) -> Self {
        match self {
            Locale::En => Locale::PtBr,
            Locale::PtBr => Locale::En,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Locale::En => "EN",
            Locale::PtBr => "PT-BR",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Strings {
    pub files: &'static str,
    pub open_vault: &'static str,
    pub new_note: &'static str,
    pub save_now: &'static str,
    pub mode_source: &'static str,
    pub mode_split: &'static str,
    pub mode_reading: &'static str,
    pub outline: &'static str,
    pub properties: &'static str,
    pub links: &'static str,
    pub outgoing_links: &'static str,
    pub backlinks: &'static str,
    pub no_headings: &'static str,
    pub no_properties: &'static str,
    pub no_links: &'static str,
    pub no_backlinks: &'static str,
    pub saved_atomically: &'static str,
    pub unsaved_changes: &'static str,
    pub saving: &'static str,
    pub words: &'static str,
    pub lines: &'static str,
    pub notes_count: &'static str,
    pub empty_vault_title: &'static str,
    pub empty_vault_hint: &'static str,
    pub no_open_note: &'static str,
    pub pick_note_hint: &'static str,
    pub theme_dark: &'static str,
    pub theme_light: &'static str,
    pub toggle_sidebar: &'static str,
    pub toggle_inspector: &'static str,
    pub close_tab: &'static str,
    pub canvas_preview_title: &'static str,
    pub canvas_nodes: &'static str,
    pub canvas_edges: &'static str,
    pub editor_placeholder: &'static str,
    pub tags_label: &'static str,
    pub filter_files: &'static str,
    pub external_reload: &'static str,
}

const EN: Strings = Strings {
    files: "FILES",
    open_vault: "Open Vault",
    new_note: "New Note",
    save_now: "Save",
    mode_source: "Source",
    mode_split: "Split",
    mode_reading: "Preview",
    outline: "Outline",
    properties: "Properties",
    links: "Links",
    outgoing_links: "OUTGOING LINKS",
    backlinks: "BACKLINKS",
    no_headings: "No headings in this note.",
    no_properties: "No YAML frontmatter properties.",
    no_links: "No outgoing wikilinks.",
    no_backlinks: "No backlinks found in vault.",
    saved_atomically: "Saved atomically",
    unsaved_changes: "Unsaved changes...",
    saving: "Saving...",
    words: "words",
    lines: "lines",
    notes_count: "notes",
    empty_vault_title: "No Vault Open",
    empty_vault_hint: "Open a local Markdown folder or pass --vault <path> to start writing.",
    no_open_note: "No note selected",
    pick_note_hint: "Choose a note from the file tree or create a new note (Ctrl+N).",
    theme_dark: "Dark",
    theme_light: "Light",
    toggle_sidebar: "Toggle file tree (Ctrl+B)",
    toggle_inspector: "Toggle inspector",
    close_tab: "Close tab",
    canvas_preview_title: "JSON Canvas 1.0",
    canvas_nodes: "nodes",
    canvas_edges: "edges",
    editor_placeholder: "Start writing Markdown...",
    tags_label: "TAGS",
    filter_files: "Filter files...",
    external_reload: "Synced external edit",
};

const PT_BR: Strings = Strings {
    files: "ARQUIVOS",
    open_vault: "Abrir Vault",
    new_note: "Nova Nota",
    save_now: "Salvar",
    mode_source: "Fonte",
    mode_split: "Split",
    mode_reading: "Preview",
    outline: "Sumário",
    properties: "Propriedades",
    links: "Links",
    outgoing_links: "LINKS DE SAÍDA",
    backlinks: "BACKLINKS",
    no_headings: "Nenhum cabeçalho nesta nota.",
    no_properties: "Sem propriedades YAML frontmatter.",
    no_links: "Nenhum wikilink de saída.",
    no_backlinks: "Nenhum backlink encontrado no vault.",
    saved_atomically: "Salvo atomicamente",
    unsaved_changes: "Alterações pendentes...",
    saving: "Salvando...",
    words: "palavras",
    lines: "linhas",
    notes_count: "notas",
    empty_vault_title: "Nenhum Vault Aberto",
    empty_vault_hint: "Abra uma pasta local de Markdown ou passe --vault <caminho> para começar.",
    no_open_note: "Nenhuma nota aberta",
    pick_note_hint: "Escolha uma nota na árvore de arquivos ou crie uma nova (Ctrl+N).",
    theme_dark: "Escuro",
    theme_light: "Claro",
    toggle_sidebar: "Alternar árvore de arquivos (Ctrl+B)",
    toggle_inspector: "Alternar inspetor",
    close_tab: "Fechar aba",
    canvas_preview_title: "JSON Canvas 1.0",
    canvas_nodes: "nós",
    canvas_edges: "arestas",
    editor_placeholder: "Comece a escrever em Markdown...",
    tags_label: "TAGS",
    filter_files: "Filtrar arquivos...",
    external_reload: "Alteração externa sincronizada",
};

pub fn strings(locale: Locale) -> &'static Strings {
    match locale {
        Locale::En => &EN,
        Locale::PtBr => &PT_BR,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locale_toggles_between_en_and_pt_br() {
        assert_eq!(Locale::En.toggle(), Locale::PtBr);
        assert_eq!(Locale::PtBr.toggle(), Locale::En);
        assert_eq!(strings(Locale::En).files, "FILES");
        assert_eq!(strings(Locale::PtBr).files, "ARQUIVOS");
    }
}
