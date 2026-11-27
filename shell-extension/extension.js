// OwlyPost GNOME Shell extension.
//
// Placeholder for version 0.0. The Quick Settings toggle and the
// notifications arrive in version 0.3.

import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {DBUS_NAME} from './config.js';

export default class OwlyPostExtension extends Extension {
    enable() {
        console.debug(`${this.uuid}: enabled, daemon name ${DBUS_NAME}`);
    }

    disable() {
        console.debug(`${this.uuid}: disabled`);
    }
}
