//! The frames already drawn, kept so they need not be drawn again.
//!
//! Owned by the render worker rather than reachable from anywhere: it is the only
//! thing that draws, so a cache it owns needs no lock, and the entries cannot be
//! evicted by a caller that has nothing to do with drawing.
//!
//! Keyed by what the pixels are, never by which surface asked for them (ADR
//! 0011). Two structurally identical trees at the same size are the same picture,
//! whoever wanted it — which is what lets every tick re-render everything (ADR
//! 0007) at no cost when nothing changed.
//!
//! Handlers (`on_*`) are left out of the key. They never change a pixel, but
//! their numbers can change on any tick, which would miss for no reason.
//!
//! The backdrop widens the key to `(generation, rect)`. The generation stops a
//! stale hit once the wallpaper moves underneath, and the rect keeps two
//! same-size, same-content panels from colliding on one entry and being served
//! each other's slice of wallpaper — see [`crate::backdrop`].
//!
//! Images widen it by a stamp of the Pictures and image files the content names:
//! the tree is the same before and after a Picture arrives or a file loads, the
//! pixels are not. The stamp covers only what the content itself names, so a frame
//! never misses because of some other image — see [`super::ImageStamp`].
//!
//! The limit is on bytes, not on the number of frames: one full-height sidebar
//! takes as much memory as many small panels. The least recently used frames go
//! first.

use std::collections::VecDeque;
use std::sync::Arc;

use super::worker::RenderRequest;
use super::ImageStamp;
use crate::config::MemoryConfig;
use crate::layout::html::without_handlers;
use crate::layout::Rect;

/// What makes two renders the same render.
#[derive(PartialEq)]
struct FrameKey {
    content: String,
    width: u32,
    height: u32,
    dpr: f32,
    backdrop: Option<(u64, Rect)>,
    /// Read before the frame is drawn.
    images: ImageStamp,
}

impl FrameKey {
    fn of(request: &RenderRequest) -> Self {
        FrameKey {
            content: json_canon::to_string(&without_handlers(&request.content)).unwrap_or_default(),
            width: request.width,
            height: request.height,
            dpr: request.dpr,
            backdrop: request.backdrop.as_ref().map(|b| (b.generation, b.rect)),
            images: super::image_stamp(&request.content),
        }
    }
}

struct Entry {
    key: FrameKey,
    pixels: Arc<Vec<u8>>,
}

impl Entry {
    /// What this entry counts for against the limit: the pixels, and the tree
    /// the key holds as a string.
    fn bytes(&self) -> usize {
        self.pixels.len() + self.key.content.len()
    }
}

