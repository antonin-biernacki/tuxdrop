// Notifications for incoming files: a request to accept or decline, then
// the files received, the links shared, or the failure.
//
// Every string in a request comes from the sender. Notifications show plain
// text, without markup, so nothing in it is interpreted.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as MessageTray from 'resource:///org/gnome/shell/ui/messageTray.js';
import {gettext as _, ngettext} from 'resource:///org/gnome/shell/extensions/extension.js';

import {errorMessage} from './daemon.js';
import {LOGO} from './icons.js';
import {RequestDialog} from './requestDialog.js';


/** The longest sender name shown, in characters. */
const NAME_LENGTH = 64;

/** The longest reason or link shown, in characters. */
const TEXT_LENGTH = 300;

/** The most links shown, and opened with Open Links. */
const MAX_LINKS = 5;

/**
 * The most requests waiting for an answer at once; others are declined.
 * A sender can open many connections.
 */
const MAX_WAITING = 3;

/** How long an accepted request is kept for, when nothing more comes. */
const ACCEPTED_FOR_US = 3600 * GLib.USEC_PER_SEC;

const PHOTO_TYPES = new Set([
    'public.jpeg', 'public.heic', 'public.heif', 'public.png', 'public.tiff',
    'public.image', 'public.camera-raw-image', 'com.compuserve.gif',
]);
const VIDEO_TYPES = new Set([
    'public.mpeg-4', 'public.movie', 'public.video', 'com.apple.quicktime-movie',
]);
const PHOTO_EXTENSIONS = /\.(jpe?g|heic|heif|png|tiff?|gif|dng)$/i;
const VIDEO_EXTENSIONS = /\.(mov|mp4|m4v)$/i;

/**
 * A sender's string, made safe to show on one line.
 *
 * @param {string} text from the sender
 * @param {number} length the longest it may be
 * @returns {string} without control characters, and not too long
 */
function clean(text, length = NAME_LENGTH) {
    // Invisible characters can change how the rest shows:
    // "report<U+202E>fdp.exe" shows as "reportexe.pdf".
    const line = text.replace(/\p{Cc}/gu, ' ').replace(/[\p{Cf}\p{Zl}\p{Zp}]/gu, '').trim();
    // By character, not by UTF-16 unit, so that none is cut in two.
    const chars = Array.from(line);
    return chars.length > length ? `${chars.slice(0, length).join('')}...` : line;
}

/**
 * A file name from the sender, made safe to show, and cut in the middle
 * if too long, so that its extension still shows.
 *
 * @param {string} name from the sender
 * @returns {string} the name to show
 */
function cleanName(name) {
    const line = clean(name, Infinity);
    const chars = Array.from(line);
    if (chars.length <= NAME_LENGTH)
        return line;
    const dot = line.lastIndexOf('.');
    const extension = dot > 0 ? Array.from(line.slice(dot)) : [];
    const end = extension.length <= 16 ? extension : [];
    return `${chars.slice(0, NAME_LENGTH - end.length - 3).join('')}...${end.join('')}`;
}

/**
 * Whether a shared link may be opened: only web links. Others, such as
 * `file:` or an application's own scheme, are only shown.
 *
 * @param {string} url from the sender
 * @returns {boolean} whether it is an http or https link
 */
function isWebLink(url) {
    // Lowercase, or null without a scheme.
    const scheme = GLib.Uri.peek_scheme(url);
    return scheme === 'http' || scheme === 'https';
}

/**
 * What a request offers, in a few words: "3 photos", "a link", "report.pdf".
 * The name of a single file always shows. A file counts as a photo or a
 * video by its name, and only if its type, when given, says so too.
 *
 * @param {Array} files name and type of each file, the type possibly empty
 * @param {string[]} urls the links
 * @returns {string} the summary
 */
export function describe(files, urls) {
    if (urls.length > 0)
        return ngettext('a link', '%d links', urls.length).format(urls.length);
    const n = files.length;
    if (n === 1)
        return cleanName(files[0][0]);
    const photo = ([name, type]) => PHOTO_EXTENSIONS.test(name) && (!type || PHOTO_TYPES.has(type));
    const video = ([name, type]) => VIDEO_EXTENSIONS.test(name) && (!type || VIDEO_TYPES.has(type));
    if (files.every(photo))
        return ngettext('%d photo', '%d photos', n).format(n);
    if (files.every(video))
        return ngettext('%d video', '%d videos', n).format(n);
    if (files.every(f => photo(f) || video(f)))
        return _('%d photos and videos').format(n);
    return ngettext('%d file', '%d files', n).format(n);
}

