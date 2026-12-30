//! Keeping a broken embedded image from costing the frame it is in.
//!
//! takumi resolves a `data:` image from its header and decodes the pixels only when
//! it draws them, so a cut-off file fails the whole render. The error does not say
//! which image it was. [`without_broken_images`] finds out by drawing each embedded
//! image on its own, and swaps the broken ones for an empty image.
//!
//! It runs only after a render has failed: checking up front would cost every healthy
//! frame a walk of its layout and a second draw of its images.

use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{LazyLock, Mutex};

use serde_json::Value;
use takumi::prelude::{Cache, Error, Fonts, Node, RenderOptions, Viewport};
use takumi::render;

const URI_PREFIX: &str = "data:";

/// Resolves to an image that draws nothing. An `<img>` with no `src` at all would be a
/// layout error, which blanks the whole surface.
const EMPTY_IMAGE: &str = "data:,";

/// Hashes of the URIs already warned about; the URIs themselves can be megabytes.
static WARNED: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Mutex::default);

/// A copy of `content` in which every embedded image that cannot be drawn is empty.
pub fn without_broken_images(content: &Value, fonts: &Fonts, cache: &Cache) -> Value {
    let mut content = content.clone();
    replace_broken(&mut content, &|uri| is_broken(uri, fonts, cache));
    content
}

fn replace_broken(value: &mut Value, is_broken: &impl Fn(&str) -> bool) {
    match value {
        Value::Object(map) => {
            let is_img = map.get("type").and_then(Value::as_str) == Some("img");
            for (key, value) in map {
                match value {
                    Value::String(_) if key == "children" => {} // text, not an image
                    Value::String(src) if is_img && key == "src" => {
                        let uri = src.trim();
                        if uri.starts_with(URI_PREFIX) && is_broken(uri) {
                            *src = EMPTY_IMAGE.to_string();
                        }
                    }
                    Value::String(css) => *css = replace_broken_in_css(css, is_broken),
                    _ => replace_broken(value, is_broken),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                replace_broken(item, is_broken);
            }
        }
        _ => {}
    }
}

/// `css` is a style value or a `class`, where an image is written `url(data:…)`.
fn replace_broken_in_css(css: &str, is_broken: &impl Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(start) = rest.find(URI_PREFIX) {
        let (before, from_uri) = rest.split_at(start);
        let end = from_uri.find([')', '"', '\'']).unwrap_or(from_uri.len());
        let (uri, after) = from_uri.split_at(end);
        out.push_str(before);
        out.push_str(if is_broken(uri) { EMPTY_IMAGE } else { uri });
        rest = after;
    }
    out + rest
}

/// Whether drawing `uri` fails, warning the first time it does.
fn is_broken(uri: &str, fonts: &Fonts, cache: &Cache) -> bool {
    let options = RenderOptions::builder()
        .fonts(fonts)
        .cache(cache.clone())
        .viewport(Viewport::new((Some(1), Some(1))))
        .node(Node::image((uri, 1.0, 1.0)))
        .build();
    let Err(Error::ImageResolveError(error)) = render(options) else {
        return false;
    };
    let mut hasher = DefaultHasher::new();
    uri.hash(&mut hasher);
    if WARNED.lock().unwrap().insert(hasher.finish()) {
        tracing::warn!(%error, "could not decode embedded image");
    }
    true
}
