//! Media on attachments: `media:` ref fetches on a worker thread, scaled thumbnail handles, and
//! a byte-budgeted LRU cache behind a transcript's thumbnails.

mod store;

pub mod bento;
mod cache;
pub mod drag;
pub mod markdown;
pub mod menu;
pub mod viewer;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;

use rune::{Color, El, Image, ImageCache, SurfaceFit, TextStyle, Waker, col, el, row, text};

use opencode_kit::model::{Attachment, Message};

use crate::TimelineHost;
use crate::focus::FocusExt;
use crate::palette::Pal;

pub use cache::Media;
use cache::{
    RefSlot, THUMB_MAX_PT, dimensions, display_scale, load_thumb, scaled_weight, target_px,
};
pub use drag::{Dragged, draggable};
pub use viewer::{Strip, Viewing, opens, poll, shown, view_image, viewer};

/// Newest message window checked by `transcript_ready` (matches `session_pages::LATEST`).
pub const LATEST: usize = 12;

const SMALL: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);

/// `outline-photo` (`icons/catalog.ts`), shown inside a failed image tile
/// (`packages/session-ui/src/tools/tool-result-images.tsx:86-93`, `message-content.tsx`).
pub(crate) static OUTLINE_PHOTO: rune::Icon = rune::Icon {
    name: "outline-photo",
    view: 14.0,
    body: r#"<path d="M11.6666 11.6666L8.16663 8.16663L6.99997 9.33332L4.66663 6.99998L2.1583 9.50832M2.04163 2.04165H11.9583V11.9583H2.04163V2.04165ZM9.33332 5.24998C9.33332 5.81377 8.87629 6.27081 8.31244 6.27081C7.74866 6.27081 7.29163 5.81377 7.29163 5.24998C7.29163 4.68619 7.74866 4.22915 8.31244 4.22915C8.87629 4.22915 9.33332 4.68619 9.33332 5.24998Z" stroke="currentColor" stroke-linecap="square"/>"#,
};

/// Decoded image cache, `media:` ref fetcher, and active image lightbox state.
#[derive(Default)]
pub struct MediaStore {
    pub(crate) videos: crate::video::Clips,
    /// The image open in the viewer (decoded at full resolution on demand).
    pub viewing: Option<Viewing>,
    /// The open image's zoom and pan.
    pub zoom: rune_kit::ImageZoom,
    pub waker: Option<Waker>,
    cache: RefCell<Option<Arc<ImageCache>>>,
    tick: Cell<u64>,
    frame: Cell<u64>,
    /// Decoded thumbnail handles by the bytes' address, bounded by `PIXEL_BUDGET` LRU.
    images: RefCell<HashMap<(usize, usize), InlineEntry>>,
    /// `media:<hash>` refs: fetched once, decoded to thumbnail size, bounded by LRU budgets.
    pub media: Media,
    refs: RefCell<HashMap<String, RefSlot>>,
    /// A ref's header dimensions, so its box keeps its shape even after byte eviction.
    ref_sizes: RefCell<HashMap<String, [u32; 2]>>,
    /// SHA-256 (a ref's hash) of inline images, by image id, computed only when a ref misses.
    shas: RefCell<HashMap<rune::ImageId, String>>,
    /// Pictures for markdown in replies: images and link favicons.
    pub markdown: std::rc::Rc<markdown::MdStore>,
}

pub(super) struct InlineEntry {
    pub(super) prepared: PreparedImage,
    pub(super) last_used: u64,
    pub(super) last_frame: u64,
}

impl InlineEntry {
    pub(super) fn weight(&self) -> usize {
        cache::live_weight(&self.prepared.image, self.prepared.weight())
    }
}

/// Header dimensions are available before decode; the same handle crosses from prefetch to view.
#[derive(Clone)]
pub struct PreparedImage {
    bytes: Arc<[u8]>,
    pub image: Image,
    size: Option<[u32; 2]>,
    max_px: u32,
}

impl PreparedImage {
    fn new(cache: &ImageCache, bytes: Arc<[u8]>, mime: &str, max_pt: f32, scale: f32) -> Self {
        let size = dimensions(&bytes);
        let (image, max_px) = load_thumb(cache, bytes.clone(), mime, size, max_pt, scale);
        Self {
            bytes,
            image,
            size,
            max_px,
        }
    }

    pub fn handle(&self) -> Image {
        self.image.clone()
    }

    pub fn weight(&self) -> usize {
        // Scaled RGBA plus its mip chain; encoded bytes are counted separately.
        scaled_weight(self.size, self.max_px)
    }

    pub fn wait(&self) {
        self.image.wait().ok();
    }
}

