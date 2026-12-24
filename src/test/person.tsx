// Die Personenseite in jsdom. Mit `vi.useFakeTimers()` zu benutzen.
import { act, fireEvent, render, screen } from '@testing-library/react';
import type { PersonData, WeileApi } from '../api/types';
import { personData } from '../lib/people';
import { PersonView } from '../views/PersonView';
import { pass, type MemoryApi } from './editor';

export async function openPerson(api: WeileApi, id: string, props: Partial<Parameters<typeof PersonView>[0]> = {}) {
  const errors: string[] = [];
  const nothing = () => {};
  const view = render(<PersonView key={id} api={api} id={id} onOpenDocument={nothing} onTrashed={nothing} onError={(m) => errors.push(m)} {...props} />);
  await pass(50);
  return { ...view, errors };
}

/** Mit einem Fehlerhinweis hat das Feld mehr als seinen Namen als Beschriftung. */
export const field = (name: string) => screen.getByLabelText<HTMLInputElement>(name === 'Geburtstag' ? /^Geburtstag/ : name, { selector: 'input, textarea' });

/** Cursor in das Feld, wie mit der Maus oder Tab. */
export const focus = (name: string) => act(() => field(name).focus());
export const type = (name: string, value: string) => {
  focus(name);
  fireEvent.change(field(name), { target: { value } });
};

/** Eine Änderung von dort; ohne `event` hat dieses Fenster noch nichts davon erfahren. */
export async function foreignPerson(api: MemoryApi, id: string, change: Partial<PersonData>, event = true) {
  await act(async () => {
    if (event) api.testing.foreignPerson(id, change);
    else await api.updatePerson(id, { ...personData(await api.getPerson(id)), ...change });
  });
}
