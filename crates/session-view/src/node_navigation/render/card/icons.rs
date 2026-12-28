//! 24 × 24 paths from koda-node-preview.html, including the heavier badge strokes.
use rune::Icon;

macro_rules! glyph {
    ($name:ident, $width:literal, $body:literal) => {
        pub(super) static $name: Icon = Icon {
            name: concat!("node-preview-", stringify!($name)),
            view: 24.,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width=""#,
                $width, r#"">"#, $body, "</g>"
            ),
        };
    };
}

glyph!(
    LAYERS,
    "1.7",
    r#"<path d="m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5"/>"#
);
glyph!(
    ERROR,
    "2",
    r#"<circle cx="12" cy="12" r="9"/><path d="m9 9 6 6m0-6-6 6"/>"#
);
glyph!(OK, "2", r#"<circle cx="12" cy="12" r="9"/><path d="m8 12 3 3 5-6"/>"#);
glyph!(WAIT, "2", r#"<circle cx="12" cy="12" r="9"/><path d="M12 6v6l4 2"/>"#);
glyph!(
    TOOL,
    "1.7",
    r#"<rect x="2" y="4" width="20" height="16" rx="3"/><path d="m6 9 3 3-3 3m6 0h5"/>"#
);
glyph!(
    INFO,
    "1.7",
    r#"<circle cx="12" cy="12" r="9"/><path d="M12 11v5m0-9v.5"/>"#
);
glyph!(
    FILE,
    "1.7",
    r#"<path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9zM14 3v6h6M8 13h8m-8 4h5"/>"#
);
glyph!(
    ATTACHMENT,
    "1.7",
    r#"<path d="m20 11-8 8a6 6 0 0 1-8.5-8.5l8-8a4 4 0 0 1 5.7 5.7l-8 8a2 2 0 0 1-2.8-2.8L14 6"/>"#
);
