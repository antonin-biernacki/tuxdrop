// The Quick Settings toggle that makes the computer visible to nearby Apple
// devices, and the top bar icon shown while it is.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {QuickMenuToggle, SystemIndicator} from 'resource:///org/gnome/shell/ui/quickSettings.js';
import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';

import {DOWNLOAD_DIR} from './config.js';
import {errorMessage} from './daemon.js';

const ICON = 'mail-send-receive-symbolic';

/** How long "Visible for 10 minutes" lasts, in seconds. */
const TEN_MINUTES = 600;

/** The visibility periods the menu offers, 0 meaning until turned off. */
const PERIODS = [
    {seconds: TEN_MINUTES, label: () => _('Visible for 10 Minutes')},
    {seconds: 0, label: () => _('Visible Until Turned Off')},
];

const VisibilityToggle = GObject.registerClass(
class VisibilityToggle extends QuickMenuToggle {
    _init(daemon) {
        super._init({
            title: _('OwlyPost'),
            iconName: ICON,
            toggleMode: false,
        });
        this._daemon = daemon;
        // The period a click on the toggle uses: the last one picked.
        this._period = TEN_MINUTES;
        this._ticker = 0;

        this.menu.setHeader(ICON, _('OwlyPost'), _('Receive files from nearby Apple devices'));
        this._periodItems = PERIODS.map(period => {
            const item = this.menu.addAction(period.label(), () => this._pick(period.seconds));
            return {period: period.seconds, item};
        });
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(_('Open the OwlyPost Folder'), () => this._openFolder());

        this.connect('clicked', () => this._toggle());
        this._daemon.connectObject(
            'g-properties-changed', () => this._sync(),
            'notify::g-name-owner', () => this._sync(),
            this);
        this._sync();
    }

    get state() {
        if (!this._daemon.g_name_owner)
            return 'unavailable';
        return this._daemon.State ?? 'off';
    }

    _toggle() {
        if (this.state === 'off')
            this._setVisible(this._period);
        else
            this._stop();
    }

    _pick(seconds) {
        this._period = seconds;
        this._setVisible(seconds);
    }

    async _setVisible(seconds) {
        try {
            await this._daemon.SetVisibleAsync(seconds);
        } catch (e) {
            Main.notifyError(_('OwlyPost could not become visible'), errorMessage(e));
        }
    }

    async _stop() {
        try {
            await this._daemon.StopAsync();
        } catch (e) {
            Main.notifyError(_('OwlyPost could not stop'), errorMessage(e));
        }
    }

    _openFolder() {
        Main.panel.closeQuickSettings();
        const folder = GLib.build_filenamev([GLib.get_home_dir(), DOWNLOAD_DIR]);
        GLib.mkdir_with_parents(folder, 0o755);
        try {
            Gio.AppInfo.launch_default_for_uri(
                Gio.File.new_for_path(folder).get_uri(),
                global.create_app_launch_context(0, -1));
        } catch (e) {
            Main.notifyError(_('Cannot open the OwlyPost folder'), e.message);
        }
    }

    _sync() {
        const state = this.state;
        this.checked = state === 'visible' || state === 'starting';
        this.reactive = state !== 'unavailable';
        // While visible, the period that runs, whoever picked it.
        const running = state === 'visible' && this._daemon.VisibleUntil === 0
            ? 0
            : this._period;
        for (const {period, item} of this._periodItems) {
            item.setOrnament(this.checked && period === running
                ? PopupMenu.Ornament.CHECK
                : PopupMenu.Ornament.NONE);
        }
        this._syncSubtitle();

        const ticking = state === 'visible' && this._daemon.VisibleUntil > 0;
        if (ticking && !this._ticker) {
            this._ticker = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, 1, () => {
                this._syncSubtitle();
                return GLib.SOURCE_CONTINUE;
            });
        } else if (!ticking && this._ticker) {
            GLib.source_remove(this._ticker);
            this._ticker = 0;
        }
    }

    _syncSubtitle() {
        switch (this.state) {
        case 'starting':
            this.subtitle = _('Starting...');
            break;
        case 'visible':
            this.subtitle = this._timeLeft();
            break;
        case 'unavailable':
            this.subtitle = _('Not running');
            break;
        default:
            this.subtitle = null;
        }
    }

    _timeLeft() {
        const until = this._daemon.VisibleUntil;
        if (!until)
            return _('Until turned off');
        const left = until - Math.floor(Date.now() / 1000);
        if (left < 60)
            return _('Less than a minute left');
        const minutes = Math.ceil(left / 60);
        return ngettext('%d minute left', '%d minutes left', minutes).format(minutes);
    }

    destroy() {
        if (this._ticker) {
            GLib.source_remove(this._ticker);
            this._ticker = 0;
        }
        super.destroy();
    }
});

export const VisibilityIndicator = GObject.registerClass(
class VisibilityIndicator extends SystemIndicator {
    _init(daemon) {
        super._init();
        this._daemon = daemon;
        this._icon = this._addIndicator();
        this._icon.iconName = ICON;
        this.quickSettingsItems.push(new VisibilityToggle(daemon));

        this._daemon.connectObject(
            'g-properties-changed', () => this._sync(),
            'notify::g-name-owner', () => this._sync(),
            this);
        this._sync();
    }

    _sync() {
        this._icon.visible = Boolean(this._daemon.g_name_owner) &&
            this._daemon.State === 'visible';
    }

    destroy() {
        this.quickSettingsItems.forEach(item => item.destroy());
        super.destroy();
    }
});
