// TuxDrop's logo in the top bar, which lights up from its dot outwards
// during a transfer, as in the send window (window/src/logo.rs).

import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';
import St from 'gi://St';

import {DOT, FAR_ARCS, NEAR_ARCS} from './icons.js';

/** How long a round takes, in milliseconds. */
const ROUND = 1400;

/** When the arcs light up and go dim, as parts of a round. */
const NEAR_LIGHTS = [0.10, 0.32];
const FAR_LIGHTS = [0.35, 0.57];
const DIMS = [0.68, 0.93];

/** How much of dim arcs shows. */
const DIM = 0.25;

/**
 * @param {number} at a part of a round, from 0 to 1
 * @param {number[]} times when it starts and ends
 * @returns {number} how far `at` is between the two, eased at both ends
 */
function ease(at, [from, to]) {
    const t = Math.min(Math.max((at - from) / (to - from), 0), 1);
    return t * t * (3 - 2 * t);
}

/**
 * @returns {boolean} whether animations are wanted: turned on, and not
 *   reduced, which GNOME 51 sets apart. Older versions don't have the
 *   latter.
 */
function moves() {
    const settings = St.Settings.get();
    const reduced = St.ReducedMotion !== undefined &&
        settings.reduced_motion === St.ReducedMotion.REDUCE;
    return settings.enable_animations && !reduced;
}

export const AnimatedLogo = GObject.registerClass(
class AnimatedLogo extends St.Widget {
    _init() {
        super._init({layout_manager: new Clutter.BinLayout()});
        // On top of each other, they make the whole logo.
        [this._dot, this._near, this._far] = [DOT, NEAR_ARCS, FAR_ARCS].map(gicon => {
            // The theme only drops the padding of an indicator's own icons.
            const part = new St.Icon({gicon, style_class: 'system-status-icon', style: 'padding: 0;'});
            this.add_child(part);
            return part;
        });
        this._animated = false;
        this._timeline = new Clutter.Timeline({actor: this, duration: ROUND, repeat_count: -1});
        this._timeline.connect('new-frame', () => this._draw(this._timeline.get_progress()));
        // GNOME's animations may be turned off or reduced meanwhile.
        St.Settings.get().connectObject('notify', () => this._sync(), this);
        this.connect('destroy', () => this._timeline.stop());
    }

    /** Whether something is under way. Otherwise the logo stays still. */
    set animated(animated) {
        if (animated === this._animated)
            return;
        this._animated = animated;
        this._sync();
    }

    _sync() {
        if (this._animated && moves()) {
            this._timeline.start();
            return;
        }
        this._timeline.stop();
        this._near.opacity = 255;
        this._far.opacity = 255;
    }

    _draw(at) {
        const dims = 1 - ease(at, DIMS);
        const opacity = lights => Math.round(255 * (DIM + (1 - DIM) * ease(at, lights) * dims));
        this._near.opacity = opacity(NEAR_LIGHTS);
        this._far.opacity = opacity(FAR_LIGHTS);
    }
});
