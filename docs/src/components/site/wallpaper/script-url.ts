/**
 * Where the site's own scripts are served, apart from the app's JavaScript.
 * A module of its own because the server layout, the client <Wallpaper> and
 * the scripts themselves need the paths.
 */

/** The wallpaper's script (script.ts), from src/app/wallpaper.js/route.ts. */
export const WALLPAPER_SCRIPT = '/wallpaper.js'

/** The room's script (../room/room.ts), from src/app/room.js/route.ts. */
export const ROOM_SCRIPT = '/room.js'