// The last reason given for not using the receive folder. Kept outside the
// notifier, which the lock screen destroys and creates again, so that the
// same reason is said once a session.
let lastFolderProblem = '';

export class Notifier {
    constructor(daemon) {
        this._daemon = daemon;
        // The requests still running, by id: the sender, what it offers,
        // and the notification while it waits for an answer.
        this._requests = new Map();
        this._source = null;
        this._dialog = null;
        this._signals = [
            ['IncomingRequest', (id, sender, model, files, urls) =>
                this._incoming(id, clean(sender), files, urls)],
            // Accepted by the daemon: the user chose not to be asked. Only
            // what was received is said, with the sender's name.
            ['RequestAccepted', (id, sender) => this._requests.set(id,
                {sender: clean(sender), notification: null, since: GLib.get_monotonic_time()})],
            ['RequestWithdrawn', id => this._withdrawn(id)],
            ['TransferDone', (id, paths) => this._done(id, paths)],
            ['UrlsReceived', (id, urls) => this._urls(id, urls)],
            ['TransferFailed', (id, reason) => this._failed(id, reason)],
        ].map(([name, handler]) => daemon.connectSignal(name,
            (proxy, nameOwner, args) => handler(...args)));
        // The daemon checks the receive folder each time it starts, and
        // the proxy reads its properties again then.
        this._properties = daemon.connect('g-properties-changed',
            () => this._checkFolder());
        this._checkFolder();
    }

    _checkFolder() {
        // Unknown while the daemon restarts: nothing changed yet.
        const problem = this._daemon.ReceiveFolderProblem;
        if (problem === null || problem === undefined || problem === lastFolderProblem)
            return;
        lastFolderProblem = problem;
        if (problem) {
            this._notify({
                title: _('Files go to the TuxDrop folder'),
                body: clean(problem, TEXT_LENGTH),
            });
        }
    }

    get source() {
        if (!this._source) {
            this._source = new MessageTray.Source({title: _('TuxDrop'), icon: LOGO});
            this._source.connect('destroy', () => {
                this._source = null;
            });
            Main.messageTray.add(this._source);
        }
        return this._source;
    }

    _notify(params, actions = [], onClick = null) {
        const notification = new MessageTray.Notification({source: this.source, ...params});
        for (const [label, callback] of actions)
            notification.addAction(label, callback);
        if (onClick)
            notification.connect('activated', onClick);
        this.source.addNotification(notification);
        return notification;
    }

    _incoming(id, sender, files, urls) {
        this._forgetOld();
        const waiting = [...this._requests.values()].filter(r => r.notification);
        // Nothing offered, or more requests than anyone sends at once:
        // declined without asking.
        if ((files.length === 0 && urls.length === 0) || waiting.length >= MAX_WAITING ||
            waiting.some(r => r.sender === sender)) {
            this._daemon.AnswerAsync(id, false).catch(() => {});
            return;
        }
        const summary = describe(files, urls);
        // The size the sender announces.
        const size = files.reduce((total, [, , bytes]) => total + Number(bytes), 0);
        const offered = size > 0 ? `${summary} (${GLib.format_size(size)})` : summary;
        const params = {
            title: sender,
            body: _('Wants to send you %s').format(offered),
            // Shows over full-screen windows, but not in Do Not Disturb.
            urgency: MessageTray.Urgency.HIGH,
            resident: true,
        };
        const notification = this._notify(params, [
            [_('Decline'), () => this._answer(id, false)],
            [_('Accept'), () => this._answer(id, true)],
        ], () => this._ask(id, params));
        // Dismissed without an answer: the daemon declines it after 30 s.
        this._requests.set(id, {sender, notification, since: GLib.get_monotonic_time()});
    }

    /**
     * Asks in a dialog, which goes away with the notification.
     *
     * @param {number} id the request
     * @param {object} params its notification's title and body
     */
    _ask(id, {title, body}) {
        const notification = this._requests.get(id)?.notification;
        if (!notification || this._dialog)
            return;
        const dialog = new RequestDialog(title, body, accept => this._answer(id, accept));
        this._dialog = dialog;
        const gone = notification.connect('destroy', () => dialog.close());
        dialog.connect('destroy', () => {
            this._dialog = null;
            if (this._requests.get(id)?.notification === notification)
                notification.disconnect(gone);
        });
        if (!dialog.open())
            dialog.destroy();
    }

