import { projektStand, leseSchnittEffektStand, sendeSchnittEffektTat } from './schnitt-projekte.js';
import { ruesteEffektEditor } from './effekt-editor.js';

/** Der Schnitt bindet denselben Editor an seinen bestehenden CAS-/Undo-Weg. */
export function ruesteSchnittFx(optionen) {
  return ruesteEffektEditor({...optionen, projektStand,
    leseStand: leseSchnittEffektStand, sendeTat: sendeSchnittEffektTat, mitSidechain: true});
}
