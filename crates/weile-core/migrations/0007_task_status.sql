-- Phase einer Aufgabe für das Board (open, inProgress, pending, closed, archived), abgeleitet aus
-- `props.checked` und dem `status`-Inline-Element im Block. Vor dieser Version gab es das Element nicht,
-- also folgt die Phase allein aus dem Haken.
ALTER TABLE tasks ADD COLUMN status TEXT NOT NULL DEFAULT 'open';
UPDATE tasks SET status = 'closed' WHERE checked = 1;
CREATE INDEX idx_tasks_status ON tasks(status);
