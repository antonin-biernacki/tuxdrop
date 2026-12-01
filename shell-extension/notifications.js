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


/** The longest sender name shown, in characters. */
const NAME_LENGTH = 64;

/** The longest reason or link shown, in characters. */
const TEXT_LENGTH = 300;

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
    const line = text.replace(/\p{Cc}/gu, ' ').trim();
    return line.length > length ? `${line.slice(0, length)}...` : line;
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
 *
 * @param {Array} files name, type and size of each file
 * @param {string[]} urls the links
 * @returns {string} the summary
 */
export function describe(files, urls) {
    if (urls.length > 0)
        return ngettext('a link', '%d links', urls.length).format(urls.length);
    const n = files.length;
    const photo = ([name, type]) => PHOTO_TYPES.has(type) || PHOTO_EXTENSIONS.test(name);
    const video = ([name, type]) => VIDEO_TYPES.has(type) || VIDEO_EXTENSIONS.test(name);
    if (files.every(photo))
        return ngettext('%d photo', '%d photos', n).format(n);
    if (files.every(video))
        return ngettext('%d video', '%d videos', n).format(n);
    if (files.every(f => photo(f) || video(f)))
        return _('%d photos and videos').format(n);
    if (n === 1)
        return clean(files[0][0]);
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
        this._signals = [
            ['IncomingRequest', (id, sender, model, files, urls, thumbnail) =>
                this._incoming(id, clean(sender), files, urls, thumbnail)],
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

    _incoming(id, sender, files, urls, thumbnail) {
        const summary = describe(files, urls);
        const params = {
            title: sender,
            body: _('Wants to send you %s').format(summary),
            urgency: MessageTray.Urgency.CRITICAL,
            resident: true,
        };
        if (thumbnail.length > 0)
            params.gicon = Gio.BytesIcon.new(new GLib.Bytes(thumbnail));
        const notification = this._notify(params, [
            [_('Decline'), () => this._answer(id, false)],
            [_('Accept'), () => this._answer(id, true)],
        ]);
        // Dismissed without an answer: the daemon declines it after 30 s.
        this._requests.set(id, {sender, summary, notification});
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
        if (paths.length === 0)
            return;
        const files = paths.map(p => Gio.File.new_for_path(p));
        const folder = files[0].get_parent();
        const summary = request?.summary ?? describe(paths.map(p => [GLib.path_get_basename(p), '']), []);
        const title = request
            ? _('Received from %s').format(request.sender)
            : _('Files received');
        // One file opens itself, several their folder.
        const open = files.length === 1 ? files[0] : folder;
        const actions = files.length === 1
            ? [[_('Open Folder'), () => this._open(folder)]]
            : [];
        // TRANSLATORS: "2 photos in the Pictures folder"
        this._notify({title, body: _('%s in the %s folder').format(summary, folder.get_basename())},
            actions, () => this._open(open));
    }

    _urls(id, urls) {
        const request = this._requests.get(id);
        this._requests.delete(id);
        const title = request
            ? ngettext('Link from %s', 'Links from %s', urls.length).format(request.sender)
            : ngettext('Link received', 'Links received', urls.length);
        const body = urls.map(u => clean(u, TEXT_LENGTH)).join('\n');
        // Never opened without the person at the computer, and only web
        // links.
        const web = urls.filter(isWebLink);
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

    _open(file) {
        this._launch(file.get_uri());
    }

    _launch(uri) {
        try {
            Gio.AppInfo.launch_default_for_uri(uri, global.create_app_launch_context(0, -1));
        } catch (e) {
            Main.notifyError(_('TuxDrop cannot open %s').format(uri), e.message);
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
