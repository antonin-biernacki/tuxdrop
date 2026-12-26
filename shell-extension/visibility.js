// The Quick Settings toggle that makes the computer visible to nearby
// devices, and the top bar icon shown while the Wi-Fi card is in use.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Meta from 'gi://Meta';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import Shell from 'gi://Shell';
import St from 'gi://St';

import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {QuickMenuToggle, SystemIndicator} from 'resource:///org/gnome/shell/ui/quickSettings.js';
import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';

import {COMPATIBLE_ADAPTERS, blockers} from './compat.js';
import {WINDOW_ID} from './config.js';
import {errorMessage} from './daemon.js';
import {NOT_VISIBLE, TEN_MINUTES_ICON, UNTIL_OFF_ICON, VISIBLE} from './icons.js';
import {AnimatedLogo} from './logo.js';
import {WifiDialog} from './wifiDialog.js';

/** How long "Visible for 10 minutes" lasts, in seconds. */
const TEN_MINUTES = 600;

const BLOCKERS = blockers(_);

/** The visibility periods the menu offers, 0 meaning until turned off. */
const PERIODS = [
    {seconds: TEN_MINUTES, label: () => _('Visible for 10 Minutes'), icon: TEN_MINUTES_ICON},
    {seconds: 0, label: () => _('Visible Until Turned Off'), icon: UNTIL_OFF_ICON},
];

