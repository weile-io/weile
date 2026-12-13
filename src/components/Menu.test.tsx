import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { Menu } from './Menu';

describe('Menu', () => {
  it('öffnet, wählt mit Pfeiltasten, führt mit Klick aus und gibt den Fokus zurück', () => {
    const a = vi.fn();
    const b = vi.fn();
    render(<Menu label="Mehr" items={[{ label: 'Eins', run: a }, { label: 'Zwei', run: b, hint: 'X' }]} />);
    const button = screen.getByRole('button', { name: 'Mehr' });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(button);
    expect(button).toHaveAttribute('aria-expanded', 'true');
    const [one, two] = screen.getAllByRole('menuitem');
    expect(one).toHaveFocus();
    fireEvent.keyDown(one, { key: 'ArrowDown' });
    expect(two).toHaveFocus();
    fireEvent.keyDown(two, { key: 'ArrowDown' });
    expect(one).toHaveFocus(); // läuft rundum
    fireEvent.keyDown(one, { key: 'End' });
    expect(two).toHaveFocus();
    fireEvent.keyDown(two, { key: 'ArrowUp' });
    expect(one).toHaveFocus();
    fireEvent.keyDown(one, { key: 'Home' });
    expect(one).toHaveFocus();
    fireEvent.click(two);
    expect(b).toHaveBeenCalledOnce();
    expect(a).not.toHaveBeenCalled();
    expect(screen.queryByRole('menu')).toBeNull();
    expect(button).toHaveFocus();
  });

  it('schließt mit Esc (ohne dass Esc weiterwirkt), Klick außerhalb und Tab', () => {
    const outer = vi.fn();
    render(
      <div onKeyDown={outer}>
        <Menu label="Mehr" items={[{ label: 'Eins', run: () => {} }]} />
        <span>draußen</span>
      </div>,
    );
    const button = screen.getByRole('button', { name: 'Mehr' });
    fireEvent.click(button);
    fireEvent.keyDown(screen.getByRole('menuitem'), { key: 'Escape' });
    expect(screen.queryByRole('menu')).toBeNull();
    expect(outer).not.toHaveBeenCalled();
    expect(button).toHaveFocus();

    fireEvent.click(button);
    fireEvent.mouseDown(screen.getByText('draußen'));
    expect(screen.queryByRole('menu')).toBeNull();

    fireEvent.click(button);
    fireEvent.mouseDown(screen.getByRole('menuitem')); // innen: bleibt offen
    expect(screen.getByRole('menu')).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('menuitem'), { key: 'Tab' });
    expect(screen.queryByRole('menu')).toBeNull();
  });
});
