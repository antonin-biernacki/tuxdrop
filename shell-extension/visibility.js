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

/** The Wi-Fi cards and adapters owly is known to work with. */
const COMPATIBLE_ADAPTERS = 'https://github.com/t4t5/owly#supported-hardware';

/**
 * What the menu says when visibility can't be turned on, by the daemon's
 * `Compatibility`, and where it points to. `help` is a section of
 * docs/troubleshooting.md.
 */
const BLOCKERS = {
    'not-running': {
        subtitle: () => _('Not working'),
        reason: () => _("The OwlyPost service isn't running. Try reinstalling OwlyPost."),
        help: 'the-service-isnt-running',
    },
    'unavailable': {
        subtitle: () => _('Not installed'),
        reason: () => _('A component OwlyPost needs is missing. Try reinstalling OwlyPost.'),
        help: 'a-component-is-missing',
    },
    'no-card': {
        subtitle: () => _('No Wi-Fi'),
        reason: () => _('No Wi-Fi card found. OwlyPost needs a compatible one.'),
        adapters: true,
    },
    'card-unplugged': {
        subtitle: () => _('Adapter unplugged'),
        reason: () => _("The Wi-Fi card set up for OwlyPost isn't plugged in."),
    },
    'card-unsupported': {
        subtitle: () => _('Wi-Fi not supported'),
        reason: () => _("This Wi-Fi card doesn't work with OwlyPost yet."),
        adapters: true,
    },
    'wifi-disconnected': {
        subtitle: () => _('Connect to Wi-Fi'),
        reason: () => _('Connect to a Wi-Fi network to use OwlyPost.'),
    },
    'wrong-network': {
        subtitle: () => _('Not on this network'),
        reason: () => _("OwlyPost can't work on this Wi-Fi network. Try another network, or use a compatible USB Wi-Fi adapter."),
        help: 'not-on-this-network',
    },
    'needs-setup': {
        subtitle: () => _('Needs setup'),
        reason: () => _('OwlyPost needs a little setup on this computer.'),
        help: 'needs-setup',
    },
};

/** The visibility periods the menu offers, 0 meaning until turned off. */
const PERIODS = [
    {seconds: TEN_MINUTES, label: () => _('Visible for 10 Minutes')},
    {seconds: 0, label: () => _('Visible Until Turned Off')},
];

const VisibilityToggle = GObject.registerClass(
class VisibilityToggle extends QuickMenuToggle {
    _init(daemon, url) {
        super._init({
            title: _('OwlyPost'),
            iconName: ICON,
            toggleMode: false,
        });
        this._daemon = daemon;
        this._helpUrl = `${url}/blob/main/docs/troubleshooting.md`;
        // The period a click on the toggle uses: the last one picked.
        this._period = TEN_MINUTES;
        this._ticker = 0;

        this.menu.setHeader(ICON, _('OwlyPost'), _('Receive files from nearby Apple devices'));

        // Why visibility can't be turned on, when it can't.
        this._reasonItem = new PopupMenu.PopupMenuItem('', {reactive: false});
        this._reasonItem.label.clutter_text.set({line_wrap: true, ellipsize: 0});
        this.menu.addMenuItem(this._reasonItem);
        this._helpItem = this.menu.addAction(_('Help'), () => this._openUri(this._link));
        this._adaptersItem = this.menu.addAction(_('Compatible Adapters'),
            () => this._openUri(COMPATIBLE_ADAPTERS));
        // What happens to Wi-Fi, when the card turns it off.
        this._wifiItem = new PopupMenu.PopupMenuItem(
            _('Your Wi-Fi turns off while OwlyPost is visible, and comes back afterwards.'),
            {reactive: false});
        this._wifiItem.label.clutter_text.set({line_wrap: true, ellipsize: 0});
        this.menu.addMenuItem(this._wifiItem);
        this._reasonSeparator = new PopupMenu.PopupSeparatorMenuItem();
        this.menu.addMenuItem(this._reasonSeparator);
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
            return 'not-running';
        return this._daemon.State ?? 'off';
    }

    /**
     * What stops visibility from being turned on, from `BLOCKERS`, or null.
     *
     * @returns {?object} the entry of `BLOCKERS`
     */
    get _blocker() {
        if (!this._daemon.g_name_owner)
            return BLOCKERS['not-running'];
        if (this.state !== 'off')
            return null;
        return BLOCKERS[this._daemon.Compatibility] ?? null;
    }

    _toggle() {
        if (this._blocker)
            this.menu.open();
        else if (this.state === 'off')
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
        const folder = GLib.build_filenamev([GLib.get_home_dir(), DOWNLOAD_DIR]);
        GLib.mkdir_with_parents(folder, 0o755);
        this._openUri(Gio.File.new_for_path(folder).get_uri());
    }

    _openUri(uri) {
        Main.panel.closeQuickSettings();
        try {
            Gio.AppInfo.launch_default_for_uri(uri, global.create_app_launch_context(0, -1));
        } catch (e) {
            Main.notifyError(_('OwlyPost cannot open %s').format(uri), e.message);
        }
    }

    _sync() {
        const state = this.state;
        this.checked = state === 'visible' || state === 'starting';
        const blocker = this._blocker;
        // Greyed out, but still opening the menu, which says why.
        if (blocker)
            this.add_style_pseudo_class('insensitive');
        else
            this.remove_style_pseudo_class('insensitive');
        this._reasonItem.label.text = blocker?.reason() ?? '';
        this._link = blocker?.help ? `${this._helpUrl}#${blocker.help}` : null;
        this._reasonItem.visible = Boolean(blocker);
        this._helpItem.visible = Boolean(this._link);
        this._adaptersItem.visible = Boolean(blocker?.adapters);
        this._wifiItem.visible = !blocker && Boolean(this._daemon.TurnsWifiOff);
        this._reasonSeparator.visible = this._reasonItem.visible || this._wifiItem.visible;
        for (const {item} of this._periodItems)
            item.setSensitive(!blocker);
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
        default:
            if (this._blocker)
                this.subtitle = this._blocker.subtitle();
            else if (this._daemon.TurnsWifiOff)
                this.subtitle = _('Turns Wi-Fi off');
            else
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
    _init(daemon, url) {
        super._init();
        this._daemon = daemon;
        this._icon = this._addIndicator();
        this._icon.iconName = ICON;
        this.quickSettingsItems.push(new VisibilityToggle(daemon, url));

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
