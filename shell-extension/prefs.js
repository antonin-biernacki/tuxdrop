// The settings window: the extension's preferences, opened from the Quick
// Settings menu and from the Extensions app.
//
// It writes GSettings. The daemon checks every value again when it reads
// it: the checks here only tell the user at once.

import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';

import {ExtensionPreferences, gettext as _} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import {COMPATIBLE_ADAPTERS, blockers} from './compat.js';
import {DAEMON, DBUS_NAME, DOWNLOAD_DIR, VERSION} from './config.js';
import {connect, start} from './daemon.js';
import {LOGO} from './icons.js';
import {shortcutsGroup} from './shortcuts.js';

Gio._promisify(Gio.DBusConnection.prototype, 'call');
Gio._promisify(Gtk.FileDialog.prototype, 'select_folder');
Gio._promisify(Gio.Subprocess.prototype, 'communicate_utf8_async');
Gio._promisify(Gio.Subprocess.prototype, 'wait_check_async');

/** owly's project page. */
const OWLY_URL = 'https://github.com/t4t5/owly';

/**
 * owly's version, from its command: owlyd doesn't say it on D-Bus.
 *
 * @returns {Promise<string>} for example "0.4.3", or "unknown"
 */
async function owlyVersion() {
    try {
        const proc = Gio.Subprocess.new(['owly', '--version'],
            Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE);
        const [out] = await proc.communicate_utf8_async(null, null);
        const version = out?.trim().replace(/^owly\s+/, '');
        if (proc.get_successful() && version)
            return version;
    } catch (e) {
        console.debug(`no owly version: ${e.message}`);
    }
    return 'unknown';
}

/**
 * Where TuxDrop's three user services stand, for the debug information:
 * a service that fails to start, as when the system refuses its sandbox,
 * shows there and nowhere else.
 *
 * @returns {Promise<string>} for example "tuxdrop-daemon active,
 *   tuxdrop-prepare failed (exit-code, status 226)", or "unknown"
 */
async function servicesState() {
    const units = ['tuxdrop-daemon', 'tuxdrop-dbus-proxy', 'tuxdrop-prepare'];
    try {
        const proc = Gio.Subprocess.new(
            ['systemctl', '--user', 'show', '--property=Id,ActiveState,Result,ExecMainStatus',
                ...units.map(u => `${u}.service`)],
            Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE);
        const [out] = await proc.communicate_utf8_async(null, null);
        if (!proc.get_successful() || !out)
            return 'unknown';
        // One block of KEY=value lines per unit, separated by a blank line.
        return out.trim().split('\n\n').map(block => {
            const p = Object.fromEntries(block.split('\n').map(l => l.split(/=(.*)/s).slice(0, 2)));
            const name = (p.Id ?? '?').replace(/\.service$/, '');
            if (p.ActiveState !== 'failed')
                return `${name} ${p.ActiveState ?? '?'}`;
            const status = p.ExecMainStatus && p.ExecMainStatus !== '0'
                ? `, status ${p.ExecMainStatus}`
                : '';
            return `${name} failed (${p.Result ?? '?'}${status})`;
        }).join(', ');
    } catch (e) {
        console.debug(`no services state: ${e.message}`);
    }
    return 'unknown';
}

/** ufw's settings, which say whether it is on, readable by anyone. */
const UFW_CONF = '/etc/ufw/ufw.conf';

/**
 * Whether ufw, the firewall Ubuntu ships, is on. Its rules can only be
 * read as root, so whether it lets devices in is unknown: owly reads
 * the same file.
 *
 * @returns {boolean} whether it is on
 */
function ufwOn() {
    try {
        const [, bytes] = GLib.file_get_contents(UFW_CONF);
        return new TextDecoder().decode(bytes).split('\n').some(l => l.trim() === 'ENABLED=yes');
    } catch {
        return false;
    }
}

/** The rule that lets nearby devices reach the receiver: TCP 8771 on awdl0. */
const UFW_RULE = 'sudo ufw allow in on awdl0 from fe80::/10 to any port 8771 proto tcp';

