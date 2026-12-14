-- Fälligkeit von Aufgaben, abgeleitet aus dem `due`-Inline-Element im Block (früheste, falls mehrere).
-- Vor dieser Version gab es das Element nicht, also nichts zu übernehmen.
ALTER TABLE tasks ADD COLUMN due_at INTEGER;                       -- ms UTC; ganztägig: Beginn des Tags
ALTER TABLE tasks ADD COLUMN due_all_day INTEGER NOT NULL DEFAULT 0;
CREATE INDEX idx_tasks_due ON tasks(due_at) WHERE checked = 0 AND due_at IS NOT NULL;
