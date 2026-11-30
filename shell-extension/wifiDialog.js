// Asks before becoming visible turns off the Wi-Fi connection that is up,
// with "Don't ask again".

import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';

import * as Dialog from 'resource:///org/gnome/shell/ui/dialog.js';
import * as ModalDialog from 'resource:///org/gnome/shell/ui/modalDialog.js';
import {CheckBox} from 'resource:///org/gnome/shell/ui/checkBox.js';
import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';

export const WifiDialog = GObject.registerClass(
class WifiDialog extends ModalDialog.ModalDialog {
    /**
     * @param {Function} onConfirm called with whether to ask again, once
     *   the user chose to become visible
     */
    _init(onConfirm) {
        super._init({destroyOnClose: true});
        this.contentLayout.add_child(new Dialog.MessageDialogContent({
            title: _('Turn Off Wi-Fi?'),
            // The same words as the send window's (common/src/wifi.rs).
            description: _('Your Wi-Fi turns off while TuxDrop is visible, and comes back afterwards.'),
        }));
        this._dontAsk = new CheckBox(_("Don't ask again"));
        this.contentLayout.add_child(this._dontAsk);
        this.addButton({
            label: _('Cancel'),
            action: () => this.close(),
            key: Clutter.KEY_Escape,
        });
        this.addButton({
            label: _('Turn Off Wi-Fi'),
            action: () => {
                const askAgain = !this._dontAsk.checked;
                this.close();
                onConfirm(askAgain);
            },
            default: true,
        });
    }
});