/** The same for Quick Share: TCP 8772 on the network the computer is on. */
const UFW_RULE_QUICK_SHARE = 'sudo ufw allow 8772/tcp';

/**
 * GNOME Shell's version, from GNOME Shell itself: the preferences run in
 * the Extensions app.
 *
 * @returns {Promise<string>} for example "51.1", or "unknown"
 */
async function shellVersion() {
    try {
        const reply = await Gio.DBus.session.call(
            'org.gnome.Shell', '/org/gnome/Shell',
            'org.freedesktop.DBus.Properties', 'Get',
            new GLib.Variant('(ss)', ['org.gnome.Shell', 'ShellVersion']),
            new GLib.VariantType('(v)'), Gio.DBusCallFlags.NONE, -1, null);
        const [version] = reply.recursiveUnpack();
        if (version)
            return version;
    } catch (e) {
        console.debug(`no GNOME Shell version: ${e.message}`);
    }
    return 'unknown';
}

/**
 * The kernel's version, which matters for Wi-Fi drivers.
 *
 * @returns {string} for example "7.3.4-300.fc45.x86_64"
 */
function kernelVersion() {
    try {
        const [, bytes] = GLib.file_get_contents('/proc/sys/kernel/osrelease');
        return new TextDecoder().decode(bytes).trim();
    } catch {
        return 'unknown';
    }
}

/** The name nearby devices show, at most one mDNS label. */
const NAME_MAX_BYTES = 63;

/**
 * What is wrong with a display name, as the daemon checks it.
 *
 * @param {string} name the name typed, trimmed
 * @returns {?string} one sentence, or null when the name is fine
 */
function nameProblem(name) {
    if (/\p{Cc}/u.test(name))
        return _('The name cannot contain line breaks or tabs.');
    if (/[\p{Cf}\p{Zl}\p{Zp}]/u.test(name))
        return _('The name cannot contain invisible characters.');
    const bytes = new TextEncoder().encode(name).length;
    if (bytes > NAME_MAX_BYTES) {
        // TRANSLATORS: accented letters take 2 bytes, emoji 4.
        return _('The name is too long (%d bytes, at most %d). Accented letters count twice.')
            .format(bytes, NAME_MAX_BYTES);
    }
    return null;
}

/**
 * What is wrong with a receive folder, before the daemon checks it again,
 * with links resolved.
 *
 * @param {string} path the folder picked
 * @returns {?string} what is wrong, to follow the path, or null
 */
function folderProblem(path) {
    const home = GLib.get_home_dir();
    if (path !== home && !path.startsWith(`${home}/`))
        return _('is not in the home folder');
    const parts = path.slice(home.length).split('/').filter(p => p);
    if (parts.length === 0)
        return _('is the home folder itself');
    if (parts.some(p => p.startsWith('.')))
        return _('is in a hidden folder');
    return null;
}

/**
 * The user's Downloads folder, whose name depends on the language.
 *
 * @returns {string} its path
 */
function downloadsFolder() {
    return GLib.get_user_special_dir(GLib.UserDirectory.DIRECTORY_DOWNLOAD) ??
        GLib.build_filenamev([GLib.get_home_dir(), 'Downloads']);
}

/**
 * A path as the user reads it, with `~` for the home folder.
 *
 * @param {string} path an absolute path
 * @returns {string} the path to show
 */
function shortPath(path) {
    const home = GLib.get_home_dir();
    return path === home || path.startsWith(`${home}/`)
        ? `~${path.slice(home.length)}`
        : path;
}

/**
 * GNOME's device name, else the host name: the name used when none is set.
 *
 * @returns {Promise<string>} the name
 */
async function deviceName() {
    try {
        const reply = await Gio.DBus.system.call(
            'org.freedesktop.hostname1', '/org/freedesktop/hostname1',
            'org.freedesktop.DBus.Properties', 'Get',
            new GLib.Variant('(ss)', ['org.freedesktop.hostname1', 'PrettyHostname']),
            new GLib.VariantType('(v)'), Gio.DBusCallFlags.NONE, -1, null);
        const [value] = reply.recursiveUnpack();
        if (value)
            return value;
    } catch (e) {
        console.debug(`no device name: ${e.message}`);
    }
    return GLib.get_host_name();
}