pub struct FrameCache {
    /// Least recently used first. Searched from the back; there are few enough
    /// frames that a map would gain nothing.
    entries: VecDeque<Entry>,
    /// The sum of [`Entry::bytes`] over `entries`, never more than `max_bytes`.
    total_bytes: usize,
    max_bytes: usize,
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameCache {
    /// A cache with the limit a layout file gets when it sets none.
    pub fn new() -> Self {
        Self::with_max_bytes(MemoryConfig::default().frame_cache_bytes())
    }

    /// A cache holding at most `max_bytes` of frames.
    pub fn with_max_bytes(max_bytes: usize) -> Self {
        FrameCache {
            entries: VecDeque::new(),
            total_bytes: 0,
            max_bytes,
        }
    }

    /// Change the limit, evicting at once whatever no longer fits.
    pub fn set_max_bytes(&mut self, max_bytes: usize) {
        self.max_bytes = max_bytes;
        self.evict_to(max_bytes);
    }

    /// Drop the least recently used frames until at most `bytes` are held.
    fn evict_to(&mut self, bytes: usize) {
        while self.total_bytes > bytes {
            let Some(evicted) = self.entries.pop_front() else {
                break;
            };
            self.total_bytes -= evicted.bytes();
        }
    }

    /// Keep `entry` as the most recently used. One larger than the whole limit
    /// is not kept, and evicts nothing.
    fn keep(&mut self, entry: Entry) {
        let bytes = entry.bytes();
        let Some(room) = self.max_bytes.checked_sub(bytes) else {
            return;
        };
        self.evict_to(room);
        self.total_bytes += bytes;
        self.entries.push_back(entry);
    }

    /// The frame for `request`, drawing it only if it is not already here.
    pub fn frame(&mut self, request: &RenderRequest) -> Arc<Vec<u8>> {
        let key = FrameKey::of(request);
        let found = self.entries.iter().rposition(|entry| entry.key == key);
        if let Some(hit) = found.and_then(|at| self.entries.remove(at)) {
            let pixels = Arc::clone(&hit.pixels);
            self.entries.push_back(hit);
            return pixels;
        }
        let pixels = super::render_frame_keyed(
            &request.content,
            request.width,
            request.height,
            request.dpr,
            request.backdrop.as_ref(),
        );
        self.keep(Entry {
            key,
            pixels: Arc::clone(&pixels),
        });
        pixels
    }

    /// Drop everything. The fonts changed, so every frame here was drawn with
    /// the wrong ones.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.total_bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backdrop::Backdrop;
    use crate::config::FontConfig;
    use takumi::prelude::ImageSource;
    use takumi_core::resources::image_buffer::ImageBuffer;

    fn request(width: u32, height: u32) -> RenderRequest {
        RenderRequest {
            id: "p1".into(),
            content: serde_json::json!({}),
            width,
            height,
            dpr: 1.0,
            backdrop: None,
            trace: None,
        }
    }

    fn cache() -> FrameCache {
        crate::render::init_global_ctx(FontConfig::default());
        FrameCache::new()
    }

    /// A hit hands back the very same buffer — the point of the whole module.
    #[test]
    fn the_same_request_twice_is_drawn_once() {
        let mut cache = cache();
        let first = cache.frame(&request(10, 10));
        let second = cache.frame(&request(10, 10));
        assert!(
            Arc::ptr_eq(&first, &second),
            "an identical request must be served from the cache, not drawn again"
        );
    }

    #[test]
    fn a_different_size_is_a_different_frame() {
        let mut cache = cache();
        let small = cache.frame(&request(10, 10));
        let large = cache.frame(&request(20, 20));
        assert!(
            !Arc::ptr_eq(&small, &large),
            "size is part of what makes a frame; these must not share an entry"
        );
    }

    /// Two panels can be the same size and hold the same tree while sitting over
    /// different parts of the wallpaper. Without the rect in the key they collide
    /// on one entry, and the second panel is served the first one's slice.
    #[test]
    fn same_content_over_a_different_slice_of_wallpaper_is_a_different_frame() {
        let mut cache = cache();
        let pixels = vec![0u8; 10 * 10 * 4];
        let image: ImageSource = ImageBuffer::from_rgba_bytes(pixels, 10, 10)
            .map(ImageSource::from)
            .expect("test image");
        let at = |x: i16| RenderRequest {
            backdrop: Some(Backdrop {
                generation: 1,
                rect: crate::layout::Rect {
                    x,
                    y: 0,
                    width: 10,
                    height: 10,
                },
                image: image.clone(),
            }),
            ..request(10, 10)
        };
        let left = cache.frame(&at(0));
        let right = cache.frame(&at(50));
        assert!(
            !Arc::ptr_eq(&left, &right),
            "two panels over different slices of wallpaper must not share an entry"
        );
    }

    /// A newer wallpaper under an otherwise-identical panel is a different
    /// picture, and the generation is the only thing that says so.
    #[test]
    fn a_newer_wallpaper_generation_is_a_different_frame() {
        let mut cache = cache();
        let pixels = vec![0u8; 10 * 10 * 4];
        let image: ImageSource = ImageBuffer::from_rgba_bytes(pixels, 10, 10)
            .map(ImageSource::from)
            .expect("test image");
        let rect = crate::layout::Rect {
            x: 0,
            y: 0,
            width: 10,
            height: 10,
        };
        let at = |generation: u64| RenderRequest {
            backdrop: Some(Backdrop {
                generation,
                rect,
                image: image.clone(),
            }),
            ..request(10, 10)
        };
        let before = cache.frame(&at(1));
        let after = cache.frame(&at(2));
        assert!(
            !Arc::ptr_eq(&before, &after),
            "a moved wallpaper must not be served the frame drawn over the old one"
        );
    }

    fn naming_picture(key: &str) -> RenderRequest {
        RenderRequest {
            content: serde_json::json!({
                "type": "img",
                "src": format!("{}{key}", crate::render::picture::PICTURE_SRC_PREFIX),
                "style": { "width": 10, "height": 10 }
            }),
            ..request(10, 10)
        }
    }

    /// The tree names the Picture by key, and the key is the same before and
    /// after the Picture arrives; only the generation says the pixels differ.
    #[test]
    fn a_newer_picture_generation_is_a_different_frame() {
        let mut cache = cache();
        let key = "cache-test/arrives";
        let before = cache.frame(&naming_picture(key));
        crate::render::picture::set_picture(
            key,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#0000ff"/></svg>"##.to_string(),
        );
        let after = cache.frame(&naming_picture(key));
        assert!(
            !Arc::ptr_eq(&before, &after),
            "a frame drawn before the Picture arrived must not be served after"
        );
    }

    /// The tree names the file by path, and the path is the same before and after
    /// the file is loaded.
    #[test]
    fn a_frame_drawn_before_its_image_file_loaded_is_a_different_frame() {
        let mut cache = cache();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("appears.svg");
        let showing_file = RenderRequest {
            content: serde_json::json!({
                "type": "img",
                "src": path.to_str().unwrap(),
                "style": { "width": 10, "height": 10 }
            }),
            ..request(10, 10)
        };
        crate::render::preload_layout_images(&showing_file.content);
        let before = cache.frame(&showing_file);
        std::fs::write(
            &path,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#0000ff"/></svg>"##,
        )
        .unwrap();
        crate::render::preload_layout_images(&showing_file.content);
        let after = cache.frame(&showing_file);
        assert!(
            !Arc::ptr_eq(&before, &after),
            "a frame drawn before the image file was loaded must not be served after"
        );
    }

    #[test]
    fn a_frame_that_shows_no_picture_survives_another_picture_changing() {
        let mut cache = cache();
        let before = cache.frame(&request(10, 10));
        crate::render::picture::set_picture(
            "cache-test/unrelated",
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>"##.to_string(),
        );
        let after = cache.frame(&request(10, 10));
        assert!(
            Arc::ptr_eq(&before, &after),
            "a chart redrawing somewhere must not cost every other frame a repaint"
        );
    }

    /// Every Tick numbers the Handlers afresh, and no Handler changes a pixel.
    #[test]
    fn a_frame_is_the_same_whatever_its_handlers_are() {
        let button =
            |label: &str, on_click: serde_json::Value, on_drag: serde_json::Value| RenderRequest {
                content: serde_json::json!({
                    "type": "div",
                    "children": [{
                        "type": "div",
                        "on_click": on_click,
                        "on_drag": on_drag,
                        "children": [label]
                    }]
                }),
                ..request(10, 10)
            };
        let numbered = |n: u64| serde_json::json!({ "$handler": n });
        let intents = serde_json::json!([{ "channel": "audio", "event": { "type": "mute" } }]);
        let mut cache = cache();
        let before = cache.frame(&button("mute", numbered(1), numbered(2)));
        let other_text = cache.frame(&button("unmute", numbered(1), numbered(2)));
        assert!(
            !Arc::ptr_eq(&before, &other_text),
            "the text is part of what makes a frame; these must not share an entry"
        );
        let renumbered = cache.frame(&button("mute", numbered(7), numbered(8)));
        assert!(
            Arc::ptr_eq(&before, &renumbered),
            "only the Handlers' numbers differ, so the frame must come from the cache"
        );
        let with_intents = cache.frame(&button("mute", intents.clone(), intents));
        assert!(
            Arc::ptr_eq(&before, &with_intents),
            "a Handler that is an array of intents must not change the frame either"
        );
    }

    #[test]
    fn clearing_forgets_everything() {
        let mut cache = cache();
        let first = cache.frame(&request(10, 10));
        cache.clear();
        let second = cache.frame(&request(10, 10));
        assert!(
            !Arc::ptr_eq(&first, &second),
            "a cleared cache must draw again; the fonts it drew with are gone"
        );
    }

    /// What one `showing` frame counts for: 10x10 pixels of 4 bytes, plus the
    /// content string, which is one letter in quotes.
    const FRAME_BYTES: usize = 10 * 10 * 4 + 3;

    fn showing(letter: &str) -> RenderRequest {
        RenderRequest {
            content: serde_json::json!(letter),
            ..request(10, 10)
        }
    }

    fn cache_of(max_bytes: usize) -> FrameCache {
        crate::render::init_global_ctx(FontConfig::default());
        FrameCache::with_max_bytes(max_bytes)
    }

    /// Size is the only limit: any number of frames stay while they fit, and a
    /// total equal to the limit fits.
    #[test]
    fn every_frame_is_kept_while_the_total_fits_the_limit() {
        let letters = ["a", "b", "c", "d", "e", "f", "g", "h"];
        let mut cache = cache_of(letters.len() * FRAME_BYTES);
        let first = letters.map(|l| cache.frame(&showing(l)));
        let second = letters.map(|l| cache.frame(&showing(l)));
        for (i, letter) in letters.iter().enumerate() {
            assert!(
                Arc::ptr_eq(&first[i], &second[i]),
                "frame {letter:?} fits the limit and must still be here"
            );
        }
    }

    /// Being asked for again counts as use, so the oldest frame is not always
    /// the one that goes.
    #[test]
    fn the_least_recently_used_frame_is_evicted_first() {
        let mut cache = cache_of(2 * FRAME_BYTES);
        let a = cache.frame(&showing("a"));
        let b = cache.frame(&showing("b"));
        cache.frame(&showing("a"));
        cache.frame(&showing("c"));
        assert!(
            Arc::ptr_eq(&a, &cache.frame(&showing("a"))),
            "a was used after b, so it must be kept"
        );
        assert!(
            !Arc::ptr_eq(&b, &cache.frame(&showing("b"))),
            "b was used least recently, so it must make room for c"
        );
    }

    /// A small frame can have a large tree, and the key keeps that tree in
    /// memory as a string.
    #[test]
    fn the_content_string_counts_towards_the_limit() {
        let mut cache = cache_of(FRAME_BYTES);
        let long = "a".repeat(FRAME_BYTES);
        let first = cache.frame(&showing(&long));
        let second = cache.frame(&showing(&long));
        assert!(
            !Arc::ptr_eq(&first, &second),
            "the pixels fit but the content string does not, so nothing is kept"
        );
    }

    /// Emptying the cache for a frame that can never fit would cost every other
    /// panel a repaint for nothing.
    #[test]
    fn a_frame_larger_than_the_limit_is_not_kept_and_evicts_nothing() {
        let mut cache = cache_of(2 * FRAME_BYTES);
        let small = cache.frame(&showing("a"));
        let large = cache.frame(&request(20, 20));
        assert_eq!(large.len(), 20 * 20 * 4, "the frame is still returned");
        assert!(
            !Arc::ptr_eq(&large, &cache.frame(&request(20, 20))),
            "a frame larger than the whole limit must not be kept"
        );
        assert!(
            Arc::ptr_eq(&small, &cache.frame(&showing("a"))),
            "a frame that is not kept must not push out one that is"
        );
    }

    /// The limit goes back up before looking, so only an eviction made by the
    /// lowering itself can be seen.
    #[test]
    fn lowering_the_limit_evicts_at_once() {
        let mut cache = cache_of(2 * FRAME_BYTES);
        let a = cache.frame(&showing("a"));
        let b = cache.frame(&showing("b"));
        cache.set_max_bytes(FRAME_BYTES);
        cache.set_max_bytes(2 * FRAME_BYTES);
        assert!(
            Arc::ptr_eq(&b, &cache.frame(&showing("b"))),
            "the newer frame fits the lower limit and must be kept"
        );
        assert!(
            !Arc::ptr_eq(&a, &cache.frame(&showing("a"))),
            "the older frame must go when the limit drops, not at the next draw"
        );
    }

    #[test]
    fn a_limit_of_zero_keeps_nothing() {
        let mut cache = cache_of(0);
        let first = cache.frame(&showing("a"));
        let second = cache.frame(&showing("a"));
        assert!(
            !Arc::ptr_eq(&first, &second),
            "with no room for any frame, each request must be drawn again"
        );
    }
}
