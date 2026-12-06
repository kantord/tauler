/**
 * Where the wallpaper's own script (script.ts) is served: the path of
 * src/app/wallpaper.js/route.ts, with a version made from the script's
 * content so that a cached copy is never used for a changed script.
 * next.config.mjs computes the version (scripts/wallpaper-bundle.mjs) and
 * inlines it. A module of its own because the server layout and the client
 * <Wallpaper> both need it, and must ask for the same URL.
 */
export const WALLPAPER_SCRIPT = `/wallpaper.js?v=${process.env.NEXT_PUBLIC_WALLPAPER_VERSION}`
