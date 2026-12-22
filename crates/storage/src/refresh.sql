-- Works out who is who, and which layer of figures is in view.
WITH RECURSIVE up(id, root) AS (
    SELECT id, id FROM attendant WHERE same_as IS NULL
    UNION ALL SELECT a.id, up.root FROM attendant a JOIN up ON a.same_as = up.id
)
UPDATE attendant SET person_id = up.root FROM up WHERE up.id = attendant.id AND attendant.person_id IS NOT up.root;

CREATE TEMP TABLE layer AS
    SELECT c.site_id, c.day, max(c.batch_id) AS batch_id FROM covered c JOIN batch b ON b.id = c.batch_id
    WHERE b.keeps_missing = 0 GROUP BY c.site_id, c.day;
CREATE UNIQUE INDEX temp.layer_key ON layer(site_id, day);

WITH ranked AS (
    SELECT e.id, e.batch_id >= coalesce(l.batch_id, 0)
           AND e.batch_id = max(e.batch_id) OVER (PARTITION BY e.attendant_id, e.day) AS live
    FROM entry e JOIN attendant a ON a.id = e.attendant_id
    LEFT JOIN layer l ON l.site_id = a.site_id AND l.day = e.day
)
UPDATE entry SET live = r.live FROM ranked r WHERE r.id = entry.id AND entry.live <> r.live;

WITH ranked AS (
    SELECT d.id, d.batch_id >= coalesce(l.batch_id, 0)
           AND d.batch_id = max(d.batch_id) OVER (PARTITION BY d.site_id, d.day) AS live
    FROM site_day d LEFT JOIN layer l ON l.site_id = d.site_id AND l.day = d.day
)
UPDATE site_day SET live = r.live FROM ranked r WHERE r.id = site_day.id AND site_day.live <> r.live;

-- The same comment in two layers shows once.
WITH ranked AS (
    SELECT c.id, c.batch_id >= coalesce(l.batch_id, 0)
           AND c.batch_id = max(c.batch_id) OVER (
               PARTITION BY c.site_id, c.attendant_id, c.day, c.kind, c.author, c.body) AS live
    FROM comment c LEFT JOIN layer l ON l.site_id = c.site_id AND l.day = c.day
)
UPDATE comment SET live = r.live FROM ranked r WHERE r.id = comment.id AND comment.live <> r.live;

DROP TABLE temp.layer;
