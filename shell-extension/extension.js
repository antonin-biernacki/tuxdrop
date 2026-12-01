// TuxDrop GNOME Shell extension: a Quick Settings toggle to become visible
// to nearby Apple devices, on top of the TuxDrop session daemon.

import Gio from 'gi://Gio';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';

import {DBUS_NAME} from './config.js';
import {connect, start} from './daemon.js';
import {Notifier} from './notifications.js';
import {VisibilityIndicator} from './visibility.js';

/**
 * Moves the toggle next to Wi-Fi and Bluetooth, with the other connections.
 * The public API puts external toggles last. This reads GNOME Shell's own
 * Bluetooth and network indicators, which aren't API: if they aren't
 * there, the toggle stays last.
 *
 * @param {object} quickSettings the Quick Settings panel button
 * @param {Array} items the extension's Quick Settings items
 */
function placeAfterConnections(quickSettings, items) {
    const anchor = quickSettings._bluetooth?.quickSettingsItems?.at(-1) ??
        quickSettings._network?.quickSettingsItems?.at(-1);
    const grid = anchor?.get_parent();
    if (!grid)
        return;
    let previous = anchor;
    for (const item of items) {
        if (item.get_parent() !== grid)
            return;
        grid.set_child_above_sibling(item, previous);
        previous = item;
    }
}

export default class TuxDropExtension extends Extension {
    enable() {
        this._cancellable = new Gio.Cancellable();
        this._start(this._cancellable);
    }

    async _start(cancellable) {
        let daemon;
        try {
            daemon = await connect(cancellable);
        } catch (e) {
            if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                console.error(`${this.uuid}: cannot reach the daemon: ${e.message}`);
            return;
        }
        if (cancellable.is_cancelled())
            return;
        this._notifier = new Notifier(daemon);
        this._indicator = new VisibilityIndicator(daemon, this.getSettings(DBUS_NAME), this.metadata.url,
            () => this.openPreferences());
        const quickSettings = Main.panel.statusArea.quickSettings;
        quickSettings.addExternalIndicator(this._indicator);
        placeAfterConnections(quickSettings, this._indicator.quickSettingsItems);
        start(cancellable).catch(e => {
            if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                console.error(`${this.uuid}: cannot start the daemon: ${e.message}`);
        });
    }

    disable() {
        this._cancellable.cancel();
        this._cancellable = null;
        this._indicator?.destroy();
        this._indicator = null;
        this._notifier?.destroy();
        this._notifier = null;
    }
}
