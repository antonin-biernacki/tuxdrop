// The keyboard shortcuts of the settings window: their rows, the dialog
// that takes a new one, and the check that it is not used already.

import Adw from 'gi://Adw';
import Gdk from 'gi://Gdk';
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';

import {gettext as _} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

/** The shortcuts, by their setting. Read with titles once translated. */
export const shortcuts = () => [
    ['shortcut-send-clipboard', _('Send Clipboard')],
    ['shortcut-visibility', _('Visibility')],
];

/** Where GNOME keeps its own shortcuts. */
const GNOME_SCHEMAS = [
    'org.gnome.shell.keybindings',
    'org.gnome.desktop.wm.keybindings',
    'org.gnome.mutter.keybindings',
    'org.gnome.mutter.wayland.keybindings',
    'org.gnome.settings-daemon.plugins.media-keys',
];

/** The custom shortcuts of GNOME's settings. */
const CUSTOM = 'org.gnome.settings-daemon.plugins.media-keys';
const CUSTOM_ONE = `${CUSTOM}.custom-keybinding`;

/** Since libadwaita 1.8, GTK's is deprecated. */
const ShortcutLabel = Adw.ShortcutLabel ?? Gtk.ShortcutLabel;

/**
 * The same shortcut, however written: "<Super><Shift>v" is "<Shift><Super>V".
 *
 * @param {string} a an accelerator
 * @param {string} b another one
 * @returns {boolean} whether both are the same keys
 */
function same(a, b) {
    const [okA, keyA, modsA] = Gtk.accelerator_parse(a);
    const [okB, keyB, modsB] = Gtk.accelerator_parse(b);
    return okA && okB && keyA !== 0 &&
        Gdk.keyval_to_lower(keyA) === Gdk.keyval_to_lower(keyB) && modsA === modsB;
}

/**
 * The settings, if their schema is installed.
 *
 * @param {string} id the schema id
 * @param {string} [path] for a relocatable schema
 * @returns {?Gio.Settings}
 */
function settingsOf(id, path) {
    const schema = Gio.SettingsSchemaSource.get_default()?.lookup(id, true);
    if (!schema)
        return null;
    return path ? new Gio.Settings({settings_schema: schema, path}) : new Gio.Settings({settings_schema: schema});
}

/**
 * What uses `accel` in GNOME already, as its settings name it.
 *
 * @param {string} accel the accelerator
 * @returns {?string} what it does, or null when free
 */
function gnomeUse(accel) {
    for (const id of GNOME_SCHEMAS) {
        const settings = settingsOf(id);
        if (!settings)
            continue;
        const schema = settings.settings_schema;
        for (const key of schema.list_keys()) {
            if (schema.get_key(key).get_value_type().dup_string() !== 'as')
                continue;
            if (settings.get_strv(key).some(other => same(accel, other)))
                return schema.get_key(key).get_summary() || key;
        }
    }
    for (const path of settingsOf(CUSTOM)?.get_strv('custom-keybindings') ?? []) {
        const custom = settingsOf(CUSTOM_ONE, path);
        if (custom && same(accel, custom.get_string('binding')))
            return custom.get_string('name') || custom.get_string('command');
    }
    return null;
}

/**
 * Why `accel` is taken already, by GNOME or TuxDrop's other shortcut.
 *
 * @param {Gio.Settings} settings TuxDrop's settings
 * @param {string} key the shortcut being set
 * @param {string} accel the accelerator
 * @returns {?string} the sentence that says what for, or null when free
 */
function usedFor(settings, key, accel) {
    let used = gnomeUse(accel);
    for (const [other, title] of shortcuts()) {
        if (other !== key && settings.get_strv(other).some(a => same(accel, a)))
            used = title;
    }
    return used ? _('Already used for "%s".').format(used) : null;
}

/**
 * Whether applications may use these modifiers for their own shortcuts,
 * as Ctrl+C: a global shortcut needs Super, or Ctrl and Alt together.
 *
 * @param {number} mods the modifiers
 * @returns {boolean}
 */
function ownsApps(mods) {
    const ctrlAlt = Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.ALT_MASK;
    return !(mods & Gdk.ModifierType.SUPER_MASK) && (mods & ctrlAlt) !== ctrlAlt;
}