export default class TuxDropPreferences extends ExtensionPreferences {
    async fillPreferencesWindow(window) {
        this._window = window;
        this._settings = this.getSettings(DBUS_NAME);
        this._signals = [];
        window.set_default_size(600, 720);

        const general = new Adw.PreferencesPage({
            title: _('General'),
            icon_name: 'preferences-system-symbolic',
        });
        general.add(this._nameGroup());
        general.add(this._protocolsGroup());
        general.add(this._folderGroup());
        general.add(this._firewallGroup());
        general.add(this._sandboxGroup());
        general.add(shortcutsGroup(window, this._settings, (...args) => this._follow(...args)));
        window.add(general);
        const notifications = new Adw.PreferencesPage({
            title: _('Notifications'),
            icon_name: 'preferences-system-notifications-symbolic',
        });
        notifications.add(this._warningsGroup());
        notifications.add(this._receivingGroup());
        window.add(notifications);
        const card = new Adw.PreferencesPage({
            title: _('Wi-Fi Card'),
            icon_name: 'network-wireless-symbolic',
        });
        card.add(this._cardGroup());
        window.add(card);
        window.add(this._aboutPage());

        // Created after the window is filled, so that it shows at once.
        this._cancellable = new Gio.Cancellable();
        // Preferences have no connectObject(): disconnect by hand.
        window.connect('close-request', () => {
            this._cancellable.cancel();
            for (const [object, id] of this._signals)
                object.disconnect(id);
            this._signals = [];
            this._bookmarksMonitor?.cancel();
            this._firewallMonitor?.cancel();
            if (this._bookmarksTimeout)
                GLib.source_remove(this._bookmarksTimeout);
            this._bookmarksTimeout = 0;
            return false;
        });
        this._deviceName = await deviceName();
        this._syncName();
        try {
            this._daemon = await connect(this._cancellable);
        } catch (e) {
            if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                console.error(`cannot reach the daemon: ${e.message}`);
            return;
        }
        this._follow(this._daemon, 'g-properties-changed', () => this._syncDaemon());
        this._follow(this._daemon, 'notify::g-name-owner', () => this._syncDaemon());
        this._syncDaemon();
        start(this._cancellable).catch(e => {
            if (!e.matches?.(Gio.IOErrorEnum, Gio.IOErrorEnum.CANCELLED))
                console.error(`cannot start the daemon: ${e.message}`);
        });
    }

    _nameGroup() {
        const group = new Adw.PreferencesGroup({
            title: _('Name'),
            description: _('The name nearby devices show.'),
        });

        this._nameRow = new Adw.EntryRow({
            title: _('Name'),
            show_apply_button: true,
        });
        this._nameReset = this._resetButton(_('Reset to the Device Name'),
            () => this._settings.set_string('display-name', ''));
        this._nameRow.add_suffix(this._nameReset);
        this._nameRow.connect('changed', () => this._checkName());
        this._nameRow.connect('apply', () => this._applyName());
        group.add(this._nameRow);
        // Below the row, not in the list: why the name can't be used.
        this._nameHint = new Gtk.Label({
            xalign: 0,
            wrap: true,
            margin_top: 6,
            visible: false,
        });
        this._nameHint.add_css_class('caption');
        group.add(this._nameHint);
        this._follow(this._settings, 'changed::display-name', () => this._syncName());
        this._syncName();
        return group;
    }

    _protocolsGroup() {
        const group = new Adw.PreferencesGroup({
            title: _('Devices'),
            description: _('What TuxDrop receives from and sends to.'),
        });
        const airDrop = new Adw.SwitchRow({
            title: _('AirDrop'),
            subtitle: _('iPhone, iPad and Mac, nearby'),
        });
        this._settings.bind('airdrop', airDrop, 'active', Gio.SettingsBindFlags.DEFAULT);
        group.add(airDrop);
        this._quickShareRow = new Adw.SwitchRow({title: _('Quick Share')});
        this._settings.bind('quick-share', this._quickShareRow, 'active', Gio.SettingsBindFlags.DEFAULT);
        group.add(this._quickShareRow);
        this._syncQuickShare();
        return group;
    }

