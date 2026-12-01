// The session daemon's D-Bus API, as the extension and its preferences use
// it.
//
// The daemon is started by D-Bus activation when the proxy is created.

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
    <property name="Browsing" type="b" access="read"/>
    <property name="Busy" type="b" access="read"/>
    <property name="Compatibility" type="s" access="read"/>
    <property name="CompatibilityReason" type="s" access="read"/>
    <property name="TurnsWifiOff" type="b" access="read"/>
    <property name="Card" type="a{sv}" access="read"/>
    <property name="ReceiveFolder" type="s" access="read"/>
    <property name="ReceiveFolderSetting" type="s" access="read"/>
    <property name="ReceiveFolderProblem" type="s" access="read"/>
  </interface>
</node>`;

const DaemonProxy = Gio.DBusProxy.makeProxyWrapper(DaemonXml);

/**
 * Creates the proxy to the daemon.
 *
 * @param {Gio.Cancellable} cancellable cancels the creation
 * @returns {Promise<Gio.DBusProxy>} the proxy, also when the daemon is not
 *   running: its `g-name-owner` then stays null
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
            Gio.DBusProxyFlags.NONE);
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
