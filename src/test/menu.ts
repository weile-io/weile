import { fireEvent, screen } from '@testing-library/react';

/** Öffnet das „…“-Menü mit dem Namen `menu` und wählt den Eintrag `item`. */
export async function chooseFromMenu(menu: string, item: string | RegExp): Promise<void> {
  fireEvent.click(await screen.findByRole('button', { name: menu }));
  fireEvent.click(await screen.findByRole('menuitem', { name: item }));
}

/** Eintrag aus dem Menü der Kopfleiste (Papierkorb, Export, Einstellungen). */
export const appMenu = (item: string | RegExp) => chooseFromMenu('Weitere Aktionen', item);

/** Eintrag aus dem Menü eines Dokuments (In den Papierkorb). */
export const docMenu = (item: string | RegExp) => chooseFromMenu('Weitere Aktionen für dieses Dokument', item);
