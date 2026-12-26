// The question of an incoming request, from a click on its notification: the
// list of notifications folds the buttons away.

import Clutter from 'gi://Clutter';
import GObject from 'gi://GObject';

import * as Dialog from 'resource:///org/gnome/shell/ui/dialog.js';
import * as ModalDialog from 'resource:///org/gnome/shell/ui/modalDialog.js';
import {gettext as _} from 'resource:///org/gnome/shell/extensions/extension.js';

export const RequestDialog = GObject.registerClass(
class RequestDialog extends ModalDialog.ModalDialog {
    /**
     * @param {string} title the sender, made safe to show
     * @param {string} description what it offers
     * @param {Function} onAnswer called with whether to accept. Closed with
     *   Escape, the request keeps waiting.
     */
    _init(title, description, onAnswer) {
        super._init({destroyOnClose: true});
        this.contentLayout.add_child(new Dialog.MessageDialogContent({title, description}));
        // Neither is the default: Enter, typed for something else, must not
        // answer.
        for (const [label, accept] of [[_('Decline'), false], [_('Accept'), true]]) {
            this.addButton({
                label,
                action: () => {
                    this.close();
                    onAnswer(accept);
                },
            });
        }
    }

    vfunc_key_press_event(event) {
        if (event.get_key_symbol() === Clutter.KEY_Escape) {
            this.close();
            return Clutter.EVENT_STOP;
        }
        return super.vfunc_key_press_event(event);
    }
});
