use std::sync::Arc;
use std::sync::atomic::Ordering;

use opencode_kit::model::{Attachment, Message, Transcript};
use rune::{Image, ImageCache, Waker};

use super::cache::{
    self, MAX_META_ENTRIES, PIXEL_BUDGET, REF_BYTES_BUDGET, REST_PIXEL_BUDGET, RefSlot,
    THUMB_MAX_PT, cap_map, dimensions, display_scale, load_thumb, scaled_weight, target_px,
};
use super::{
    Fetch, Fetched, InlineEntry, LATEST, MediaStore, PreparedImage, decodable, fit, markdown,
};

impl MediaStore {
    fn next_tick(&self) -> u64 {
        let t = self.tick.get().wrapping_add(1);
        self.tick.set(t);
        t
    }

    /// Advances the render-frame epoch once per view pass so eviction never drops images touched
    /// in the current frame.
    pub fn begin_frame(&self) {
        let next = self.frame.get().wrapping_add(1).max(1);
        self.frame.set(next);
        self.markdown.begin_frame();
    }

    /// Shared `rune::ImageCache` for this store and the server's page workers so identical
    /// attachment bytes decode once across prefetch and timeline (`MdStore` keeps its own cache
    /// with a version-bumping waker for markdown rows).
    pub fn image_cache(&self) -> Arc<ImageCache> {
        let mut cache = self.cache.borrow_mut();
        cache
            .get_or_insert_with(|| {
                Arc::new(ImageCache::new(
                    self.waker.clone().unwrap_or_else(|| Arc::new(|| {})),
                ))
            })
            .clone()
    }

    pub fn set_waker(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        *self.cache.borrow_mut() = Some(Arc::new(ImageCache::new(waker.clone())));
        self.markdown.set_waker(waker);
    }

    /// Whether a ref's bytes landed since the last call. The host's `poll` returns it, so a ref
    /// still showing its loading box turns into its image without waiting for input.
    pub fn poll(&self) -> bool {
        self.media.landed.swap(false, Ordering::AcqRel) | self.markdown.poll()
    }

