//! The wallpaper-behind-a-panel chain: publish a wallpaper, render a panel over
//! it, and check the panel actually shows the pixels it covers.
//!
//! Every render here goes through [`render_frame_keyed`] — the same call the
//! render worker makes, so what these check is the crop and the binding rather
//! than the caching around them. Whether two panels can be served each other's
//! slice is a question about the key, and lives with the key in
//! `src/render/cache.rs`.
//!
//! Tests share one process-wide wallpaper registry, so each one uses its own
//! output name and its own surface ids and stays independent under `cargo test`'s
//! default parallelism.

use std::sync::Arc;

use tauler::backdrop::{crop_for, Backdrop, ROOT_BG_KEY};
use tauler::config::FontConfig;
use tauler::layout::{SurfaceKind, SurfaceSpec};
use tauler::{init_global_ctx, render_frame_keyed};

const WALL: u32 = 100;
const PANEL: u32 = 20;

/// Left half red, right half blue, so a crop at the wrong offset is visible.
fn split_wallpaper_bgrx() -> Vec<u8> {
    (0..WALL * WALL)
        .flat_map(|i| {
            if i % WALL < WALL / 2 {
                [0, 0, 255, 0] // BGRX red
            } else {
                [255, 0, 0, 0] // BGRX blue
            }
        })
        .collect()
}

/// A uniformly green wallpaper, standing in for "the user changed their wallpaper".
fn green_wallpaper_bgrx() -> Vec<u8> {
    (0..WALL * WALL).flat_map(|_| [0, 255, 0, 0]).collect()
}

fn spec(kind: SurfaceKind, id: &str, output: &str, x: i32, w: u32, h: u32) -> SurfaceSpec {
    SurfaceSpec {
        id: id.to_string(),
        kind,
        anchor: None,
        width: w,
        height: h,
        x,
        y: 0,
        output: Some(output.to_string()),
        above: false,
        content: serde_json::Value::Null,
        dpr: 1.0,
    }
}

fn panel(id: &str, output: &str, x: i32) -> SurfaceSpec {
    SurfaceSpec {
        content: backdrop_content(),
        ..spec(SurfaceKind::Panel, id, output, x, PANEL, PANEL)
    }
}

/// A panel whose whole surface is the backdrop image.
///
/// An `<img>` node, not `backgroundImage: url(tauler:root-bg)` — the image node is the
/// documented path (~5ms vs ~19ms), so that is the one worth covering.
fn backdrop_content() -> serde_json::Value {
    serde_json::json!({
        "type": "div",
        "style": { "position": "relative", "width": "100%", "height": "100%" },
        "children": [{
            "type": "img",
            "src": ROOT_BG_KEY,
            "style": {
                "position": "absolute",
                "top": 0, "left": 0,
                "width": "100%", "height": "100%"
            }
        }]
    })
}

/// Record a wallpaper frame. Nothing here can read it back, so it is there to sample
/// only while the caller keeps it.
#[must_use]
fn publish(output: &str, pixels: Vec<u8>) -> Arc<Vec<u8>> {
    let frame = Arc::new(pixels);
    tauler::backdrop::record_wallpaper(
        &spec(SurfaceKind::Wallpaper, "wall", output, 0, WALL, WALL),
        &frame,
        WALL,
        WALL,
    );
    frame
}

/// Render `p` exactly as the pipeline does: crop first, then render against it.
fn render_panel(p: &SurfaceSpec) -> ((u8, u8, u8), Option<Backdrop>) {
    let backdrop = crop_for(p, (PANEL, PANEL));
    let bgrx = render_frame_keyed(&backdrop_content(), PANEL, PANEL, 1.0, backdrop.as_ref());
    // The frame is BGRX; report it as RGB so the assertions read naturally.
    ((bgrx[2], bgrx[1], bgrx[0]), backdrop)
}

const RED: (u8, u8, u8) = (255, 0, 0);
const BLUE: (u8, u8, u8) = (0, 0, 255);
const GREEN: (u8, u8, u8) = (0, 255, 0);

#[test]
fn panel_over_the_right_half_of_the_wallpaper_renders_blue() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("right-half", split_wallpaper_bgrx());

    // A 20x20 panel at x=60 sits entirely inside the blue half.
    let (rgb, backdrop) = render_panel(&panel("rh", "right-half", 60));
    assert!(
        backdrop.is_some(),
        "a panel over a published wallpaper must get a backdrop"
    );
    assert_eq!(rgb, BLUE, "panel at x=60 must sample the blue half");
}

#[test]
fn panel_over_the_left_half_of_the_wallpaper_renders_red() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("left-half", split_wallpaper_bgrx());

    let (rgb, _) = render_panel(&panel("lh", "left-half", 0));
    assert_eq!(rgb, RED, "panel at x=0 must sample the red half");
}

#[test]
fn a_wallpaper_does_not_sample_itself() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("self", split_wallpaper_bgrx());
    let wallpaper = spec(SurfaceKind::Wallpaper, "wall", "self", 0, WALL, WALL);
    assert!(
        crop_for(&wallpaper, (WALL, WALL)).is_none(),
        "a wallpaper has nothing behind it and must not get a backdrop"
    );
}

