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
    subpath TEXT,
    alias TEXT,
    resolved_target_id TEXT,
    is_embed INTEGER NOT NULL,
    byte_start INTEGER NOT NULL,
    snippet TEXT NOT NULL,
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