    /// A story controls byte arrival with the replay clock, then uses the real decoder.
    pub fn fixture_media(&self, hash: &str, bytes: Option<Vec<u8>>) {
        let ready = bytes.is_some();
        self.media
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                hash.into(),
                bytes.map_or(Fetched::Loading, |b| Fetched::Ready(b.into())),
            );
        if ready {
            let f = Attachment {
                mime: "image/png".into(),
                media: Some(hash.into()),
                ..Default::default()
            };
            if let Some(img) = self.image(&f) {
                img.wait().ok();
            }
        }
    }

    /// Start uncached/ref reads in the newest visible window, matching `prepare_images`'s
    /// newest-first cap and pixel budget so excess screenshots stay demand-loaded on mount
    /// instead of hashing on the UI thread or self-evicting `PIXEL_BUDGET` while opening.
    pub fn transcript_ready(&self, t: &Transcript) -> bool {
        use opencode_kit::model::{Part, user_files};
        let max_px = target_px(THUMB_MAX_PT, display_scale());
        let (mut ready, mut checked, mut weight) = (true, 0usize, 0usize);
        let mut check = |f: &Attachment| {
            if !decodable(&f.mime)
                || (f.media.is_none() && f.bytes.is_empty())
                || checked >= cache::PREPARE_MAX_IMAGES
            {
                return;
            }
            let w = scaled_weight(self.natural_size(f), max_px);
            if weight + w > cache::PREPARE_PIXEL_BUDGET {
                return;
            }
            checked += 1;
            weight += w;
            ready &= self.image(f).is_some_and(|i| i.is_ready())
                || matches!(self.fetched(f), Some(Fetched::Failed(_)));
        };
        for message in t.messages.iter().rev().take(LATEST) {
            match message {
                Message::User { id, .. } => user_files(id).iter().rev().for_each(&mut check),
                Message::Assistant(a) => {
                    for part in a.parts.iter().rev() {
                        if let Part::Tool { files, .. } = part {
                            files.iter().rev().for_each(&mut check);
                        }
                    }
                }
                _ => {}
            }
        }
        ready
    }

    pub fn image_handles(&self) -> Vec<Image> {
        let inline = self
            .images
            .borrow()
            .values()
            .map(|e| e.prepared.image.clone())
            .collect::<Vec<_>>();
        let refs = self
            .refs
            .borrow()
            .values()
            .filter_map(|slot| match slot {
                RefSlot::Decoded { image, .. } => Some(image.clone()),
                RefSlot::Held { .. } => None,
            })
            .collect::<Vec<_>>();
        inline.into_iter().chain(refs).collect()
    }

    /// Enforces active-session LRU budgets without shrinking below active viewport budgets
    /// (used by quiet periodic sweeps while tabs are actively viewed).
    pub fn trim_active(&self) {
        self.images
            .borrow_mut()
            .retain(|_, e| Arc::strong_count(&e.prepared.bytes) > 1);
        self.evict_pixels(PIXEL_BUDGET, cache::Pin::None);
        self.evict_ref_bytes(REF_BYTES_BUDGET, None);
        self.media.prune_orphaned_ready(&self.refs.borrow());
        self.markdown
            .trim(markdown::MD_PIXEL_BUDGET, markdown::MD_BYTES_BUDGET);
    }

    /// Drops orphaned inline entries and trims decoded pixels + encoded ref bytes down to rest
    /// budgets, regardless of how many background tabs remain open.
    pub fn rest(&self) {
        self.images
            .borrow_mut()
            .retain(|_, e| Arc::strong_count(&e.prepared.bytes) > 1);
        self.evict_pixels(REST_PIXEL_BUDGET, cache::Pin::None);
        self.evict_ref_bytes(REF_BYTES_BUDGET, None);
        self.media.prune_orphaned_ready(&self.refs.borrow());
        self.markdown
            .trim(markdown::MD_REST_PIXEL_BUDGET, markdown::MD_BYTES_BUDGET);
    }

    /// Called on tab switch or shown-tab close: closes any open lightbox (releasing its
    /// full-resolution handle) and enforces active budgets without evicting the destination tab's
    /// thumbnails before it renders.
    pub fn on_tab_switch(&mut self) {
        self.viewing = None;
        self.trim_active();
    }

    /// Drops all decoded CPU pixels across inline attachments, `media:` refs, and markdown
    /// pictures, keeping encoded bytes within budget so re-opening decodes without refetching.
    pub fn rest_pixels(&self) {
        self.images.borrow_mut().clear();
        let mut refs = self.refs.borrow_mut();
        let mut state = self.media.state.lock().unwrap_or_else(|e| e.into_inner());
        for (hash, slot) in refs.iter_mut() {
            if slot.demote() > 0 {
                state.insert(hash.clone(), Fetched::Ready(slot.bytes().clone()));
            }
        }
        drop(state);
        drop(refs);
        self.evict_ref_bytes(REF_BYTES_BUDGET, None);
        self.media.prune_orphaned_ready(&self.refs.borrow());
        self.markdown.rest();
    }

    pub fn adopt(&self, prepared: &[PreparedImage]) {
        let mut images = self.images.borrow_mut();
        images.retain(|_, e| Arc::strong_count(&e.prepared.bytes) > 1);
        let now = self.next_tick();
        for p in prepared {
            let mut p = p.clone();
            if let Some(old) = images.values().find(|old| {
                old.prepared.image.id() == p.image.id() && old.prepared.image.is_ready()
            }) {
                p.image = old.prepared.image.clone();
                p.max_px = old.prepared.max_px;
            }
            let key = (p.bytes.as_ptr() as usize, p.bytes.len());
            images.insert(
                key,
                InlineEntry {
                    prepared: p,
                    last_used: now,
                    last_frame: self.frame.get(),
                },
            );
        }
        drop(images);
        self.evict_pixels(PIXEL_BUDGET, cache::Pin::None);
    }

    /// The image's own shape at most 320×240 points (2× pixels). A ref's shape is known once its
    /// bytes land; until then it holds a 160×120 box.
    pub fn thumbnail_size(&self, f: &Attachment) -> (f32, f32) {
        let size = match &f.media {
            Some(hash) => self
                .ref_sizes
                .borrow()
                .get(hash)
                .copied()
                .or_else(|| self.refs.borrow().get(hash).and_then(|s| s.size())),
            None => {
                let key = (f.bytes.as_ptr() as usize, f.bytes.len());
                self.images
                    .borrow()
                    .get(&key)
                    .and_then(|e| e.prepared.size.or_else(|| e.prepared.image.size()))
                    .or_else(|| dimensions(&f.bytes))
            }
        };
        size.map_or((160.0, 120.0), |[w, h]| {
            fit(w as f32 / 2.0, h as f32 / 2.0, 320.0, 240.0)
        })
    }

    /// Natural pixel dimensions from the image header, if known, for the lightbox viewer.
    pub(crate) fn natural_size(&self, f: &Attachment) -> Option<[u32; 2]> {
        match &f.media {
            Some(hash) => self
                .ref_sizes
                .borrow()
                .get(hash)
                .copied()
                .or_else(|| self.refs.borrow().get(hash).and_then(|s| s.size())),
            None => {
                let key = (f.bytes.as_ptr() as usize, f.bytes.len());
                self.images
                    .borrow()
                    .get(&key)
                    .and_then(|e| e.prepared.size)
                    .or_else(|| dimensions(&f.bytes))
            }
        }
    }

    /// Where `media:` refs' bytes come from.
    pub fn set_fetch(&mut self, fetch: Fetch) {
        self.media.set_fetch(fetch);
    }

    /// Decoded thumbnail handle for `a` at default gallery scale (`THUMB_MAX_PT`).
    pub fn image(&self, a: &Attachment) -> Option<Image> {
        self.image_sized(a, THUMB_MAX_PT)
    }

    /// Decoded thumbnail handle for `a`, scaled to fit `max_pt` logical points at the current
    /// display scale so CPU RAM never holds full 4K/5K RGBA mip chains for small timeline tiles.
    pub fn image_sized(&self, a: &Attachment, max_pt: f32) -> Option<Image> {
        if !decodable(&a.mime) {
            return None;
        }
        let scale = display_scale();
        let wanted_px = target_px(max_pt, scale);
        let now = self.next_tick();
        let cur_frame = self.frame.get();

        if let Some(hash) = &a.media {
            let hit = {
                let mut refs = self.refs.borrow_mut();
                refs.get_mut(hash).map(|slot| match slot {
                    RefSlot::Decoded {
                        image,
                        max_px,
                        last_used,
                        last_frame,
                        ..
                    } if *max_px >= wanted_px => {
                        *last_used = now;
                        *last_frame = cur_frame;
                        (image.clone(), false)
                    }
                    RefSlot::Decoded { bytes, size, .. } | RefSlot::Held { bytes, size, .. } => {
                        let bytes = bytes.clone();
                        let size = *size;
                        let cache = self.image_cache();
                        let (img, max_px) =
                            load_thumb(&cache, bytes.clone(), &a.mime, size, max_pt, scale);
                        let weight = scaled_weight(size, max_px);
                        *slot = RefSlot::Decoded {
                            image: img.clone(),
                            bytes,
                            size,
                            max_px,
                            weight,
                            last_used: now,
                            last_frame: cur_frame,
                        };
                        self.media
                            .state
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .insert(hash.clone(), Fetched::Decoded);
                        (img, true)
                    }
                })
            };
            if let Some((img, decoded)) = hit {
                if decoded {
                    self.evict_pixels(PIXEL_BUDGET, cache::Pin::Ref(hash));
                }
                return Some(img);
            }
            if let Some(p) = self.inline_copy(hash) {
                // Upgrade composer-sized thumbnails (160 pt) to timeline resolution when adopted.
                let (img, max_px, weight) = if p.max_px >= wanted_px {
                    (p.image.clone(), p.max_px, p.weight())
                } else {
                    let cache = self.image_cache();
                    let (img, max_px) =
                        load_thumb(&cache, p.bytes.clone(), &a.mime, p.size, max_pt, scale);
                    (img, max_px, scaled_weight(p.size, max_px))
                };
                self.adopt_ref(
                    hash,
                    img.clone(),
                    p.size,
                    p.bytes.clone(),
                    max_px,
                    weight,
                    now,
                );
                self.evict_pixels(PIXEL_BUDGET, cache::Pin::Ref(hash));
                self.evict_ref_bytes(REF_BYTES_BUDGET, Some(hash));
                return Some(img);
            }
            let Fetched::Ready(bytes) = self.media.get(hash, self.waker.as_ref()) else {
                return None;
            };
            let size = dimensions(&bytes);
            let cache = self.image_cache();
            let (img, max_px) = load_thumb(&cache, bytes.clone(), &a.mime, size, max_pt, scale);
            self.adopt_ref(
                hash,
                img.clone(),
                size,
                bytes,
                max_px,
                scaled_weight(size, max_px),
                now,
            );
            self.evict_pixels(PIXEL_BUDGET, cache::Pin::Ref(hash));
            self.evict_ref_bytes(REF_BYTES_BUDGET, Some(hash));
            return Some(img);
        }

        if a.bytes.is_empty() {
            return None;
        }
        let key = (a.bytes.as_ptr() as usize, a.bytes.len());
        if let Some(entry) = self.images.borrow_mut().get_mut(&key)
            && entry.prepared.max_px >= wanted_px
        {
            entry.last_used = now;
            entry.last_frame = cur_frame;
            return Some(entry.prepared.image.clone());
        }
        let cache = self.image_cache();
        let prepared = PreparedImage::new(&cache, a.bytes.clone(), &a.mime, max_pt, scale);
        let img = prepared.image.clone();
        self.images.borrow_mut().insert(
            key,
            InlineEntry {
                prepared,
                last_used: now,
                last_frame: cur_frame,
            },
        );
        self.evict_pixels(PIXEL_BUDGET, cache::Pin::Inline(key));
        Some(img)
    }

    /// Decodes `a` at full native resolution on demand for the lightbox viewer without inserting it
    /// into the thumbnail LRU cache, so closing the viewer releases full-res CPU pixels immediately.
    pub(crate) fn image_full(&self, a: &Attachment) -> Option<Image> {
        if !decodable(&a.mime) {
            return None;
        }
        let bytes = self.bytes(a)?;
        Some(self.image_cache().load(bytes))
    }

    #[allow(clippy::too_many_arguments)]
    fn adopt_ref(
        &self,
        hash: &str,
        img: Image,
        size: Option<[u32; 2]>,
        bytes: Arc<[u8]>,
        max_px: u32,
        weight: usize,
        now: u64,
    ) {
        self.refs.borrow_mut().insert(
            hash.to_owned(),
            RefSlot::Decoded {
                image: img,
                bytes,
                size,
                max_px,
                weight,
                last_used: now,
                last_frame: self.frame.get(),
            },
        );
        if let Some(size) = size {
            let mut sizes = self.ref_sizes.borrow_mut();
            cap_map(&mut sizes);
            sizes.insert(hash.to_owned(), size);
        }
        self.media
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(hash.to_owned(), Fetched::Decoded);
    }

    /// Evicts least-recently-used decoded thumbnail handles until total pixel weight fits `budget`.
    fn evict_pixels(&self, budget: usize, pin: cache::Pin<'_>) {
        let cur_frame = (self.frame.get() > 0).then(|| self.frame.get());
        let demoted = cache::evict_pixels(
            &mut self.images.borrow_mut(),
            &mut self.refs.borrow_mut(),
            budget,
            pin,
            cur_frame,
        );
        if !demoted.is_empty() {
            let mut state = self.media.state.lock().unwrap_or_else(|e| e.into_inner());
            for (hash, bytes) in demoted {
                state.insert(hash, Fetched::Ready(bytes));
            }
        }
    }

    /// Evicts oldest encoded `media:` ref bytes once total cached ref bytes exceed `budget`.
    fn evict_ref_bytes(&self, budget: usize, pin: Option<&str>) {
        let cur_frame = (self.frame.get() > 0).then(|| self.frame.get());
        for hash in cache::evict_ref_bytes(&mut self.refs.borrow_mut(), budget, pin, cur_frame) {
            self.media.forget(&hash);
        }
    }

    /// An inline image already held whose bytes are the ref's (the server's hash is SHA-256).
    /// Each image is hashed once, and only when a ref misses.
    fn inline_copy(&self, hash: &str) -> Option<PreparedImage> {
        use sha2::{Digest, Sha256};
        let images = self.images.borrow();
        let mut shas = self.shas.borrow_mut();
        if shas.len() > MAX_META_ENTRIES {
            shas.clear();
        }
        images
            .values()
            .find(|e| {
                shas.entry(e.prepared.image.id())
                    .or_insert_with(|| format!("{:x}", Sha256::digest(&e.prepared.bytes)))
                    == hash
            })
            .map(|e| e.prepared.clone())
    }

    /// An attachment's encoded bytes: inline ones as they are, a ref's once they've landed.
    pub fn bytes(&self, a: &Attachment) -> Option<Arc<[u8]>> {
        match &a.media {
            Some(hash) => self.refs.borrow().get(hash).map(|s| s.bytes().clone()),
            None => (!a.bytes.is_empty()).then(|| a.bytes.clone()),
        }
    }

    /// Forgets a ref's failed fetch, so the next `image` asks for its bytes again (Desktop's
    /// `retry.requested`).
    pub fn retry(&self, a: &Attachment) {
        let Some(hash) = &a.media else { return };
        let mut state = self.media.state.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(state.get(hash), Some(Fetched::Failed(_))) {
            state.remove(hash);
        }
    }

    /// A ref's fetch, once `image` has asked for it (None for inline files).
    pub fn fetched(&self, a: &Attachment) -> Option<Fetched> {
        let hash = a.media.as_ref()?;
        self.media
            .state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(hash)
            .cloned()
    }
}