    _syncQuickShare() {
        this._quickShareRow.subtitle = this._daemon?.QuickShare === 'missing'
            ? _('Needs rquickshare-service, which is not installed')
            : _('Android devices and others, on the same network');
        if (this._firewallQuickShare)
            this._firewallQuickShare.visible = this._daemon?.QuickShare === 'ready';
    }

    _folderGroup() {
        const group = new Adw.PreferencesGroup({
            title: _('Receive Folder'),
            description: _('Where received files go. A new folder is used once TuxDrop is no longer visible, searching or sending.'),
        });

        this._folderRow = new Adw.ActionRow({title: _('Folder')});
        this._folderRow.add_css_class('property');
        this._folderWarning = new Gtk.Image({
            icon_name: 'dialog-warning-symbolic',
            valign: Gtk.Align.CENTER,
            visible: false,
        });
        this._folderWarning.add_css_class('warning');
        this._folderRow.add_suffix(this._folderWarning);
        this._folderReset = this._resetButton(_('Reset to the Default Folder'),
            () => this._settings.set_string('receive-folder', ''));
        this._folderRow.add_suffix(this._folderReset);
        const choose = new Gtk.Button({
            icon_name: 'folder-open-symbolic',
            tooltip_text: _('Choose a Folder'),
            valign: Gtk.Align.CENTER,
        });
        choose.add_css_class('flat');
        choose.connect('clicked', () => this._chooseFolder());
        this._folderRow.add_suffix(choose);
        this._folderRow.activatable_widget = choose;
        group.add(this._folderRow);
        // Below the row: a new folder waits for the daemon to be idle.
        this._folderHint = new Gtk.Label({
            label: _('Used once TuxDrop is no longer visible, searching or sending.'),
            xalign: 0,
            wrap: true,
            margin_top: 6,
            visible: false,
        });
        this._folderHint.add_css_class('caption');
        this._folderHint.add_css_class('dim-label');
        group.add(this._folderHint);

        const bookmark = new Adw.SwitchRow({
            title: _('Show in the Files Sidebar'),
        });
        this._bookmarkRow = bookmark;
        this._settings.bind('sidebar-bookmark', bookmark, 'active', Gio.SettingsBindFlags.DEFAULT);
        group.add(bookmark);
        // The daemon can't write the bookmarks: its program does, outside
        // its sandbox.
        this._follow(this._settings, 'changed::sidebar-bookmark', () => this._updateBookmark());
        // A bookmark removed in Files turns the switch off: checked now,
        // and when the bookmarks change while the window is open.
        const bookmarks = Gio.File.new_for_path(
            GLib.build_filenamev([GLib.get_user_config_dir(), 'gtk-3.0', 'bookmarks']));
        try {
            this._bookmarksMonitor = bookmarks.monitor_file(Gio.FileMonitorFlags.WATCH_MOVES, null);
            this._follow(this._bookmarksMonitor, 'changed', () => this._bookmarksChanged());
        } catch (e) {
            console.debug(`not following the bookmarks: ${e.message}`);
        }
        this._updateBookmark();

        this._follow(this._settings, 'changed::receive-folder', () => this._syncFolder());
        this._syncFolder();
        return group;
    }