/// The bug this guards: `root-bg` used to be one global key that nothing ever
/// cleared, so a panel on a bare output rendered whatever slice the *previous*
/// panel installed — another output's pixels. Asserting the crop is `None` is
/// not enough; the rendered pixels are what the user sees.
#[test]
fn a_panel_on_an_output_with_no_wallpaper_renders_no_backdrop() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("bare-neighbour", split_wallpaper_bgrx());

    // Render a panel that *does* have a backdrop first, so a stale `root-bg`
    // would be sitting there for the next render to pick up.
    let (rgb, _) = render_panel(&panel("covered", "bare-neighbour", 0));
    assert_eq!(rgb, RED, "precondition: the covered panel renders red");

    let (rgb, backdrop) = render_panel(&panel("bare", "no-wallpaper-here", 0));
    assert!(
        backdrop.is_none(),
        "no wallpaper on that output means no backdrop"
    );
    assert_ne!(
        rgb, RED,
        "a panel with no wallpaper must not show the previous panel's crop"
    );
}

/// The bug this guards: the render cache was keyed without the crop's rect, so
/// two same-size, same-content panels over one wallpaper collided on a single
/// entry and the second was served the first one's slice.
#[test]
fn two_identical_panels_over_one_wallpaper_get_their_own_slices() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("two-panels", split_wallpaper_bgrx());

    // Same size, same content JSON, same output, same generation — only the
    // position differs, so the rect is the only thing keeping them apart.
    let (left, _) = render_panel(&panel("left", "two-panels", 0));
    let (right, _) = render_panel(&panel("right", "two-panels", 60));

    assert_eq!(left, RED, "the left panel sees the red half");
    assert_eq!(
        right, BLUE,
        "the right panel must see blue, not the left panel's cached red frame"
    );
}

/// The bug this guards: a panel whose own content never changes still has to
/// re-render when the wallpaper moves under it. The generation is what makes the
/// otherwise-identical render miss the cache.
#[test]
fn a_wallpaper_change_re_renders_a_panel_whose_content_is_unchanged() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("changing", split_wallpaper_bgrx());

    let p = panel("restful", "changing", 0);
    let (before, first) = render_panel(&p);
    assert_eq!(before, RED, "starts on the red half");

    let _frame = publish("changing", green_wallpaper_bgrx());
    let (after, second) = render_panel(&p);

    assert_ne!(
        first.map(|b| b.generation),
        second.map(|b| b.generation),
        "a republished wallpaper must bump the generation"
    );
    assert_eq!(
        after, GREEN,
        "the panel must show the new wallpaper even though its content is identical"
    );
}

/// Render `content` over `p`'s slice of the wallpaper and return pixel `(1, 1)` as RGB.
fn render_corner(p: &SurfaceSpec, content: &serde_json::Value) -> (u8, u8, u8) {
    let backdrop = crop_for(p, (PANEL, PANEL));
    assert!(backdrop.is_some(), "the panel must get a backdrop");
    let bgrx = render_frame_keyed(content, PANEL, PANEL, 1.0, backdrop.as_ref());
    let i = ((PANEL + 1) * 4) as usize;
    (bgrx[i + 2], bgrx[i + 1], bgrx[i])
}

/// Pins the paint order everything below relies on (CSS 2.1 Appendix E): an absolutely
/// positioned box paints *after* an in-flow sibling at `z-index: auto`, even though it
/// comes first in the tree. takumi-core 0.25 painted both in tree order; 0.29 follows
/// the spec. If a takumi bump changes this again, this fails before the frame breaks.
#[test]
fn an_absolute_backdrop_paints_over_a_later_in_flow_sibling() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("paint-order", green_wallpaper_bgrx());

    let content = serde_json::json!({
        "type": "div",
        "style": { "position": "relative", "width": "100%", "height": "100%" },
        "children": [
            backdrop_content()["children"][0].clone(),
            {
                "type": "div",
                "style": { "width": "100%", "height": "100%", "backgroundColor": "#ff0000" }
            }
        ]
    });
    assert_eq!(
        render_corner(&panel("po", "paint-order", 0), &content),
        GREEN,
        "the absolute backdrop paints last and covers the in-flow div"
    );
}

/// The bug: `<Workspaces>` frames were invisible, painted over by the `root-bg`
/// backdrop the generated frame panel adds behind them.
#[test]
fn a_workspaces_frame_paints_over_its_own_backdrop() {
    init_global_ctx(FontConfig::default());
    let _frame = publish("frame", green_wallpaper_bgrx());

    let wrapper = serde_json::json!({
        "type": "div",
        "style": {
            "width": "100%", "height": "100%", "padding": 5,
            "backgroundColor": "#ff0000"
        },
        "children": [{
            "type": "div",
            "style": { "width": "100%", "height": "100%" },
            "data-tauler-workspaces-content": true
        }]
    });
    let layout = tauler::workspaces::lay_out("ws", &wrapper, PANEL, PANEL);
    let content = &layout.panels[0]["children"][0];

    assert_eq!(
        render_corner(&panel("fr", "frame", 0), content),
        RED,
        "the wrapper's 5px band must show its own colour, not the wallpaper"
    );
}