/**
 * Asks for a new shortcut, as GNOME's settings do: it is typed, and set
 * once free. Escape cancels, Backspace removes the shortcut. A shortcut
 * GNOME already uses does what it does there, and is never typed here.
 *
 * @param {Adw.PreferencesWindow} window the settings window
 * @param {Gio.Settings} settings TuxDrop's settings
 * @param {string} key the shortcut's setting
 * @param {string} title its name
 */
function askShortcut(window, settings, key, title) {
    const dialog = new Adw.AlertDialog({
        heading: _('Set Shortcut'),
        body: _('Press the new shortcut for "%s". Escape cancels, Backspace disables it.').format(title),
    });
    dialog.add_response('cancel', _('Cancel'));
    dialog.add_response('set', _('Set'));
    dialog.set_response_appearance('set', Adw.ResponseAppearance.SUGGESTED);
    dialog.set_response_enabled('set', false);
    dialog.set_close_response('cancel');

    const box = new Gtk.Box({orientation: Gtk.Orientation.VERTICAL, spacing: 12});
    const label = new ShortcutLabel({
        disabled_text: _('Waiting for keys...'),
        halign: Gtk.Align.CENTER,
    });
    box.append(label);
    const warning = new Gtk.Label({wrap: true, justify: Gtk.Justification.CENTER, visible: false});
    warning.add_css_class('warning');
    box.append(warning);
    dialog.set_extra_child(box);

    let typed = '';
    const keys = new Gtk.EventControllerKey({propagation_phase: Gtk.PropagationPhase.CAPTURE});
    keys.connect('key-pressed', (controller, keyval, keycode, state) => {
        const mods = state & Gtk.accelerator_get_default_mod_mask();
        if (mods === 0 && keyval === Gdk.KEY_Escape) {
            dialog.close();
            return true;
        }
        if (mods === 0 && keyval === Gdk.KEY_BackSpace) {
            settings.set_strv(key, []);
            dialog.close();
            return true;
        }
        // Enter and Tab work as in any dialog; a shortcut needs a modifier.
        if (mods === 0 || !Gtk.accelerator_valid(keyval, mods))
            return false;
        typed = Gtk.accelerator_name(Gdk.keyval_to_lower(keyval), mods);
        label.accelerator = typed;
        const problem = ownsApps(mods)
            ? _('Use Super, or Ctrl and Alt together, so as not to take a shortcut from applications.')
            : usedFor(settings, key, typed);
        warning.label = problem ?? '';
        warning.visible = Boolean(problem);
        dialog.set_response_enabled('set', !problem);
        return true;
    });
    dialog.add_controller(keys);

    dialog.connect('response', (d, response) => {
        if (response === 'set' && typed)
            settings.set_strv(key, [typed]);
    });
    dialog.present(window);
}

/**
 * The group of shortcuts, none set at first.
 *
 * @param {Adw.PreferencesWindow} window the settings window
 * @param {Gio.Settings} settings TuxDrop's settings
 * @param {Function} follow connects a signal until the window closes
 * @returns {Adw.PreferencesGroup}
 */
export function shortcutsGroup(window, settings, follow) {
    const group = new Adw.PreferencesGroup({title: _('Keyboard Shortcuts')});
    for (const [key, title] of shortcuts()) {
        const row = new Adw.ActionRow({title, activatable: true});
        const label = new ShortcutLabel({
            disabled_text: _('Disabled'),
            valign: Gtk.Align.CENTER,
        });
        row.add_suffix(label);
        const clear = new Gtk.Button({
            icon_name: 'edit-clear-symbolic',
            tooltip_text: _('Remove Shortcut'),
            valign: Gtk.Align.CENTER,
        });
        clear.add_css_class('flat');
        clear.connect('clicked', () => settings.set_strv(key, []));
        row.add_suffix(clear);
        row.connect('activated', () => askShortcut(window, settings, key, title));
        const sync = () => {
            const accel = settings.get_strv(key)[0] ?? '';
            label.accelerator = accel;
            clear.visible = accel !== '';
        };
        follow(settings, `changed::${key}`, sync);
        sync();
        group.add(row);
    }
    return group;
}
