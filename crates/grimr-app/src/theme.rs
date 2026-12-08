//! Forge Mono design system: high-density IDE precision with emerald accent.

use rune::color::hex;
use rune::{Color, Family, Icon, TextStyle};
use rune_kit::{Kit, MarkdownStyle, PaletteFocus, PaletteSeed};

fn c(code: &str) -> Color {
    hex(code).unwrap_or(Color::WHITE)
}

#[derive(Clone)]
pub struct ForgeTheme {
    pub rail_bg: Color,
    pub topbar_bg: Color,
    pub sidebar_bg: Color,
    pub editor_bg: Color,
    pub preview_bg: Color,
    pub right_bg: Color,
    pub status_bg: Color,
    pub surface: Color,
    pub surface_hover: Color,
    pub border: Color,
    pub text: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub accent: Color,
    pub accent_soft: Color,
    pub tag_bg: Color,
    pub tag_text: Color,
    pub warn: Color,
    pub kit: Kit,
}

impl ForgeTheme {
    pub fn build(dark: bool) -> Self {
        if dark {
            let editor_bg = c("#111419");
            let text = c("#E6EDF3");
            let accent = c("#34D399");
            let mut kit = Kit::from_palette_focus(
                PaletteSeed {
                    bg: editor_bg,
                    fg: text,
                    accent,
                },
                PaletteFocus::Accent,
            );
            kit.radius.xs = 2.0;
            kit.radius.sm = 3.0;
            kit.radius.md = 4.0;
            kit.radius.lg = 6.0;
            kit.c.bg_base = editor_bg;
            kit.c.page = editor_bg;
            kit.c.layer_01 = c("#0E1115");
            kit.c.layer_02 = c("#171C24");
            kit.c.layer_03 = c("#222934");
            kit.c.border_base = c("#242A35");
            kit.c.border_strong = c("#323B49");
            kit.c.text_base = text;
            kit.c.text_muted = c("#8B949E");
            kit.c.text_faint = c("#57606A");
            kit.c.text_accent = accent;

            Self {
                rail_bg: c("#090B0E"),
                topbar_bg: c("#0E1115"),
                sidebar_bg: c("#0E1115"),
                editor_bg,
                preview_bg: c("#13171D"),
                right_bg: c("#0E1115"),
                status_bg: c("#0B0E12"),
                surface: c("#191E26"),
                surface_hover: c("#222934"),
                border: c("#242A35"),
                text,
                text_muted: c("#8B949E"),
                text_faint: c("#57606A"),
                accent,
                accent_soft: accent.alpha(0.14),
                tag_bg: c("#60A5FA").alpha(0.14),
                tag_text: c("#60A5FA"),
                warn: c("#F59E0B"),
                kit,
            }
        } else {
            let editor_bg = c("#FFFFFF");
            let text = c("#161B22");
            let accent = c("#059669");
            let mut kit = Kit::from_palette_focus(
                PaletteSeed {
                    bg: editor_bg,
                    fg: text,
                    accent,
                },
                PaletteFocus::Accent,
            );
            kit.radius.xs = 2.0;
            kit.radius.sm = 3.0;
            kit.radius.md = 4.0;
            kit.radius.lg = 6.0;
            kit.c.bg_base = editor_bg;
            kit.c.page = editor_bg;
            kit.c.layer_01 = c("#F6F7F9");
            kit.c.layer_02 = c("#ECEEF2");
            kit.c.layer_03 = c("#DFE3E8");
            kit.c.border_base = c("#D5DAE1");
            kit.c.border_strong = c("#B8C0CC");
            kit.c.text_base = text;
            kit.c.text_muted = c("#57606A");
            kit.c.text_faint = c("#8C959F");
            kit.c.text_accent = accent;

            Self {
                rail_bg: c("#ECEEF2"),
                topbar_bg: c("#F4F5F7"),
                sidebar_bg: c("#F6F7F9"),
                editor_bg,
                preview_bg: c("#FAFBFD"),
                right_bg: c("#F6F7F9"),
                status_bg: c("#EFEFF2"),
                surface: c("#E9ECEF"),
                surface_hover: c("#DFE3E8"),
                border: c("#D5DAE1"),
                text,
                text_muted: c("#57606A"),
                text_faint: c("#8C959F"),
                accent,
                accent_soft: accent.alpha(0.11),
                tag_bg: c("#2563EB").alpha(0.10),
                tag_text: c("#2563EB"),
                warn: c("#D97706"),
                kit,
            }
        }
    }

    pub fn markdown_style(&self) -> MarkdownStyle {
        MarkdownStyle::from_kit(&self.kit)
    }

    pub fn ui(&self, size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size, weight)
    }

    pub fn mono(&self, size: f32, weight: f32) -> TextStyle {
        TextStyle {
            family: Family::Mono,
            ..TextStyle::new(size, weight)
        }
    }
}

