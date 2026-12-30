use std::sync::Arc;

use crate::layout::{Rect, SurfaceSpec};
use crate::presentation::SurfaceFrame;

pub trait DisplayManager {
    type Panel;

    fn create_window(
        &mut self,
        spec: &SurfaceSpec,
        frame: &SurfaceFrame,
    ) -> anyhow::Result<Self::Panel>;
    fn update_position(
        &mut self,
        panel: &mut Self::Panel,
        spec: &SurfaceSpec,
    ) -> anyhow::Result<()>;
    fn update_dimensions(
        &mut self,
        panel: &mut Self::Panel,
        spec: &SurfaceSpec,
    ) -> anyhow::Result<()>;
    fn update_image(&mut self, panel: &mut Self::Panel, bgrx: &Arc<Vec<u8>>) -> anyhow::Result<()>;
    fn delete_window(&mut self, panel: Self::Panel) -> anyhow::Result<()>;

    /// Paint `frame` into the desktop background of the spec's Screen.
    ///
    /// The frame is always exactly the Screen's physical size — there is no
    /// scaling or fitting here. Anything of that sort (cover, contain, tiling,
    /// gradients, solid colours) is expressed in the layout subtree and comes
    /// out of takumi already rasterized, same as for a panel.
    ///
    /// X11, macOS and Wayland implement this. Anywhere else the default rejects
    /// the node, which the presenter reports once, at create time.
    fn paint_wallpaper(&mut self, spec: &SurfaceSpec, _frame: &SurfaceFrame) -> anyhow::Result<()> {
        anyhow::bail!(
            "<wallpaper id=\"{}\"> is not supported by this display backend",
            spec.id
        )
    }

    /// Read `region` of the wallpaper last painted on `output` back from the display.
    ///
    /// `region` is in physical pixels from that wallpaper's top left. The answer is
    /// tightly packed BGRX, `region.width * region.height * 4` bytes, or `None` if
    /// there is nothing to read. Default: this backend cannot read it.
    fn read_wallpaper(&mut self, _output: &str, _region: Rect) -> Option<Vec<u8>> {
        None
    }

    /// Drop whatever the backend holds for the wallpaper `id` (e.g. a Wayland
    /// layer surface). Called when a `<wallpaper>` node is deleted or renamed.
    /// Default: nothing to drop.
    fn delete_wallpaper(&mut self, _id: &str) {}

    fn flush(&mut self) {}
}