const VisibilityToggle = GObject.registerClass(
class VisibilityToggle extends QuickMenuToggle {
    _init(daemon, settings, url, openPreferences) {
        super._init({
            title: _('TuxDrop'),
            gicon: NOT_VISIBLE,
            toggleMode: false,
        });
        this._daemon = daemon;
        this._settings = settings;
        this._helpUrl = `${url}/blob/main/docs/troubleshooting.md`;
        // The period a click on the toggle uses: the last one picked.
        this._period = TEN_MINUTES;
        this._ticker = 0;

        this.menu.setHeader(VISIBLE, _('TuxDrop'), _('Receive files from nearby devices'));

        // Why visibility can't be turned on, when it can't.
        this._reasonItem = new PopupMenu.PopupMenuItem('', {reactive: false});
        this._reasonItem.label.clutter_text.set({line_wrap: true, ellipsize: 0});
        this.menu.addMenuItem(this._reasonItem);
        this._helpItem = this.menu.addAction(_('Help'), () => this._openUri(this._link));
        this._adaptersItem = this.menu.addAction(_('Compatible Adapters'),
            () => this._openUri(COMPATIBLE_ADAPTERS));
        // What happens to Wi-Fi, when the card turns it off.
        this._wifiItem = new PopupMenu.PopupMenuItem(
            _('Your Wi-Fi turns off while TuxDrop is visible, and comes back afterwards.'),
            {reactive: false});
        this._wifiItem.label.clutter_text.set({line_wrap: true, ellipsize: 0});
        this.menu.addMenuItem(this._wifiItem);
        this._reasonSeparator = new PopupMenu.PopupSeparatorMenuItem();
        this.menu.addMenuItem(this._reasonSeparator);
        this._periodItems = PERIODS.map(period => {
            const item = this.menu.addAction(period.label(), () => this._pick(period.seconds), period.icon);
            return {period: period.seconds, item};
        });
        // When the user chose not to be asked, and the period is short.
        this._unaskedItem = new PopupMenu.PopupMenuItem(_('Accepting without asking'),
            {reactive: false});
        this.menu.addMenuItem(this._unaskedItem);
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        // Greyed out while the clipboard is empty, checked as the menu opens.
        this._clipboardItem = this.menu.addAction(_('Send Clipboard'), () => this.sendClipboard());
        this.menu.connectObject('open-state-changed', (menu, open) => {
            if (open)
                this._syncClipboard();
        }, this);
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this.menu.addAction(_('TuxDrop Settings'), () => {
            Main.panel.closeQuickSettings();
            openPreferences();
        });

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

    /**
     * What stops AirDrop while Quick Share works, from `BLOCKERS`, or null.
     *
     * @returns {?object} the entry of `BLOCKERS`
     */
    get _airDropBlocker() {
        if (this._blocker || this.state !== 'off')
            return null;
        return BLOCKERS[this._daemon.AirDrop] ?? null;
    }

    _toggle() {
        // Wi-Fi comes back first: the daemon says when it is done.
        if (this.state === 'stopping')
            return;
        if (this._blocker)
            this.menu.open();
        else if (this.state === 'off')
            this._setVisible(this._period);
        else
            this._stop();
    }

    /**
     * What the visibility shortcut does: a click, with Quick Settings
     * opened when the menu has to say why visibility can't be turned on.
     */
    toggleByShortcut() {
        if (this._blocker)
            Main.panel.statusArea.quickSettings.menu.open();
        this._toggle();
    }

    _pick(seconds) {
        this._period = seconds;
        this._setVisible(seconds);
    }

    /**
     * Becomes visible for `seconds`, after asking when that turns off the
     * Wi-Fi connection that is up and the user didn't say not to ask.
     *
     * @param {number} seconds how long, 0 meaning until turned off
     */
    _setVisible(seconds) {
        const asks = this._turnsWifiOff() && this._settings.get_boolean('warn-wifi-off');
        if (!asks) {
            this._becomeVisible(seconds);
            return;
        }
        Main.panel.closeQuickSettings();
        this._dialog?.close();
        this._dialog = new WifiDialog(askAgain => {
            if (!askAgain)
                this._settings.set_boolean('warn-wifi-off', false);
            this._becomeVisible(seconds);
        });
        this._dialog.connect('destroy', () => {
            this._dialog = null;
        });
        this._dialog.open();
    }

    async _becomeVisible(seconds) {
        try {
            await this._daemon.SetVisibleAsync(seconds);
        } catch (e) {
            Main.notifyError(_('TuxDrop could not become visible'), errorMessage(e));
        }
    }

    async _stop() {
        try {
            await this._daemon.StopAsync();
        } catch (e) {
            Main.notifyError(_('TuxDrop could not stop'), errorMessage(e));
        }
    }

    _syncClipboard() {
        const types = St.Clipboard.get_default().get_mimetypes(St.ClipboardType.CLIPBOARD);
        this._clipboardItem.setSensitive(types.length > 0);
    }

    /** Opens the send window, which reads the clipboard itself. */
    sendClipboard() {
        Main.panel.closeQuickSettings();
        const app = Shell.AppSystem.get_default().lookup_app(`${WINDOW_ID}.desktop`);
        if (!app) {
            Main.notifyError(_('TuxDrop cannot send the clipboard'), _('The send window is not installed.'));
            return;
        }
        app.launch_action('send-clipboard', global.get_current_time(), -1);
    }

    _openUri(uri) {
        Main.panel.closeQuickSettings();
        try {
            Gio.AppInfo.launch_default_for_uri(uri, global.create_app_launch_context(0, -1));
        } catch (e) {
            Main.notifyError(_('TuxDrop cannot open %s').format(uri), e.message);
        }
    }

    _sync() {
        const state = this.state;
        this.checked = state === 'visible' || state === 'starting';
        this.gicon = this.checked ? VISIBLE : NOT_VISIBLE;
        const blocker = this._blocker;
        // Greyed out, but still opening the menu, which says why.
        if (blocker)
            this.add_style_pseudo_class('insensitive');
        else
            this.remove_style_pseudo_class('insensitive');
        // Said without stopping anything when Quick Share works.
        const airDrop = this._airDropBlocker;
        const reason = blocker ?? airDrop;
        // TRANSLATORS: why AirDrop can't be used, a sentence, while Quick
        // Share can.
        this._reasonItem.label.text = airDrop
            ? _('Only Quick Share works. %s').format(airDrop.reason())
            : blocker?.reason() ?? '';
        this._link = reason?.help ? `${this._helpUrl}#${reason.help}` : null;
        this._reasonItem.visible = Boolean(reason);
        this._helpItem.visible = Boolean(this._link);
        this._adaptersItem.visible = Boolean(reason?.adapters);
        this._wifiItem.visible = !blocker && this._turnsWifiOff();
        this._reasonSeparator.visible = this._reasonItem.visible || this._wifiItem.visible;
        for (const {item} of this._periodItems)
            item.setSensitive(!blocker && state !== 'stopping');
        // While visible, the period that runs, whoever picked it.
        const running = state === 'visible' && this._daemon.VisibleUntil === 0
            ? 0
            : this._period;
        for (const {period, item} of this._periodItems) {
            item.setOrnament(this.checked && period === running
                ? PopupMenu.Ornament.CHECK
                : PopupMenu.Ornament.NONE);
        }
        this._unaskedItem.visible = state === 'visible' && Boolean(this._daemon.AcceptsWithoutAsking);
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

    /**
     * Whether becoming visible now turns off the Wi-Fi connection that is
     * up: not while the daemon holds the radio, Wi-Fi being off already.
     *
     * @returns {boolean} whether it does
     */
    _turnsWifiOff() {
        return Boolean(this._daemon.TurnsWifiOff) && !this._daemon.Busy;
    }

    _syncSubtitle() {
        switch (this.state) {
        case 'starting':
            this.subtitle = _('Starting...');
            break;
        case 'stopping':
            this.subtitle = _('Stopping...');
            break;
        case 'visible':
            this.subtitle = this._timeLeft();
            break;
        default:
            if (this._blocker)
                this.subtitle = this._blocker.subtitle();
            else if (this._turnsWifiOff())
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
        this._dialog?.close();
        if (this._ticker) {
            GLib.source_remove(this._ticker);
            this._ticker = 0;
        }
        super.destroy();
    }
});

export const VisibilityIndicator = GObject.registerClass(
class VisibilityIndicator extends SystemIndicator {
    _init(daemon, settings, url, openPreferences) {
        super._init();
        this._daemon = daemon;
        this._logo = new AnimatedLogo();
        this.add_child(this._logo);
        const toggle = new VisibilityToggle(daemon, settings, url, openPreferences);
        this.quickSettingsItems.push(toggle);

        // The keyboard shortcuts set in the settings, none by default.
        this._shortcuts = {
            'shortcut-send-clipboard': () => toggle.sendClipboard(),
            'shortcut-visibility': () => toggle.toggleByShortcut(),
        };
        for (const [key, action] of Object.entries(this._shortcuts)) {
            Main.wm.addKeybinding(key, settings, Meta.KeyBindingFlags.NONE,
                Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW, action);
        }

        this._daemon.connectObject(
            'g-properties-changed', () => this._sync(),
            'notify::g-name-owner', () => this._sync(),
            this);
        this._sync();
    }

    _sync() {
        const running = Boolean(this._daemon.g_name_owner);
        const transferring = running && Boolean(this._daemon.Transferring);
        // Shown while looking for devices and sending too, as the card is
        // in use then.
        this.visible = transferring ||
            running && (this._daemon.State === 'visible' || Boolean(this._daemon.Browsing));
        this._logo.animated = transferring;
    }

    destroy() {
        for (const key of Object.keys(this._shortcuts))
            Main.wm.removeKeybinding(key);
        this.quickSettingsItems.forEach(item => item.destroy());
        super.destroy();
    }
});