// Forge Mono crisp 16x16 line icons
pub static ICON_FILES: Icon = Icon {
    name: "grimr-files",
    view: 16.0,
    body: r#"<path d="M2.5 3.5H6.5L8 5H13.5V12.5H2.5V3.5Z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/>"#,
};

pub static ICON_NOTE: Icon = Icon {
    name: "grimr-note",
    view: 16.0,
    body: r#"<path d="M4 2.5H9.5L12.5 5.5V13.5H4V2.5Z M9.5 2.5V5.5H12.5 M6 8.5H10.5 M6 10.8H9" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_CANVAS: Icon = Icon {
    name: "grimr-canvas",
    view: 16.0,
    body: r#"<rect x="2.5" y="3" width="4.5" height="4" rx="0.8" fill="none" stroke="currentColor" stroke-width="1.2"/><rect x="9" y="9" width="4.5" height="4" rx="0.8" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M7 5H11V9" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
};

pub static ICON_PLUS: Icon = Icon {
    name: "grimr-plus",
    view: 16.0,
    body: r#"<path d="M8 3.2V12.8 M3.2 8H12.8" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

pub static ICON_SPLIT: Icon = Icon {
    name: "grimr-split",
    view: 16.0,
    body: r#"<rect x="2.2" y="3" width="11.6" height="10" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M8 3V13" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
};

pub static ICON_OPEN_FOLDER: Icon = Icon {
    name: "grimr-open-folder",
    view: 16.0,
    body: r#"<path d="M2.2 4.2H6.4L7.8 5.6H13.8V7.5 M2.2 4.2V12.2H12.8L14 7.5H3.8L2.2 12.2" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};

pub static ICON_INSPECTOR: Icon = Icon {
    name: "grimr-inspector",
    view: 16.0,
    body: r#"<rect x="2.2" y="3" width="11.6" height="10" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M10.2 3V13" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
};

pub static ICON_SUN: Icon = Icon {
    name: "grimr-sun",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="2.6" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M8 2.2V3.6 M8 12.4V13.8 M2.2 8H3.6 M12.4 8H13.8 M3.9 3.9L4.9 4.9 M11.1 11.1L12.1 12.1 M12.1 3.9L11.1 4.9 M4.9 11.1L3.9 12.1" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};

pub static ICON_MOON: Icon = Icon {
    name: "grimr-moon",
    view: 16.0,
    body: r#"<path d="M12.5 9.8A4.8 4.8 0 0 1 6.2 3.5A5 5 0 1 0 12.5 9.8Z" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"/>"#,
};

pub static ICON_SAVE: Icon = Icon {
    name: "grimr-save",
    view: 16.0,
    body: r#"<path d="M3 2.5H11L13.5 5V13.5H3V2.5Z M5.5 2.5V6H10V2.5 M5.5 13.5V9.5H10.5V13.5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};

pub static ICON_CHEVRON_DOWN: Icon = Icon {
    name: "grimr-chev-down",
    view: 16.0,
    body: r#"<path d="M4.5 6.2L8 9.8L11.5 6.2" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_CHEVRON_RIGHT: Icon = Icon {
    name: "grimr-chev-right",
    view: 16.0,
    body: r#"<path d="M6.2 4.5L9.8 8L6.2 11.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_SEARCH: Icon = Icon {
    name: "grimr-search",
    view: 16.0,
    body: r#"<circle cx="7" cy="7" r="4.2" fill="none" stroke="currentColor" stroke-width="1.3"/><path d="M10.2 10.2L13.5 13.5" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/>"#,
};

pub static ICON_GRAPH: Icon = Icon {
    name: "grimr-graph",
    view: 16.0,
    body: r#"<path d="M4.2 5L11.5 3.8 M4.2 5L7.5 12 M11.5 3.8L12.5 11.2 M7.5 12L12.5 11.2" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><circle cx="4.2" cy="5" r="1.6" fill="currentColor"/><circle cx="11.5" cy="3.8" r="1.6" fill="currentColor"/><circle cx="7.5" cy="12" r="1.6" fill="currentColor"/><circle cx="12.5" cy="11.2" r="1.5" fill="currentColor"/>"#,
};

pub static ICON_RECENTER: Icon = Icon {
    name: "grimr-recenter",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="3.6" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M8 1.8V4 M8 12V14.2 M1.8 8H4 M12 8H14.2" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};

pub static ICON_FOCUS: Icon = Icon {
    name: "grimr-focus",
    view: 16.0,
    body: r#"<path d="M2.5 6V2.5H6 M10 2.5H13.5V6 M13.5 10V13.5H10 M6 13.5H2.5V10" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

pub static ICON_EXIT_FOCUS: Icon = Icon {
    name: "grimr-exit-focus",
    view: 16.0,
    body: r#"<path d="M6 2.5V6H2.5 M10 2.5V6H13.5 M13.5 10H10V13.5 M2.5 10H6V13.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