    _firewallGroup() {
        // ufw can only be known to be on, not whether it lets devices
        // in: a hint, not a blocker. Shown while it is on.
        this._firewallWarning = new Adw.PreferencesGroup({
            title: _('Firewall'),
            visible: false,
        });
        const addRow = (title, subtitle, rule) => {
            const row = new Adw.ActionRow({title, subtitle});
            const copy = new Gtk.Button({
                icon_name: 'edit-copy-symbolic',
                tooltip_text: _('Copy the Command'),
                valign: Gtk.Align.CENTER,
            });
            copy.add_css_class('flat');
            copy.connect('clicked', () => {
                this._window.get_clipboard().set(rule);
                this._toast(_('Command copied'));
            });
            row.add_suffix(copy);
            row.activatable_widget = copy;
            this._firewallWarning.add(row);
            return row;
        };
        addRow(_('ufw Is On'),
            _('Unless it lets nearby devices in on TCP port 8771, they do not see this computer. Copy the command that allows it, and run it in a terminal.'),
            UFW_RULE);
        this._firewallQuickShare = addRow(_('ufw and Quick Share'),
            _('Android devices connect to TCP port 8772. Copy the command that allows it, and run it in a terminal.'),
            UFW_RULE_QUICK_SHARE);
        this._firewallQuickShare.visible = false;

        // ufw rewrites its settings when turned on or off.
        try {
            this._firewallMonitor = Gio.File.new_for_path(UFW_CONF)
                .monitor_file(Gio.FileMonitorFlags.WATCH_MOVES, null);
            this._follow(this._firewallMonitor, 'changed', () => this._syncFirewall());
        } catch (e) {
            console.debug(`not following ufw: ${e.message}`);
        }
        this._syncFirewall();
        return this._firewallWarning;
    }

    _syncFirewall() {
        this._firewallWarning.visible = ufwOn();
    }

    _sandboxGroup() {
        // Shown only where the system refuses the user namespaces the full
        // sandbox needs: see docs/security-model.md.
        this._sandboxWarning = new Adw.PreferencesGroup({
            title: _('Security'),
            visible: false,
        });
        const row = new Adw.ActionRow({
            title: _('Reduced Sandbox'),
            subtitle: _('This system does not let TuxDrop hide your other files from its service.'),
            activatable: true,
        });
        row.add_suffix(new Gtk.Image({icon_name: 'adw-external-link-symbolic'}));
        row.connect('activated', () =>
            this._openUri(`${this.metadata.url}/blob/main/docs/security-model.md#reduced-sandbox`));
        this._sandboxWarning.add(row);
        return this._sandboxWarning;
    }

    _syncSandbox() {
        const running = Boolean(this._daemon?.g_name_owner);
        this._sandboxWarning.visible = running && this._daemon.Sandbox === 'reduced';
    }

    _follow(object, signal, callback) {
        this._signals.push([object, object.connect(signal, callback)]);
    }