    /** Forgets accepted requests whose files or failure never came. */
    _forgetOld() {
        const now = GLib.get_monotonic_time();
        for (const [id, request] of this._requests) {
            if (!request.notification && now - request.since > ACCEPTED_FOR_US)
                this._requests.delete(id);
        }
    }

    async _answer(id, accept) {
        const request = this._requests.get(id);
        request?.notification?.destroy();
        if (request)
            request.notification = null;
        if (!accept)
            this._requests.delete(id);
        try {
            await this._daemon.AnswerAsync(id, accept);
        } catch (e) {
            this._requests.delete(id);
            this._notify({
                title: _('This request is no longer waiting'),
                body: errorMessage(e),
            });
        }
    }

    _withdrawn(id) {
        this._requests.get(id)?.notification?.destroy();
        this._requests.delete(id);
    }

    _done(id, paths) {
        const request = this._requests.get(id);
        this._requests.delete(id);
        // Only files in the receive folder are shown and opened.
        const root = this._daemon.ReceiveFolder;
        if (!root)
            return;
        const folder = Gio.File.new_for_path(root);
        paths = paths.filter(p => Gio.File.new_for_path(p).has_prefix(folder));
        if (paths.length === 0)
            return;
        // Said from the files received, not from what was offered.
        const summary = describe(paths.map(p => [GLib.path_get_basename(p), '']), []);
        const title = request
            ? _('Received from %s').format(request.sender)
            : _('Files received');
        // A click shows the files in their folder; none is opened, even
        // one alone.
        // TRANSLATORS: "2 photos in the Pictures folder"
        this._notify({title, body: _('%s in the %s folder').format(summary, clean(folder.get_basename()))},
            [], () => this._showItems(folder, paths));
    }

    /**
     * Opens the folder with the files selected, through the file manager's
     * D-Bus interface; the folder alone if no file manager answers.
     *
     * @param {Gio.File} folder the receive folder
     * @param {string[]} paths the files in it
     */
    _showItems(folder, paths) {
        const uris = paths.map(p => Gio.File.new_for_path(p).get_uri());
        // Lets the file manager's window come to the front.
        let startupId = '';
        try {
            const app = Gio.AppInfo.get_default_for_type('inode/directory', false);
            if (app)
                startupId = global.create_app_launch_context(0, -1).get_startup_notify_id(app, []) ?? '';
        } catch {
            // Without one, the window may open behind.
        }
        Gio.DBus.session.call('org.freedesktop.FileManager1', '/org/freedesktop/FileManager1',
            'org.freedesktop.FileManager1', 'ShowItems', new GLib.Variant('(ass)', [uris, startupId]),
            null, Gio.DBusCallFlags.NONE, -1, null, (bus, result) => {
                try {
                    bus.call_finish(result);
                } catch {
                    this._launch(folder.get_uri());
                }
            });
    }

    _urls(id, urls) {
        const request = this._requests.get(id);
        this._requests.delete(id);
        const title = request
            ? ngettext('Link from %s', 'Links from %s', urls.length).format(request.sender)
            : ngettext('Link received', 'Links received', urls.length);
        // Only the first ones show, and only those open.
        const shown = urls.slice(0, MAX_LINKS);
        let body = shown.map(u => clean(u, TEXT_LENGTH)).join('\n');
        const more = urls.length - shown.length;
        if (more > 0)
            body += `\n${ngettext('and %d more', 'and %d more', more).format(more)}`;
        // Never opened without the person at the computer, and only web
        // links.
        const web = shown.filter(isWebLink);
        const actions = web.length > 0
            ? [[ngettext('Open Link', 'Open Links', web.length), () => web.forEach(u => this._launch(u))]]
            : [];
        this._notify({title, body}, actions);
    }

    _failed(id, reason) {
        const request = this._requests.get(id);
        request?.notification?.destroy();
        this._requests.delete(id);
        const title = request
            ? _('Receiving from %s failed').format(request.sender)
            : _('Receiving failed');
        this._notify({title, body: clean(reason, TEXT_LENGTH)});
    }

    _launch(uri) {
        try {
            Gio.AppInfo.launch_default_for_uri(uri, global.create_app_launch_context(0, -1));
        } catch (e) {
            Main.notifyError(_('TuxDrop cannot open %s').format(clean(uri, TEXT_LENGTH)), e.message);
        }
    }

    destroy() {
        for (const id of this._signals)
            this._daemon.disconnectSignal(id);
        this._signals = [];
        this._daemon.disconnect(this._properties);
        this._requests.clear();
        this._source?.destroy();
        this._source = null;
    }
}