/// Called only on the page worker. Newest attachments first, decoded at thumbnail scale and
/// bounded so page prefetch never spikes CPU RAM; older history stays demand-loaded.
pub fn prepare_images(messages: &[Message], cache: &ImageCache) -> Vec<PreparedImage> {
    use opencode_kit::model::{Part, user_files};
    let scale = display_scale();
    let max_px = target_px(THUMB_MAX_PT, scale);
    let mut prepared = Vec::new();
    let mut weight = 0usize;
    let mut add = |f: &Attachment| {
        if !decodable(&f.mime)
            || f.media.is_some()
            || f.bytes.is_empty()
            || prepared.len() >= cache::PREPARE_MAX_IMAGES
        {
            return;
        }
        let size = dimensions(&f.bytes);
        let w = scaled_weight(size, max_px);
        if weight + w > cache::PREPARE_PIXEL_BUDGET {
            return;
        }
        weight += w;
        prepared.push(PreparedImage::new(
            cache,
            f.bytes.clone(),
            &f.mime,
            THUMB_MAX_PT,
            scale,
        ));
    };
    for m in messages.iter().rev() {
        match m {
            Message::User { id, .. } => {
                for f in user_files(id).iter().rev() {
                    add(f);
                }
            }
            Message::Assistant(a) => {
                for p in a.parts.iter().rev() {
                    if let Part::Tool { files, .. } = p {
                        for f in files.iter().rev() {
                            add(f);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    prepared
}

/// How many decodable images a page carries inline, and their encoded bytes.
pub fn inline_images(messages: &[Message]) -> (usize, usize) {
    use opencode_kit::model::{Part, user_files};
    let (mut count, mut bytes) = (0, 0);
    let mut add = |f: &Attachment| {
        if decodable(&f.mime) && f.media.is_none() {
            count += 1;
            bytes += f.bytes.len();
        }
    };
    for m in messages {
        match m {
            Message::User { id, .. } => user_files(id).iter().for_each(&mut add),
            Message::Assistant(a) => {
                for p in &a.parts {
                    if let Part::Tool { files, .. } = p {
                        files.iter().for_each(&mut add);
                    }
                }
            }
            _ => {}
        }
    }
    (count, bytes)
}

/// Reads a `media:` ref's bytes (`Server::media` live; a stub in tests).
pub type Fetch = Arc<dyn Fn(&str) -> Result<Vec<u8>, String> + Send + Sync>;

/// Where a ref's bytes are.
#[derive(Clone, Debug, PartialEq)]
pub enum Fetched {
    Loading,
    Ready(Arc<[u8]>),
    Failed(String),
    /// Handed to the image cache, which holds the pixels now.
    Decoded,
}

/// What the cache decodes (the image types Desktop's `<img>` shows, `util/src/artifact.ts`);
/// other types show as a named chip. GIF, WebP and APNG animate.
pub fn decodable(mime: &str) -> bool {
    matches!(
        mime,
        "image/png"
            | "image/apng"
            | "image/jpeg"
            | "image/jpg"
            | "image/gif"
            | "image/webp"
            | "image/avif"
            | "image/bmp"
            | "image/x-icon"
            | "image/vnd.microsoft.icon"
            | "image/svg+xml"
    )
}

pub fn fit(w: f32, h: f32, max_w: f32, max_h: f32) -> (f32, f32) {
    let k = (max_w / w.max(1.0)).min(max_h / h.max(1.0)).min(1.0);
    ((w * k).max(24.0), (h * k).max(24.0))
}

/// What a reply's markdown in `s`'s open session needs to show its pictures.
pub fn md_media<S: TimelineHost>(s: &S) -> markdown::MdMedia {
    let store = s.media_store();
    markdown::MdMedia {
        store: store.markdown.clone(),
        directory: s
            .active_session_id()
            .and_then(|id| s.session_directory(id))
            .map(std::rc::Rc::from),
        viewing: store.viewing.as_ref().map(|v| v.id.clone()),
        flight: viewer::flight(s),
        message: None,
        scope: None,
    }
}

/// `md` showing its images and link favicons from `m`, an image opening the viewer on a press
/// as Desktop's markdown images do (`image-preview.tsx`): a button named by its alt text that
/// flies into the viewer and back. Unreadable local images keep their inline alt text without
/// appending an error line below the reply (`markdown-image.ts:81-86`).
pub fn markdown_pictures<S: TimelineHost>(
    p: &Pal,
    md: rune_kit::Markdown,
    m: markdown::MdMedia,
) -> rune_kit::Markdown {
    let pal = *p;
    let (images, favicons) = (m.clone(), m.store.clone());
    let seen = RefCell::new(HashMap::<String, usize>::new());
    md.images(move |src| {
        images
            .store
            .read_image(images.directory.as_deref(), src)
            .ok()
            .flatten()
    })
    .link_favicon(move |url| favicons.favicon(url))
    .image_frame(move |img, f| {
        let place = format!(
            "{}:{}:{}",
            m.scope.as_deref().or(m.message.as_deref()).unwrap_or(""),
            f.src,
            f.alt
        );
        let nth = {
            let mut seen = seen.borrow_mut();
            let n = seen.entry(place.clone()).or_insert(0);
            *n += 1;
            *n - 1
        };
        let id = format!("md-image:{place}:{nth}");
        if m.viewing.as_deref() == Some(id.as_str()) {
            return el().w_full().child(img.key(viewer::HELD).opacity(0.0));
        }
        let name = if f.alt.is_empty() {
            opencode_i18n::t!("ui.imagePreview.alt").to_owned()
        } else {
            f.alt.to_owned()
        };
        let fallback = f.image.clone();
        let dir = m.directory.as_deref().map(str::to_owned);
        let src = f.src.to_owned();
        let img = match m.store.natural_size(dir.as_deref(), &src) {
            Some([natural_w, _]) if natural_w > 0 => img.max_w(natural_w as f32),
            _ => img,
        };
        let dragged = Dragged::Markdown {
            directory: dir.clone(),
            src: src.clone(),
        };
        let img = menu::on_image::<S>(
            draggable::<S>(img, dragged.clone()),
            dragged.clone(),
            m.message.as_deref(),
        );
        el().w_full().child(
            img.key("img")
                .matched(id.clone())
                .token_motion(m.flight)
                .role("button")
                .label(name.clone())
                .focusable(true)
                .focus_default(&pal)
                .cursor(rune::Cursor::ZoomIn)
                .on_press_tx(move |s: &mut S, tx: &mut rune::Tx| {
                    let md = &s.media_store().markdown;
                    let full = md
                        .image_full(dir.as_deref(), &src)
                        .unwrap_or_else(|| fallback.clone());
                    let natural = md.natural_size(dir.as_deref(), &src);
                    viewer::open(
                        s,
                        Viewing {
                            id: id.clone(),
                            name: name.clone(),
                            resolution: viewer::Resolution::new(full, fallback.clone()),
                            natural,
                            dragged: dragged.clone(),
                            strip: None,
                        },
                        tx,
                    );
                }),
        )
    })
}

/// Whether `gallery` shows anything for `files`, without loading them.
pub fn shows(files: &[Attachment]) -> bool {
    files
        .iter()
        .any(|f| f.is_image() || f.unavailable().is_some())
}

/// Images in the transcript, right-aligned for a user: one at its own shape (at most 320×240
/// points, 2× pixels), several in a bento block (`bento`) as wide as the timeline's column less
/// `inset`, the room the caller indents it by. A ref still on its way holds a tile;
/// one whose bytes are gone shows the server's placeholder as a chip.
///
/// `key` names the gallery, and must be unique in the window: each image's shared-element id
/// is its place in it ([`gallery_id`]), which a refreshed page keeps.
///
/// `message`: the message the images belong to, whose items follow theirs in a right-click menu.
pub fn gallery<S: TimelineHost>(
    s: &S,
    p: &Pal,
    key: &str,
    files: &[Attachment],
    end: bool,
    inset: f32,
    message: Option<&str>,
) -> Option<El> {
    let images: Vec<&Attachment> = files
        .iter()
        .filter(|f| shows(std::slice::from_ref(f)))
        .collect();
    if images.is_empty() {
        return None;
    }
    let strip: Arc<[Attachment]> = images.iter().map(|&f| f.clone()).collect();
    let store = s.media_store();
    enum TileState {
        Ready(Image),
        Loading,
        Failed,
    }
    // Pictures (ready, loading, or failed) intentionally render in the bento block (differs on
    // purpose from official's 88 px strip); server-unavailable placeholders show as named chips
    // (`tool-result-images.tsx:78-94`, `message-part.css:821`).
    let mut shown = Vec::new();
    let mut chips = Vec::new();
    for (i, f) in images.into_iter().enumerate() {
        let k = format!("img-{i}");
        match store.image(f) {
            Some(img) if img.error().is_none() => shown.push((i, k, f, TileState::Ready(img))),
            None if store.fetched(f) == Some(Fetched::Loading) => {
                shown.push((i, format!("{k}-loading"), f, TileState::Loading))
            }
            _ if f.is_image() && f.unavailable().is_none() => {
                shown.push((i, format!("{k}-failed"), f, TileState::Failed))
            }
            _ => {
                let label = f
                    .unavailable()
                    .map_or_else(|| f.name.clone(), str::to_owned);
                chips.push(
                    row()
                        .key(k)
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .radius(8.0)
                        .fill(p.layer2)
                        .child(text(label).font(SMALL).color(p.muted)),
                );
            }
        }
    }
    let sizes: Vec<_> = shown
        .iter()
        .map(|(_, _, f, st)| {
            if matches!(st, TileState::Ready(_)) {
                store.thumbnail_size(f)
            } else {
                (160.0, 120.0)
            }
        })
        .collect();
    let ((bw, bh), tiles) = bento::tiles(&sizes, crate::genui::width(s) - inset);
    let mut block = el().key(key).size(bw, bh);
    // Inset shadows paint beneath `pixels_fit`, so mirror official's `&::after` hairline overlay
    // (`packages/session-ui/src/components/message-part.css:801-815`): 0.5 pt `border-base` at rest,
    // fading to `border-strong` on hover (`transition: box-shadow 0.15s ease`).
    let ring = |name: &'static str, color: Color| {
        el().key(name)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(bento::RADIUS)
            .box_shadow(Pal::ring_in(color))
            .inert()
            .a11y_hidden()
    };
    let bordered = |e: El, interactive: bool| {
        if interactive {
            e.hover_group()
                .hover_motion(crate::style::HOVER_FADE, crate::style::HOVER_FADE)
                .child(ring("border", p.border).group_opacity(1.0, 0.0))
                .child(ring("hover-border", p.q.border_strong).group_opacity(0.0, 1.0))
        } else {
            e.child(ring("border", p.border))
        }
    };
    for ((i, k, f, st), [x, y, w, h]) in shown.into_iter().zip(tiles) {
        let tile = el()
            .key(k.clone())
            .label(f.name.clone())
            .size(w, h)
            .radius(bento::RADIUS)
            .fill(p.layer2);
        block = block.child(match st {
            TileState::Ready(img) => {
                let held = el().key(format!("{k}-held")).size(w, h).absolute(x, y);
                // The tile crops to its slot rather than letterboxing inside it.
                let thumb = bordered(
                    tile.pixels_fit(img.pixels(), SurfaceFit::Fill)
                        .absolute(x, y),
                    true,
                );
                // `[data-slot="tool-result-image"] { cursor: zoom-in }` (`message-part.css:772,799`).
                opens(
                    s,
                    thumb,
                    held,
                    Strip::new(key, strip.clone(), i),
                    img,
                    message,
                )
                .cursor(rune::Cursor::ZoomIn)
            }
            TileState::Loading => bordered(tile.absolute(x, y), false),
            TileState::Failed => {
                let err_label = opencode_i18n::t!(
                    "ui.fileMedia.state.error",
                    kind = opencode_i18n::t!("ui.fileMedia.kind.image")
                );
                let failed = tile
                    .center()
                    .absolute(x, y)
                    .child(rune::icon(&OUTLINE_PHOTO, 20.0).color(p.icon_faint));
                if f.media.is_some() {
                    let retry = f.clone();
                    // `[data-slot="tool-result-image"][data-retry] { cursor: pointer }` (`message-part.css:821`).
                    bordered(failed, true)
                        .role("button")
                        .label(err_label)
                        .cursor(rune::Cursor::Pointer)
                        .on_press_tx(move |s: &mut S, tx: &mut rune::Tx| {
                            tx.instant();
                            s.media_store().retry(&retry);
                        })
                } else {
                    bordered(failed, false).role("img").label(err_label)
                }
            }
        });
    }
    let mut out = col().w_full().pb(8.0).gap(8.0);
    if bh > 0.0 {
        out = out.child(if end {
            row().w_full().justify_end().child(block)
        } else {
            block
        });
    }
    if !chips.is_empty() {
        let mut r = row()
            .key(format!("{key}-chips"))
            .w_full()
            .gap(8.0)
            .flex_wrap()
            .children(chips);
        if end {
            r = r.justify_end();
        }
        out = out.child(r);
    }
    Some(out)
}

/// The shared-element id of the `index`th image in the gallery keyed `key`: its place, not its
/// bytes' address, which changes when a page is read again while the viewer shows it.
pub fn gallery_id(key: &str, index: usize) -> String {
    format!("{key}:{index}")
}

/// One attachment's bytes (or, for a ref, the attachment itself): a composer chip's id.
pub fn identity(f: &Attachment) -> String {
    match &f.media {
        Some(hash) => format!("{:x}:{hash}", std::ptr::from_ref(f) as usize),
        None => format!("{:x}:{}", f.bytes.as_ptr() as usize, f.bytes.len()),
    }
}