    _bookmarksChanged() {
        // Files writes the file in several events: check once they are done.
        if (this._bookmarksTimeout)
            GLib.source_remove(this._bookmarksTimeout);
        this._bookmarksTimeout = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 500, () => {
            this._bookmarksTimeout = 0;
            this._updateBookmark();
            return GLib.SOURCE_REMOVE;
        });
    }

    async _updateBookmark() {
        // Written to dconf first, for the program to read it.
        Gio.Settings.sync();
        try {
            const proc = Gio.Subprocess.new([DAEMON, '--bookmark'], Gio.SubprocessFlags.NONE);
            await proc.wait_check_async(null);
        } catch (e) {
            this._toast(_('The sidebar could not be updated: %s').format(e.message));
        }
    }

    _resetButton(tooltip, reset) {
        const button = new Gtk.Button({
            icon_name: 'edit-undo-symbolic',
            tooltip_text: tooltip,
            valign: Gtk.Align.CENTER,
        });
        button.add_css_class('flat');
        button.connect('clicked', reset);
        return button;
    }

    /** Says at once, below the row, whether the name typed can be used. */
    _checkName() {
        const name = this._nameRow.text.trim();
        const problem = nameProblem(name);
        if (problem)
            this._nameRow.add_css_class('error');
        else
            this._nameRow.remove_css_class('error');
        let hint = problem;
        if (!problem && !name && this._deviceName)
            hint = _('Without a name, nearby devices show the device name, %s.').format(this._deviceName);
        this._nameHint.label = hint ?? '';
        this._nameHint.visible = Boolean(hint);
        if (problem) {
            this._nameHint.add_css_class('error');
            this._nameHint.remove_css_class('dim-label');
        } else {
            this._nameHint.remove_css_class('error');
            this._nameHint.add_css_class('dim-label');
        }
    }

    _applyName() {
        const name = this._nameRow.text.trim();
        if (nameProblem(name))
            return;
        // The device's own name is not set: it follows a rename in GNOME.
        this._settings.set_string('display-name', name === this._deviceName ? '' : name);
        // An unchanged value doesn't emit `changed`.
        this._syncName();
    }

    _syncName() {
        const set = this._settings.get_string('display-name');
        const shown = set || this._deviceName || '';
        // Setting the text shows the apply button again: only when it
        // really differs, as when the name was reset.
        if (this._nameRow.text.trim() !== shown)
            this._nameRow.text = shown;
        this._nameReset.visible = set !== '';
        this._checkName();
    }

    async _chooseFolder() {
        const dialog = new Gtk.FileDialog({
            title: _('Receive Folder'),
            modal: true,
            initial_folder: Gio.File.new_for_path(this._folder()),
        });
        let file;
        try {
            file = await dialog.select_folder(this._window, null);
        } catch (e) {
            if (!e.matches?.(Gtk.DialogError, Gtk.DialogError.DISMISSED))
                this._toast(e.message);
            return;
        }
        const path = file?.get_path();
        if (!path) {
            this._toast(_('Choose a folder on this computer.'));
            return;
        }
        const problem = folderProblem(path);
        if (problem) {
            // TRANSLATORS: "~/.config is in a hidden folder."
            this._toast(_('%s %s.').format(shortPath(path), problem));
            return;
        }
        const isDefault = path === this._defaultFolder();
        this._settings.set_string('receive-folder', isDefault ? '' : path);
    }

    /**
     * Where files go without a folder set, or when it can't be used.
     *
     * @returns {string} its path
     */
    _defaultFolder() {
        // The daemon also checks where links lead.
        const {ReceiveFolder, ReceiveFolderSetting, ReceiveFolderProblem} = this._daemon ?? {};
        if (ReceiveFolder && (ReceiveFolderSetting === '' || ReceiveFolderProblem))
            return ReceiveFolder;
        const downloads = downloadsFolder();
        if (!folderProblem(downloads))
            return downloads;
        return GLib.build_filenamev([GLib.get_home_dir(), DOWNLOAD_DIR]);
    }

    /**
     * The receive folder as set.
     *
     * @returns {string} its path
     */
    _folder() {
        return this._settings.get_string('receive-folder') || this._defaultFolder();
    }

    _syncFolder() {
        this._folderRow.subtitle = GLib.markup_escape_text(shortPath(this._folder()), -1);
        this._folderReset.visible = this._settings.get_string('receive-folder') !== '';
        // Files has its own place for the Downloads folder.
        this._bookmarkRow.visible = this._folder() !== downloadsFolder();
        // The daemon's word on it, which comes after it restarts.
        const running = Boolean(this._daemon?.g_name_owner);
        // Only once the daemon is busy, sending included: idle, it
        // restarts in 2 s.
        const busy = running && Boolean(this._daemon.Busy);
        this._folderHint.visible = busy &&
            this._settings.get_string('receive-folder') !== this._daemon.ReceiveFolderSetting;
        const problem = running && !this._folderHint.visible
            ? this._daemon.ReceiveFolderProblem
            : '';
        this._folderWarning.visible = Boolean(problem);
        this._folderWarning.tooltip_text = problem
            ? `${problem} ${_('Files go to %s instead.').format(shortPath(this._defaultFolder()))}`
            : '';
    }

    _aboutPage() {
        const url = this.metadata.url;
        const page = new Adw.PreferencesPage({
            title: _('About'),
            icon_name: 'help-about-symbolic',
        });

        const header = new Adw.PreferencesGroup();
        const box = new Gtk.Box({
            orientation: Gtk.Orientation.VERTICAL,
            spacing: 6,
            margin_bottom: 12,
        });
        box.append(new Gtk.Image({gicon: LOGO, pixel_size: 96}));
        const name = new Gtk.Label({label: 'TuxDrop'});
        name.add_css_class('title-1');
        box.append(name);
        const version = new Gtk.Label({label: VERSION});
        version.add_css_class('dim-label');
        box.append(version);
        const description = new Gtk.Label({
            label: _('Send and receive files with Apple devices, on top of owly.'),
            wrap: true,
            justify: Gtk.Justification.CENTER,
        });
        box.append(description);
        header.add(box);
        page.add(header);

        const project = new Adw.PreferencesGroup();
        project.add(this._linkRow(_('Source Code on GitHub'), url));
        project.add(this._linkRow(_('Report an Issue'),
            `${url}/issues/new?template=bug_report.yml`));
        const debug = new Adw.ActionRow({
            title: _('Debug Information'),
            subtitle: _('Versions and Wi-Fi card, to paste in an issue. Nothing personal.'),
        });
        const copy = new Gtk.Button({
            icon_name: 'edit-copy-symbolic',
            tooltip_text: _('Copy'),
            valign: Gtk.Align.CENTER,
        });
        copy.add_css_class('flat');
        copy.connect('clicked', () => this._copyDebugInfo());
        debug.add_suffix(copy);
        debug.activatable_widget = copy;
        project.add(debug);
        page.add(project);

        const credits = new Adw.PreferencesGroup({title: _('Credits')});
        credits.add(this._linkRow(_('Based on owly'), OWLY_URL));
        credits.add(this._linkRow(_('Contributors'), `${url}/graphs/contributors`));
        credits.add(this._linkRow(_('MIT License'), `${url}/blob/main/LICENSE`));
        page.add(credits);
        return page;
    }

    _linkRow(title, uri) {
        const row = new Adw.ActionRow({title, activatable: true});
        row.add_suffix(new Gtk.Image({icon_name: 'adw-external-link-symbolic'}));
        row.connect('activated', () => this._openUri(uri));
        return row;
    }

    async _copyDebugInfo() {
        const text = await this._debugInfo();
        this._window.get_clipboard().set(text);
        this._toast(_('Debug information copied'));
    }

    /**
     * What a bug report needs, to copy into it. Nothing personal: no device
     * name, host name or path.
     *
     * @returns {Promise<string>} one line per item
     */
    async _debugInfo() {
        const running = Boolean(this._daemon?.g_name_owner);
        const card = running
            ? this._daemon.get_cached_property('Card')?.recursiveUnpack() ?? {}
            : {};
        const cardLine = card.driver
            ? [
                card.driver,
                card.device && `(${card.device})`,
                card.status,
                card.mode,
                card.channel && `channel ${card.channel}`,
            ].filter(p => p).join(', ')
            : running ? 'none reported' : 'unknown (daemon not running)';
        const daemonLine = running
            ? `${this._daemon.Version ?? '?'}, ${this._daemon.State ?? '?'}, ` +
              `compatibility ${this._daemon.Compatibility ?? '?'}, ` +
              `sandbox ${this._daemon.Sandbox ?? '?'}`
            : 'not running';
        // In English, whatever the language: it goes into an issue.
        return [
            `TuxDrop extension: ${VERSION}`,
            `TuxDrop daemon: ${daemonLine}`,
            `owly: ${await owlyVersion()}`,
            `GNOME Shell: ${await shellVersion()}`,
            `Distribution: ${GLib.get_os_info('PRETTY_NAME') ?? 'unknown'}`,
            `Kernel: ${kernelVersion()}`,
            `Wi-Fi card: ${cardLine}`,
            `Services: ${await servicesState()}`,
        ].join('\n');
    }

    _cardGroup() {
        const group = new Adw.PreferencesGroup({
            description: _('The card owly uses. It is set in /etc/owly/radio.toml, with the station setting.'),
        });
        const row = title => {
            const r = new Adw.ActionRow({title, subtitle_selectable: true});
            r.add_css_class('property');
            group.add(r);
            return r;
        };
        this._stateRow = row(_('State'));
        this._interfaceRow = row(_('Card'));
        this._testedRow = row(_('Tested with owly'));
        this._modeRow = row(_('Mode'));
        this._channelRow = row(_('Channel'));
        this._channelsRow = row(_('AirDrop Channels'));

        group.add(this._linkRow(_('Compatible Adapters'), COMPATIBLE_ADAPTERS));

        this._syncCard();
        return group;
    }

    _syncCard() {
        const running = Boolean(this._daemon?.g_name_owner);
        const word = running ? this._daemon.AirDrop ?? this._daemon.Compatibility : 'not-running';
        const blocker = blockers(_)[word];
        this._stateRow.subtitle = word === 'off'
            ? _('AirDrop is turned off')
            : GLib.markup_escape_text(blocker?.reason() ?? _('Ready'), -1);

        const card = running
            ? this._daemon.get_cached_property('Card')?.recursiveUnpack() ?? {}
            : {};
        const show = (r, text) => {
            r.visible = Boolean(text);
            r.subtitle = text ? GLib.markup_escape_text(text, -1) : '';
        };
        let name = card.interface ?? '';
        const details = [card.driver, card.device && `(${card.device})`].filter(d => d);
        if (name && details.length)
            name = `${name}, ${details.join(' ')}`;
        show(this._interfaceRow, name);
        show(this._testedRow, card.status && (card.status === 'tested' ? _('Yes') : _('No')));
        const modes = {
            'shared': _('Shared: Wi-Fi stays connected'),
            'exclusive': _('Exclusive: Wi-Fi on this card turns off while TuxDrop is visible'),
            'active-monitor': _('Exclusive: Wi-Fi on this card turns off while TuxDrop is visible'),
            'concurrent': _('Concurrent: Wi-Fi stays connected, TuxDrop uses a channel of its own'),
        };
        show(this._modeRow, card.mode && (modes[card.mode] ?? card.mode));
        show(this._channelRow, card.channel ? String(card.channel) : '');
        show(this._channelsRow, card.channels?.join(', ') ?? '');
    }

    _receivingGroup() {
        const group = new Adw.PreferencesGroup({title: _('Receiving')});
        const ask = new Adw.SwitchRow({
            title: _('Ask Before Receiving'),
            subtitle: _('When off, files are accepted without asking, only while visible for 10 minutes'),
            active: this._settings.get_boolean('ask-before-receiving'),
        });
        // Turning it off asks first; the switch follows the setting, which
        // `gsettings set` can change too.
        this._follow(this._settings, 'changed::ask-before-receiving', () => {
            ask.active = this._settings.get_boolean('ask-before-receiving');
        });
        ask.connect('notify::active', () => {
            const set = this._settings.get_boolean('ask-before-receiving');
            if (ask.active === set)
                return;
            if (ask.active) {
                this._settings.set_boolean('ask-before-receiving', true);
                return;
            }
            ask.active = true;
            this._confirmUnasked();
        });
        group.add(ask);
        return group;
    }

    _confirmUnasked() {
        const dialog = new Adw.AlertDialog({
            heading: _('Receive Without Asking?'),
            body: _('While TuxDrop is visible for 10 minutes or less, any device nearby can send you files without you accepting them.'),
            close_response: 'cancel',
            default_response: 'cancel',
        });
        dialog.add_response('cancel', _('Cancel'));
        dialog.add_response('stop', _('Stop Asking'));
        dialog.set_response_appearance('stop', Adw.ResponseAppearance.DESTRUCTIVE);
        dialog.connect('response', (d, response) => {
            if (response === 'stop')
                this._settings.set_boolean('ask-before-receiving', false);
        });
        dialog.present(this._window);
    }

    _warningsGroup() {
        const group = new Adw.PreferencesGroup({
            title: _('Warnings'),
            description: _('Turn a warning back on after choosing not to be asked again.'),
        });
        const wifi = new Adw.SwitchRow({
            title: _('Warn Before Turning Off Wi-Fi'),
            subtitle: _('When becoming visible turns off the Wi-Fi connection that is up'),
        });
        this._settings.bind('warn-wifi-off', wifi, 'active', Gio.SettingsBindFlags.DEFAULT);
        group.add(wifi);
        return group;
    }

    _syncDaemon() {
        this._syncCard();
        this._syncQuickShare();
        this._syncFolder();
        this._syncSandbox();
    }

    _openUri(uri) {
        new Gtk.UriLauncher({uri}).launch(this._window, null, (launcher, result) => {
            try {
                launcher.launch_finish(result);
            } catch (e) {
                this._toast(e.message);
            }
        });
    }

    _toast(text) {
        this._window.add_toast(new Adw.Toast({title: GLib.markup_escape_text(text, -1), timeout: 5}));
    }
}
