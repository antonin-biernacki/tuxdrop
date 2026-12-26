// Why visibility can't be turned on, in the words of the Quick Settings
// menu and the settings window.

/** The Wi-Fi cards and adapters owly is known to work with. */
export const COMPATIBLE_ADAPTERS = 'https://github.com/t4t5/owly#supported-hardware';

/**
 * What to say when visibility can't be turned on, by the daemon's
 * `Compatibility`, and where it points to. `help` is a section of
 * docs/troubleshooting.md. The Quick Settings menu and the settings window
 * say the same, as do the command and the send window
 * (`common/src/compat.rs`).
 *
 * @param {Function} _ gettext, which differs between GNOME Shell and the
 *   preferences
 * @returns {object} the blockers, by `Compatibility` word
 */
export function blockers(_) {
    return {
        'not-running': {
            subtitle: () => _('Not working'),
            reason: () => _("The TuxDrop service isn't running. Try reinstalling TuxDrop."),
            help: 'the-service-isnt-running',
        },
        'unavailable': {
            subtitle: () => _('Not installed'),
            reason: () => _('A component TuxDrop needs is missing. Try reinstalling TuxDrop.'),
            help: 'a-component-is-missing',
        },
        'no-card': {
            subtitle: () => _('No Wi-Fi'),
            reason: () => _('No Wi-Fi card found. TuxDrop needs a compatible one.'),
            adapters: true,
        },
        'card-unplugged': {
            subtitle: () => _('Adapter unplugged'),
            reason: () => _("The Wi-Fi card set up for TuxDrop isn't plugged in."),
        },
        'card-unsupported': {
            subtitle: () => _('Wi-Fi not supported'),
            reason: () => _("This Wi-Fi card doesn't work with TuxDrop yet."),
            adapters: true,
        },
        'wifi-disconnected': {
            subtitle: () => _('Connect to Wi-Fi'),
            reason: () => _('Connect to a Wi-Fi network to use TuxDrop.'),
        },
        'wrong-network': {
            subtitle: () => _('Not on this network'),
            reason: () => _("TuxDrop can't work on this Wi-Fi network. Try another network, or use a compatible USB Wi-Fi adapter."),
            help: 'not-on-this-network',
        },
        'needs-setup': {
            subtitle: () => _('Needs setup'),
            reason: () => _('TuxDrop needs a little setup on this computer.'),
            help: 'needs-setup',
        },
        'turned-off': {
            subtitle: () => _('Turned off'),
            reason: () => _("AirDrop is turned off, and Quick Share is turned off or not installed. Turn one on in TuxDrop's settings."),
            help: 'quick-share',
        },
    };
}
