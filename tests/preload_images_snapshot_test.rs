//! One test only: the render context is global to the process, so a second test
//! running beside this one could replace it.

use tauler::config::FontConfig;
use tauler::{init_global_ctx, preload_layout_images, with_global_ctx};

/// Preloading runs on every tick, often while a render holds a snapshot of the
/// context. Taking the context for writing then copies all of it, fonts and image
/// map included, so a tick that has nothing to load must not do that.
#[test]
fn preloading_an_already_loaded_image_leaves_the_context_a_render_holds_in_place() {
    init_global_ctx(FontConfig {
        files_only: true,
        ..FontConfig::default()
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("icon.svg");
    std::fs::write(
        &path,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4" fill="red"/></svg>"#,
    )
    .unwrap();
    let src = path.to_str().unwrap();
    let layout = serde_json::json!({
        "type": "div",
        "children": [{"type": "img", "src": src}]
    });

    preload_layout_images(&layout);

    with_global_ctx(|held| {
        assert!(
            held.images.contains_key(src),
            "precondition: the first preload stores the image"
        );

        preload_layout_images(&layout);

        with_global_ctx(|current| {
            assert!(
                std::ptr::eq(held, current),
                "the context was copied although there was nothing to load"
            );
        });
    });
}
