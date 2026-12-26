// The session daemon's D-Bus API, as the extension and its preferences use
// it.
//
// The proxy is created at once, daemon or not, and follows it as it comes and
// goes. `start` starts it by D-Bus activation.

import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

import {DBUS_NAME} from './config.js';

const OBJECT_PATH = `/${DBUS_NAME.replaceAll('.', '/')}`;
const INTERFACE = `${DBUS_NAME}.Daemon1`;

const DaemonXml = `
<node>
  <interface name="${INTERFACE}">
    <method name="SetVisible">
      <arg type="u" name="seconds" direction="in"/>
    </method>
    <method name="Stop"/>
    <method name="Answer">
      <arg type="t" name="id" direction="in"/>
      <arg type="b" name="accept" direction="in"/>
    </method>
    <signal name="IncomingRequest">
      <arg type="t" name="id"/>
      <arg type="s" name="sender"/>
      <arg type="s" name="model"/>
      <arg type="a(sst)" name="files"/>
      <arg type="as" name="urls"/>
      <arg type="ay" name="thumbnail"/>
    </signal>
    <signal name="RequestAccepted">
      <arg type="t" name="id"/>
      <arg type="s" name="sender"/>
      <arg type="s" name="model"/>
      <arg type="a(sst)" name="files"/>
      <arg type="as" name="urls"/>
    </signal>
    <signal name="RequestWithdrawn">
      <arg type="t" name="id"/>
    </signal>
    <signal name="TransferDone">
      <arg type="t" name="id"/>
      <arg type="as" name="paths"/>
    </signal>
    <signal name="UrlsReceived">
      <arg type="t" name="id"/>
      <arg type="as" name="urls"/>
    </signal>
    <signal name="TransferFailed">
      <arg type="t" name="id"/>
      <arg type="s" name="reason"/>
    </signal>
    <property name="Version" type="s" access="read"/>
    <property name="State" type="s" access="read"/>
    <property name="VisibleUntil" type="t" access="read"/>
    <property name="AskBeforeReceiving" type="b" access="read"/>
    <property name="AcceptsWithoutAsking" type="b" access="read"/>
    <property name="Browsing" type="b" access="read"/>
    <property name="Busy" type="b" access="read"/>
    <property name="Transferring" type="b" access="read"/>
    <property name="Compatibility" type="s" access="read"/>
    <property name="CompatibilityReason" type="s" access="read"/>
    <property name="AirDrop" type="s" access="read"/>
    <property name="QuickShare" type="s" access="read"/>
    <property name="TurnsWifiOff" type="b" access="read"/>
    <property name="Card" type="a{sv}" access="read"/>
    <property name="ReceiveFolder" type="s" access="read"/>
    <property name="ReceiveFolderSetting" type="s" access="read"/>
    <property name="ReceiveFolderProblem" type="s" access="read"/>
    <property name="Sandbox" type="s" access="read"/>
  </interface>
</node>`;

const DaemonProxy = Gio.DBusProxy.makeProxyWrapper(DaemonXml);

/**
 * Creates the proxy to the daemon.
 *
 * @param {Gio.Cancellable} cancellable cancels the creation
 * @returns {Promise<Gio.DBusProxy>} the proxy, also when the daemon is not
 *   running: its `g-name-owner` is then null until it starts
 */
export function connect(cancellable) {
    return new Promise((resolve, reject) => {
        new DaemonProxy(
            Gio.DBus.session,
            DBUS_NAME,
            OBJECT_PATH,
            (proxy, error) => {
                if (error)
                    reject(error);
                else
                    resolve(proxy);
            },
            cancellable,
            Gio.DBusProxyFlags.DO_NOT_AUTO_START_AT_CONSTRUCTION);
    });
}

/**
 * Starts the daemon by D-Bus activation, if it isn't running. Starting can
 * take a while at log in, so this doesn't hold anything back: the proxy
 * picks the daemon up when it appears.
 *
 * @param {Gio.Cancellable} cancellable cancels the call
 * @returns {Promise} resolved once the daemon runs
 */
export function start(cancellable) {
    return new Promise((resolve, reject) => {
        Gio.DBus.session.call(
            'org.freedesktop.DBus', '/org/freedesktop/DBus', 'org.freedesktop.DBus',
            'StartServiceByName', new GLib.Variant('(su)', [DBUS_NAME, 0]),
            null, Gio.DBusCallFlags.NONE, -1, cancellable,
            (bus, result) => {
                try {
                    resolve(bus.call_finish(result));
                } catch (e) {
                    reject(e);
                }
            });
    });
}

/**
 * The message of a D-Bus error, without its name.
 *
 * @param {Error} error the error a call failed with
 * @returns {string} the message for the person at the computer
 */
export function errorMessage(error) {
    if (error instanceof GLib.Error && Gio.DBusError.is_remote_error(error))
        Gio.DBusError.strip_remote_error(error);
    return error.message;
}
