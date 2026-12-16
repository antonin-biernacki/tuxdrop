// TuxDrop's logo, shipped with the extension so that it shows even when the
// extension is installed on its own, without the icon theme's copy.

import Gio from 'gi://Gio';

const DIR = Gio.File.new_for_uri(import.meta.url).get_parent().get_child('icons');

/**
 * @param {string} name the file's name, without `.svg`
 * @returns {Gio.Icon} the icon. A name ending in `-symbolic` is recolored
 *   like the theme's symbolic icons.
 */
function icon(name) {
    return new Gio.FileIcon({file: DIR.get_child(`${name}.svg`)});
}

/** The Quick Settings toggle, while visible. */
export const VISIBLE = icon('tuxdrop-symbolic');

/** The logo's three parts, which the top bar lights up in turn. */
export const DOT = icon('tuxdrop-dot-symbolic');
export const NEAR_ARCS = icon('tuxdrop-near-arcs-symbolic');
export const FAR_ARCS = icon('tuxdrop-far-arcs-symbolic');

/** The Quick Settings toggle, while not visible. */
export const NOT_VISIBLE = icon('tuxdrop-disabled-symbolic');

/** The menu's "Visible for 10 Minutes". */
export const TEN_MINUTES_ICON = icon('tuxdrop-ten-minutes-symbolic');

/** The menu's "Visible Until Turned Off". */
export const UNTIL_OFF_ICON = icon('tuxdrop-until-off-symbolic');

/** The full-color logo: notifications and the About page. */
export const LOGO = icon('tuxdrop');
