import { api } from '../api';
import { notify, notifyError } from '../notify';
import { refreshText } from './check-plan';
import type { RefreshAnswer } from './check-plan';

/** "Jetzt prüfen" (1.6.3): the checks of the game go to the front of the queue; a popup says how many. False after an error. */
export async function askForCheck(id: string): Promise<boolean> {
  try {
    const answer = await api<RefreshAnswer>(`/wishlist/${encodeURIComponent(id)}/offers/refresh`, 'POST');
    notify(refreshText(answer), answer.queued ? 'success' : 'info');
    return true;
  } catch (error) {
    notifyError(error);
    return false;
  }
}
